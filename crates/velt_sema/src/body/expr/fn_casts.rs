//! `f as unknown as F` for a function type `F` (#943): the function converted directly, as
//! TypeScript keeps the value (`FnCx::fn_through_top`).

use velt_common::Span;
use velt_syntax::ast;

use crate::body::{FnCx, Want};
use crate::hir::{self, TyId, TyKind};

/// The local `FnCx::fixed_as_generic` holds the converted value in: no source can name it.
const HELD_FN: &str = "<fixed value>";

impl FnCx<'_, '_> {
    /// `f as unknown as F` (or `as any as F`) for a function type `F` and a name `f` whose own
    /// function type converts to `F` as an assignment would (`Symbol as unknown as (d: string)
    /// => Token<T>`, #943): TypeScript keeps the value, so the function converts directly. Through
    /// `unknown` it would be boxed as its own type and then fail the run-time test for `F`, which
    /// only the exact type passes. Tried as a trial, rolled back when `f` doesn't convert (or is
    /// `F` already: then the boxed round trip is the same value). `None`: not this form.
    pub(super) fn fn_through_top(
        &mut self,
        expr: &ast::Expr,
        (target, written): (TyId, &ast::TypeExpr),
        want: Want,
        span: Span,
    ) -> Option<hir::Expr> {
        let fixed = matches!(self.cx.ty.kind(target), TyKind::FnPtr { .. });
        let to_set = self.cx.is_overload_set(target);
        if !fixed && !to_set && !(self.cx.overload_sets && self.cx.is_generic_fn(target)) {
            return None;
        }
        let ast::ExprKind::Cast { expr: x, ty } = &strip_parens(expr).kind else {
            return None;
        };
        let top = matches!(&ty.kind, ast::TypeExprKind::Named { path, args }
            if args.is_empty() && path.len() == 1 && matches!(path[0].name.as_str(), "unknown" | "any"));
        if top && self.cx.overload_sets {
            if let Some(h) = self.set_through_top(x, target, to_set, want) {
                return Some(h);
            }
        }
        if !top || !fixed {
            return None;
        }
        if self.undecided_rest(target) {
            return self.with_undecided_rest(x, (target, written), want, span);
        }
        if !is_path(x) {
            return None;
        }
        // A brand is its primitive at run time: a function returning (or taking) a `symbol` is
        // one returning a branded `symbol` as it is, as `x as Token` keeps the value.
        let plain = self.unbranded_fn(target);
        let mark = crate::body::recheck::Mark::here(self.cx);
        let frames = self.trial_frames();
        let h = self.expr(x, Some(plain), want);
        let fits = !mark.own_failed(self.cx)
            && h.ty != target
            && matches!(self.cx.ty.kind(h.ty), TyKind::FnPtr { .. });
        if fits {
            if let Ok(mut w) = self.try_coerce(h, plain) {
                if !mark.own_failed(self.cx) && w.ty == plain {
                    w.ty = target;
                    return Some(w);
                }
            }
        }
        mark.rollback(self.cx);
        self.restore_trial_frames(frames);
        None
    }

    /// Is `t` a function type whose rest parameter the type parameters in scope decide (`...args:
    /// A`, `...args: [S] extends [void] ? [] : [S]`, also through an alias)?
    fn undecided_rest(&self, t: TyId) -> bool {
        let TyKind::FnPtr { params, rest, .. } = self.cx.ty.kind(t) else {
            return false;
        };
        let last = params.last().filter(|_| *rest);
        last.is_some_and(|p| matches!(self.cx.ty.kind(*p), TyKind::Param(_) | TyKind::Op(..)))
    }

    /// `x as unknown as F` for a function type `F` with an undecided rest parameter: as `x as F`
    /// where that checks. The test for `F` at run time takes a function of the parameters `F` has
    /// once its type arguments are known, which `x`, written `(...args: unknown[]) => R`, is not
    /// (#5217). `None`, with nothing reported: it doesn't check.
    fn with_undecided_rest(
        &mut self,
        x: &ast::Expr,
        target: (TyId, &ast::TypeExpr),
        want: Want,
        span: Span,
    ) -> Option<hir::Expr> {
        let mark = crate::body::recheck::Mark::here(self.cx);
        let frames = self.trial_frames();
        let h = self.type_assertion(x, target, want, span);
        if !mark.own_failed(self.cx) {
            return Some(h);
        }
        mark.rollback(self.cx);
        self.restore_trial_frames(frames);
        None
    }

    /// `f as unknown as F` where `f` is an overload set, or a function and `F` (`target`) a set:
    /// converted directly where the signatures fit, as `f as F` is (`overload_set_casts`), so a
    /// call costs no more through the cast. `None`: another form, or none fits: the function
    /// goes through `any` then.
    fn set_through_top(
        &mut self,
        x: &ast::Expr,
        target: TyId,
        to_set: bool,
        want: Want,
    ) -> Option<hir::Expr> {
        let call = matches!(&strip_parens(x).kind, ast::ExprKind::Call { .. });
        if !call && !is_path(x) {
            return None;
        }
        // An overloaded function's name takes its set's type from the target.
        let hint = (!call).then_some(target);
        let direct = |s: &mut Self| {
            let h = s.expr(x, hint, want);
            let own = s.cx.call_type(h.ty).unwrap_or(h.ty);
            let is_fn = matches!(s.cx.ty.kind(own), TyKind::FnPtr { .. });
            match s.cx.is_overload_set(own) || (to_set && is_fn) {
                true if h.ty == target => Some(h),
                true => s.try_coerce(h, target).ok(),
                false => None,
            }
        };
        let fits = self.trial_with(|s| direct(s).map_or(s.cx.ty.error, |h| h.ty));
        if fits != Some(target) {
            return None;
        }
        direct(self)
    }

    /// `f as unknown as G` (or `as any`) for a generic function type `G` (#943): a generic
    /// function `f` is its value of `G`; a function of fixed types can't be one (each call
    /// would need its type arguments), which is reported here rather than as a failing check at
    /// run time. `None`: not this shape.
    pub(super) fn fn_as_generic(
        &mut self,
        expr: &ast::Expr,
        (target, written): (TyId, &ast::TypeExpr),
        want: Want,
        span: Span,
    ) -> Option<hir::Expr> {
        if !self.cx.is_generic_fn(target) {
            return None;
        }
        let ast::ExprKind::Cast { expr: x, ty } = &strip_parens(expr).kind else {
            return None;
        };
        let top = matches!(&ty.kind, ast::TypeExprKind::Named { path, args }
            if args.is_empty() && path.len() == 1 && matches!(path[0].name.as_str(), "unknown" | "any"));
        if !top {
            return None;
        }
        let t = match is_path(x) {
            true => self.peek_ty(x)?,
            false => self.trial_ty(x)?,
        };
        let t = self.cx.ty.core(t).unwrap_or(t);
        if self.cx.is_generic_fn(t) {
            let h = self.expr(x, Some(target), want);
            return Some(self.coerce(h, target));
        }
        if !matches!(
            self.cx.ty.kind(t),
            TyKind::FnPtr { .. } | TyKind::Closure(_)
        ) {
            return None;
        }
        // A function that takes the type's parameters at every type argument (`Symbol` as
        // `<T>(d: string) => Token<T>`, sigx's `createToken`): the generic arrow calling it,
        // its result asserted to the type's (`<T>(a0: string) => Symbol(a0) as Token<T>`).
        if let Some(h) = self.fixed_as_generic(x, written, target) {
            return Some(h);
        }
        let (f, g) = (self.cx.display(t), self.cx.display(target));
        self.cx.error(
            velt_common::Diagnostic::error(
                format!("a function of fixed types (`{f}`) cannot be a `{g}`"),
                span,
            )
            .with_note("a value of a generic function type takes any type arguments at each call; one of fixed types is checked against the type when it is converted back, and would fail there (#943)")
            .with_note("pass a generic function, or a generic arrow (`<T>(x: T) => …`)"),
        );
        Some(self.error_expr(span))
    }

    /// `x` (a function of fixed types) as generic function type `target`, written `written`:
    /// the generic arrow calling it, when that checks (`fn_as_generic`). `x` is evaluated once,
    /// into a local the arrow captures, unless it is the name of a function (or of a built-in
    /// one, `Symbol`), which no assignment changes. `None`, with nothing reported, when it
    /// doesn't check (or the type is not written out, here or as an alias without type
    /// parameters in this module).
    fn fixed_as_generic(
        &mut self,
        x: &ast::Expr,
        written: &ast::TypeExpr,
        target: TyId,
    ) -> Option<hir::Expr> {
        let written = self.generic_fn_written(written)?;
        let ast::TypeExprKind::GenericFunction { type_params, ty } = &written.kind else {
            return None;
        };
        let ast::TypeExprKind::Function {
            params, ret, rest, ..
        } = &ty.kind
        else {
            return None;
        };
        let at = x.span;
        let mk = |kind| ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind,
            span: at,
        };
        let name = |k: usize| ast::Ident {
            name: format!("#a{k}"),
            span: at,
        };
        let n = params.len();
        let last = |k: usize| *rest && k + 1 == n;
        let ps = (params.iter().enumerate())
            .map(|(k, t)| ast::ArrowParam {
                name: name(k),
                pattern: None,
                ty: Some(Box::new(t.clone())),
                default: None,
                optional: false,
                rest: last(k),
            })
            .collect();
        let args = (0..n)
            .map(|k| match last(k) {
                true => mk(ast::ExprKind::Spread(Box::new(mk(ast::ExprKind::Ident(
                    name(k),
                ))))),
                false => mk(ast::ExprKind::Ident(name(k))),
            })
            .collect();
        let mark = crate::body::recheck::Mark::here(self.cx);
        let frames = self.trial_frames();
        let diags = self.cx.diags.len();
        self.push_scope();
        let held = match self.names_function(x) {
            true => None,
            false => {
                let mut h = self.expr(x, None, Want::Move);
                crate::body::places::set_place_mode(&mut h, hir::UseMode::Move);
                let kind = crate::body::LocalKind::Temp;
                let l = self.new_local(HELD_FN, h.ty, false, at, kind);
                let scope = self.f.scopes.last_mut().expect("ICE: no scope");
                scope.names.insert(HELD_FN.to_string(), l);
                Some((l, h))
            }
        };
        let callee = match held {
            Some(_) => mk(ast::ExprKind::Ident(ast::Ident {
                name: HELD_FN.into(),
                span: at,
            })),
            None => x.clone(),
        };
        let call = mk(ast::ExprKind::Call {
            callee: Box::new(callee),
            type_args: vec![],
            args,
            optional: false,
        });
        let body = mk(ast::ExprKind::Cast {
            expr: Box::new(call),
            ty: Box::new((**ret).clone()),
        });
        let arrow = mk(ast::ExprKind::Arrow {
            type_params: type_params.clone().into(),
            params: ps,
            ret: Some(Box::new((**ret).clone())),
            throws: None,
            body: ast::ArrowBody::Expr(Box::new(body)),
            is_async: false,
        });
        let h = self.expr(&arrow, Some(target), Want::Move);
        self.pop_scope();
        if !mark.own_failed(self.cx) {
            let mut value = self.coerce(h, target);
            self.mark_fresh(&mut value, target);
            let Some((l, init)) = held else {
                return Some(value);
            };
            let stmts = vec![hir::Stmt {
                kind: hir::StmtKind::Let {
                    local: l,
                    init: Some(init),
                },
                span: at,
            }];
            let block = hir::Block {
                stmts,
                value: Some(Box::new(value)),
                span: at,
            };
            return Some(self.mk(hir::ExprKind::Block(block), target, at));
        }
        self.cx.diags.truncate(diags);
        mark.rollback(self.cx);
        self.restore_trial_frames(frames);
        None
    }

    /// The generic function type `written` spells: written out, or named by an alias of this
    /// module without type parameters (`type MkTok = <T>(d: string) => Tok<T>`).
    fn generic_fn_written(&mut self, written: &ast::TypeExpr) -> Option<ast::TypeExpr> {
        if let ast::TypeExprKind::GenericFunction { .. } = &written.kind {
            return Some(written.clone());
        }
        let ast::TypeExprKind::Named { path, args } = &written.kind else {
            return None;
        };
        let ([name], true) = (path.as_slice(), args.is_empty()) else {
            return None;
        };
        let Some(crate::ctx::Item::Alias(a)) = self.cx.lookup_item(self.module, &name.name) else {
            return None;
        };
        let alias = &self.cx.aliases[a as usize];
        let fits = alias.module == self.module
            && alias.decl.generics.is_empty()
            && alias.outer.is_empty()
            && matches!(
                alias.decl.ty.kind,
                ast::TypeExprKind::GenericFunction { .. }
            );
        fits.then(|| alias.decl.ty.clone())
    }

    /// The type of `x`, checked as a trial and rolled back (it is checked again where it is
    /// used, which reports its errors).
    fn trial_ty(&mut self, x: &ast::Expr) -> Option<TyId> {
        let mark = crate::body::recheck::Mark::here(self.cx);
        let frames = self.trial_frames();
        let diags = self.cx.diags.len();
        let t = self.expr(x, None, Want::Borrow).ty;
        self.cx.diags.truncate(diags);
        mark.rollback(self.cx);
        self.restore_trial_frames(frames);
        (!self.cx.ty.is_bottom(t)).then_some(t)
    }

    /// Is `x` the name of a function declaration or of a built-in function (not a variable)?
    fn names_function(&mut self, x: &ast::Expr) -> bool {
        let ast::ExprKind::Ident(id) = &strip_parens(x).kind else {
            return false;
        };
        if self.is_local_name(&id.name) {
            return false;
        }
        match self.cx.lookup_item_at(self.module, &id.name, id.span) {
            Some(crate::ctx::Item::Def(d)) => self.cx.try_fn(d).is_some(),
            Some(_) => false,
            None => true,
        }
    }

    /// Function type `t` with each branded parameter and result type its primitive.
    fn unbranded_fn(&mut self, t: TyId) -> TyId {
        let TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        } = self.cx.ty.kind(t).clone()
        else {
            return t;
        };
        let plain = |t: TyId| self.cx.brand_base(t).unwrap_or(t);
        let params: Vec<TyId> = params.iter().map(|p| plain(*p)).collect();
        let ret = plain(ret);
        self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        })
    }
}

impl FnCx<'_, '_> {
    /// `f as F` where `f` is an arrow or a named function taking a rest parameter and `F` a
    /// function type (or callable object type) without one whose parameters the rest parameter
    /// would take none of (`((...args) => …) as { (): T }`): reported, true. TypeScript keeps the
    /// function, so the arguments of a later call through a type with more parameters still
    /// reach it in Node; Velt's function of type `F` would be called without them (#2787). An
    /// arrow's type follows the cast's, so it is read off the syntax; any other operand is
    /// checked by its type once checked ([`Self::dropped_rest_value`]).
    ///
    /// An arrow taking only `...args: unknown[]` cast to a type whose call takes no parameters
    /// is a rest wrapper, whose conversions to types taking parameters pass them on (#4412,
    /// `rest_wrappers.rs`): not reported.
    pub(super) fn dropped_rest_cast(&mut self, expr: &ast::Expr, target: TyId, span: Span) -> bool {
        let x = strip_parens(expr);
        let (own_fixed, own_rest) = match &x.kind {
            ast::ExprKind::Arrow { params, .. } => {
                let rest = params.last().is_some_and(|p| p.rest);
                if let ([p], true) = (params.as_slice(), rest) {
                    let t = p.ty.as_ref().map(|t| self.resolve(t));
                    if t.is_some_and(|t| self.unknown_array(t)) && self.no_params(target) {
                        return false;
                    }
                }
                (params.len() - usize::from(rest), rest)
            }
            ast::ExprKind::Ident(_) => match self.named_fn_sig(x, false) {
                Some(sig) => (sig.params.len() - usize::from(sig.rest), sig.rest),
                None => return false,
            },
            // A generic call checked in the cast's context takes its type from it (`id(f) as
            // Zero` infers `T` as `Zero` and converts `f` to it): its own type, checked alone,
            // when the cast could drop a rest parameter at all.
            ast::ExprKind::Call { .. } if self.passes_no_rest(target) => {
                return match self.trial_type(x) {
                    Some(t) => self.dropped_rest_value(t, target, span),
                    None => false,
                };
            }
            _ => return false,
        };
        own_rest && self.rest_dropped(own_fixed, target, span)
    }

    /// The checked operand of a cast to `target`, of type `from`, as [`Self::dropped_rest_cast`]
    /// says for an arrow: a function (or callable object) value taking a rest parameter, such as
    /// a field (`obj.f as () => T`) or a call's result (`make() as () => T`), as a function type
    /// whose calls pass the rest parameter nothing: reported, true.
    pub(super) fn dropped_rest_value(&mut self, from: TyId, target: TyId, span: Span) -> bool {
        if from == target || self.cx.ty.has_error(from) {
            return false;
        }
        let Some(f) = self.call_type(from) else {
            return false;
        };
        let TyKind::FnPtr { params, rest, .. } = self.cx.ty.kind(f) else {
            return false;
        };
        let (fixed, rest) = (params.len() - usize::from(*rest), *rest);
        rest && self.rest_dropped(fixed, target, span)
    }

    /// Is `target` a function type (or callable object type) whose call takes no parameters,
    /// where a frame holds a rest wrapper's local (`rest_wrappers.rs`)?
    fn no_params(&mut self, target: TyId) -> bool {
        if self.cx.ty.has_error(target) || self.frameless() {
            return false;
        }
        let Some(f) = self.call_type(target) else {
            return false;
        };
        matches!(self.cx.ty.kind(f), TyKind::FnPtr { params, rest: false, .. } if params.is_empty())
    }

    /// Is `target` a function type (or callable object type) without a rest parameter?
    fn passes_no_rest(&mut self, target: TyId) -> bool {
        if self.cx.ty.has_error(target) {
            return false;
        }
        let Some(f) = self.call_type(target) else {
            return false;
        };
        matches!(self.cx.ty.kind(f), TyKind::FnPtr { rest: false, .. })
    }

    /// Would a function taking `own_fixed` parameters and then a rest parameter be called with
    /// nothing for its rest parameter through `target`? Reported, true.
    fn rest_dropped(&mut self, own_fixed: usize, target: TyId, span: Span) -> bool {
        if self.cx.ty.has_error(target) {
            return false;
        }
        let Some(f) = self.call_type(target) else {
            return false;
        };
        let TyKind::FnPtr { params, rest, .. } = self.cx.ty.kind(f) else {
            return false;
        };
        if *rest || params.len() > own_fixed {
            return false;
        }
        let shown = self.cx.display(target);
        let d = velt_common::Diagnostic::error(
            format!("cannot cast a function with a rest parameter as `{shown}`, which passes it no arguments"),
            span,
        )
        .with_note("TypeScript keeps the function, so a later call through a function type with more parameters passes them on in Node; a Velt function of this type is called without them")
        .with_note("declare the call with a rest parameter (`(...args: unknown[]) => T`, or `{ (...args: unknown[]): T }`)");
        self.cx.error(d);
        true
    }
}

/// `e` without parentheses.
fn strip_parens(e: &ast::Expr) -> &ast::Expr {
    match &e.kind {
        ast::ExprKind::Paren(x) => strip_parens(x),
        _ => e,
    }
}

/// Is `e` a name or a property path of one (`Symbol`, `ns.f`), in parentheses or not?
fn is_path(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Ident(_) => true,
        ast::ExprKind::Paren(x) => is_path(x),
        ast::ExprKind::Member {
            object,
            optional: false,
            ..
        } => is_path(object),
        _ => false,
    }
}
