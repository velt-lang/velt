//! Functions joined with one that gives nothing: `c ? (s) => xs.push(s) : (s) => {}`, an array of
//! both, two `return`s. They are looked at together before they are checked, as no type from
//! context says what they give: where one gives nothing, the others drop what they give, as
//! TypeScript's union of the two is called. An arrow giving a value is checked as giving `void`;
//! another function is converted to the function type giving `void` (`Promise<void>` beside one
//! giving `Promise<void>`).

use std::borrow::Cow;

use velt_common::Span;
use velt_syntax::ast;

use super::args::Callable;
use super::callback::{synth, Callee, Wrap};
use super::callback_wrap::Shape;
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId, TyKind};

impl FnCx<'_, '_> {
    /// The function type `t` giving `void` (`Promise<void>` for a promise of a value). `None`
    /// when `t` is no function type, or gives what takes `undefined` as it is.
    pub(crate) fn void_fn(&mut self, t: TyId) -> Option<TyId> {
        let TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        } = self.cx.ty.kind(t).clone()
        else {
            return None;
        };
        let unit = self.cx.ty.unit;
        let takes_undefined = |s: &Self, t: TyId| {
            t == unit
                || t == s.cx.ty.never
                || s.cx.ty.has_error(t)
                || s.cx.ty.core(t).is_some()
                || s.cx.dynamic(t).is_some()
                || matches!(s.cx.ty.kind(t), TyKind::Param(_) | TyKind::Op(..))
        };
        let ret = match self.cx.ty.kind(ret).clone() {
            TyKind::Promise(v, _) if takes_undefined(self, v) => return None,
            TyKind::Promise(_, err) => self.cx.ty.promise_rejecting(unit, err),
            _ if takes_undefined(self, ret) => return None,
            _ => unit,
        };
        let void = TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        };
        Some(self.cx.ty.intern(void))
    }

    /// Marks the arrows of `es`, values joined with no type from context, that give a value and
    /// stand beside one that gives nothing: they drop it (`closure.rs`). Arrows stand beside each
    /// other as the values themselves, at one position of array literals (`[["a", f], ["b", g]]`)
    /// and under one name of object literals. Whether one of them never ends.
    pub(super) fn mark_void_siblings(&mut self, es: &[&ast::Expr]) -> bool {
        self.mark_join(es, Join::Values)
    }

    /// [`Self::mark_void_siblings`] of the branches of a `?:`. One with a member that is no
    /// arrow (a named function) is joined as before (`main_ok`: the `?:` checks without marks,
    /// TypeScript's union widened to a promise of an optional value, say); only one that doesn't
    /// check that way is marked.
    pub(super) fn mark_void_branches(
        &mut self,
        cond: &ast::Expr,
        then: &ast::Expr,
        els: &ast::Expr,
        span: Span,
    ) {
        self.mark_join(&[then, els], Join::Branches(cond, then, els, span));
    }

    /// Does the `?:` check without marks ([`Self::mark_void_branches`])?
    fn main_ternary_ok(
        &mut self,
        cond: &ast::Expr,
        then: &ast::Expr,
        els: &ast::Expr,
        span: Span,
    ) -> bool {
        let outer = std::mem::replace(&mut self.main_joins, true);
        let ok = self
            .trial_with(|lw| lw.ternary(cond, then, els, None, span).ty)
            .is_some();
        self.main_joins = outer;
        ok
    }

    /// Marks `es` as [`Self::mark_void_siblings`] does, `join` saying where they are joined.
    /// Whether they are joined as before (one never ends, or `join` keeps them).
    fn mark_join(&mut self, es: &[&ast::Expr], join: Join<'_>) -> bool {
        let mut vs = vec![];
        es.iter().for_each(|e| arms(e, &mut vs));
        if vs.len() < 2 {
            return false;
        }
        let arrays: Vec<&[ast::Expr]> = (vs.iter())
            .filter_map(|e| match &e.kind {
                ast::ExprKind::Array(xs) => Some(xs.as_slice()),
                _ => None,
            })
            .collect();
        for j in 0..arrays.iter().map(|xs| xs.len()).max().unwrap_or(0) {
            let column: Vec<&ast::Expr> = arrays.iter().filter_map(|xs| xs.get(j)).collect();
            self.mark_void_siblings(&column);
        }
        let objects: Vec<&[ast::ObjectProp]> = (vs.iter())
            .filter_map(|e| match &e.kind {
                ast::ExprKind::Object(ps) => Some(ps.as_slice()),
                _ => None,
            })
            .collect();
        if let [first, _, ..] = objects.as_slice() {
            for name in first.iter().filter_map(|p| Some(prop(p)?.0)) {
                let values: Vec<Cow<ast::Expr>> = (objects.iter().copied().flatten())
                    .filter_map(prop)
                    .filter_map(|(n, v)| (n.name == name.name).then_some(v))
                    .collect();
                let values: Vec<&ast::Expr> = values.iter().map(AsRef::as_ref).collect();
                self.mark_void_siblings(&values);
            }
        }
        // Arrows are told by their bodies where those say enough, named functions and arrows with
        // a written result by their types; what another expression gives is told only where
        // something gives nothing.
        let (arrows, others): (Vec<&ast::Expr>, Vec<&ast::Expr>) = (vs.iter().copied())
            .filter(|e| may_be_fn(e))
            .partition(|e| is_arrow(e));
        let (named, others): (Vec<&ast::Expr>, Vec<&ast::Expr>) =
            others.into_iter().partition(|e| is_name(e));
        if arrows.is_empty() && named.len() + others.len() < 2 {
            return false;
        }
        let mut gives = vec![];
        let mut untyped = vec![];
        for e in arrows.into_iter().chain(named) {
            match self.gives(e, None) {
                Some(Gives::Other) => return false,
                Some(g) => gives.push((e, g)),
                None if takes_untyped(e) => untyped.push(e),
                None => {}
            }
        }
        // An arrow whose parameters are typed by context only: by the parameters of another.
        let hint = match untyped.is_empty() {
            true => None,
            false => (gives.iter())
                .find_map(|(e, _)| self.trial_type(e))
                .and_then(|t| self.params_only(t)),
        };
        for e in untyped.into_iter().filter(|_| hint.is_some()) {
            match self.gives(e, hint) {
                Some(Gives::Other) => return false,
                Some(g) => gives.push((e, g)),
                None => {}
            }
        }
        let nothing = |gs: &[(&ast::Expr, Gives)], n: Gives| gs.iter().any(|(_, g)| *g == n);
        if nothing(&gives, Gives::Nothing) || nothing(&gives, Gives::PromiseOfNothing) {
            for e in others {
                match self.gives(e, None) {
                    Some(Gives::Other) => return false,
                    Some(g) => gives.push((e, g)),
                    None => {}
                }
            }
        }
        // A value beside nothing, a promise of one beside a promise of nothing.
        let (plain, promised) = (
            nothing(&gives, Gives::Nothing),
            nothing(&gives, Gives::PromiseOfNothing),
        );
        let marks = plain != promised;
        // Beside a function that is no arrow, the members are joined as before where that checks.
        if marks && gives.iter().any(|(e, _)| !is_arrow(e)) {
            let kept = match join {
                Join::Values => false,
                Join::Branches(cond, then, els, span) => {
                    self.main_ternary_ok(cond, then, els, span)
                }
                // Their union, where that checks: each returned arrow is checked against the
                // returns before it, as a `?:`'s second branch is against the first.
                Join::Returns => returns_as_before(&vs, &gives),
            };
            if kept {
                return true;
            }
        }
        self.never_ends_first(&gives, marks);
        let never = nothing(&gives, Gives::Never);
        if !marks {
            return never;
        }
        for (e, g) in gives {
            let arrow = matches!(&e.kind, ast::ExprKind::Arrow { ret: None, .. });
            let marked = match g {
                Gives::Value if plain => true,
                Gives::AsyncValue if promised => true,
                Gives::PromiseValue if promised => true,
                _ => false,
            };
            if !marked {
                continue;
            }
            self.dropped_results.insert(e.span);
            // An arrow whose body says what it gives is checked as giving `void` (an async one
            // `Promise<void>`); another function is converted.
            if arrow && (g == Gives::Value || g == Gives::AsyncValue) {
                self.void_arrows.insert(e.span);
            }
        }
        never
    }

    /// The arrows of `gives` that never end are checked where the type of one giving a value is
    /// expected (that type giving nothing, or a promise of nothing, where the others are `marked`
    /// to drop their values): first in the join, their own type would be the others' context
    /// (`never` or `Promise<void>`, not the value's).
    fn never_ends_first(&mut self, gives: &[(&ast::Expr, Gives)], marked: bool) {
        let nevers: Vec<Span> = (gives.iter())
            .filter(|(e, g)| *g == Gives::Never && is_arrow(e))
            .map(|(e, _)| e.span)
            .collect();
        if nevers.is_empty() {
            return;
        }
        let value = gives
            .iter()
            .find(|(_, g)| matches!(g, Gives::Value | Gives::AsyncValue | Gives::PromiseValue));
        let Some(t) = value.and_then(|(e, _)| self.trial_type(e)) else {
            return;
        };
        let t = match marked {
            true => match self.void_fn(t) {
                Some(v) => v,
                None => return,
            },
            false => t,
        };
        for at in nevers {
            self.never_hints.insert(at, t);
        }
    }

    /// What the function `e` gives (`None`: it is not known), checked where
    /// `hint` is expected when given (the parameters of another, [`Self::params_only`]).
    fn gives(&mut self, e: &ast::Expr, hint: Option<TyId>) -> Option<Gives> {
        if let ast::ExprKind::Arrow {
            ret: None,
            body,
            is_async,
            ..
        } = &e.kind
        {
            match body {
                // A value, told without its type.
                _ if !may_give_nothing(body) => {
                    return Some(if *is_async {
                        Gives::AsyncValue
                    } else {
                        Gives::Value
                    })
                }
                // Each statement completes: the end is reached.
                ast::ArrowBody::Block(b) if !may_not_complete(&b.stmts) => {
                    return Some(match is_async {
                        true => Gives::PromiseOfNothing,
                        false => Gives::Nothing,
                    })
                }
                // Its type says `Promise<void>` where it never ends: told by the body.
                ast::ArrowBody::Block(_) if *is_async => {
                    return match self.ends_never(e)? {
                        true => Some(Gives::Never),
                        false => Some(Gives::PromiseOfNothing),
                    };
                }
                _ => {}
            }
        }
        let t = match hint {
            Some(h) => self.trial_with(|lw| lw.expr(e, Some(h), Want::Borrow).ty)?,
            None => self.trial_type(e)?,
        };
        if !self.is_fn_elem(t) {
            return Some(Gives::Other);
        }
        let t = self.cx.ty.core(t).unwrap_or(t);
        let TyKind::FnPtr { ret, .. } = *self.cx.ty.kind(t) else {
            return Some(Gives::Other);
        };
        let ty = &self.cx.ty;
        let is_async = matches!(&e.kind, ast::ExprKind::Arrow { is_async: true, .. });
        let gives = match ty.promise_payload(ret) {
            _ if ret == ty.unit => Gives::Nothing,
            _ if ret == ty.never => return Some(Gives::Never),
            Some(v) if v == ty.unit => Gives::PromiseOfNothing,
            Some(_) if is_async => Gives::AsyncValue,
            Some(_) => Gives::PromiseValue,
            None => Gives::Value,
        };
        // A declared function giving nothing whose end may not be reached (TypeScript says
        // `void` where it never ends, Velt too).
        if matches!(gives, Gives::Nothing | Gives::PromiseOfNothing)
            && matches!(e.kind, ast::ExprKind::Ident(_))
            && self.ends_never(e)?
        {
            return Some(Gives::Never);
        }
        Some(gives)
    }

    /// Does the function `e`, an async arrow or a name of a declared function, never end?
    /// Told by the type of its body checked as a sync arrow's, which is `never` where the end
    /// can't be reached. `None` where that is not known: a body with `await` or `yield`, a
    /// generic function, one whose check fails.
    fn ends_never(&mut self, e: &ast::Expr) -> Option<bool> {
        let at = Span {
            hi: e.span.lo,
            ..e.span
        };
        let (params, body) = match &e.kind {
            ast::ExprKind::Arrow {
                params,
                ret: None,
                body: ast::ArrowBody::Block(b),
                type_params,
                ..
            } if type_params.is_empty() => (params.clone(), b),
            ast::ExprKind::Ident(id) if !self.is_local_name(&id.name) => {
                let Some(crate::ctx::Item::Def(d)) =
                    self.cx.lookup_item_at(self.module, &id.name, id.span)
                else {
                    return Some(false);
                };
                let crate::defs::DefInfo::Fn(f) = &self.cx.info[d.0 as usize] else {
                    return Some(false);
                };
                let Some(crate::defs::FnSource::Decl(decl)) = f.source else {
                    return Some(false);
                };
                let sig = &decl.sig;
                if sig.ret.is_some() || !may_not_complete(&decl.body.stmts) {
                    return Some(false);
                }
                if !sig.generics.is_empty() {
                    return None;
                }
                let params = (sig.params.iter())
                    .map(|p| ast::ArrowParam {
                        name: p.name.clone(),
                        pattern: p.pattern.clone(),
                        ty: Some(p.ty.clone()),
                        default: p.default.clone(),
                        optional: p.optional,
                        rest: p.rest,
                    })
                    .collect();
                (params, &decl.body)
            }
            _ => return Some(false),
        };
        if suspends(body) {
            return None;
        }
        let arrow = ast::ExprKind::Arrow {
            type_params: vec![],
            params,
            ret: None,
            throws: None,
            body: ast::ArrowBody::Block(body.clone()),
            is_async: false,
        };
        let t = self.trial_type(&synth(arrow, at))?;
        match self.cx.ty.kind(t) {
            TyKind::FnPtr { ret, .. } => Some(*ret == self.cx.ty.never),
            _ => None,
        }
    }

    /// `h`, the value of `e`, checked where `exp` is expected: converted to a function giving
    /// `void` when `e` is a function marked as such ([`Self::mark_void_siblings`]; a marked arrow
    /// gives `void` already), or one is expected where no frame holds the hidden local a
    /// conversion of `h` needs (module state, a field initializer).
    pub(super) fn dropped_result(
        &mut self,
        e: &ast::Expr,
        h: hir::Expr,
        exp: Option<TyId>,
    ) -> hir::Expr {
        let marked = !self.dropped_results.is_empty() && self.dropped_results.contains(&e.span);
        if !marked && (exp.is_none() || !self.frameless() || !may_be_fn(e) || is_arrow(e)) {
            return h;
        }
        let Some(void) = self.void_fn(h.ty) else {
            return h;
        };
        let by_name = self.frameless() && self.called_by_name(e);
        let mut to = void;
        if !marked {
            // A name is wrapped by `adapted_fn_value`.
            match exp.map(|t| self.cx.ty.core(t).unwrap_or(t)) {
                Some(t) if !by_name && t != h.ty && self.gives_as_void(t, void) => to = t,
                _ => return h,
            }
        }
        // The conversion checks a call of the function, at the same place.
        self.dropped_results.remove(&e.span);
        let outer = std::mem::replace(&mut self.dropping_result, true);
        let h = if by_name {
            let shape = self.fn_shape(void);
            let callee = Callee::Named(e.clone());
            self.wrap(callee, shape, &shape.same(), Wrap::Call, Some(void))
        } else if self.frameless() {
            self.in_frame(e, to)
        } else {
            self.coerce(h, void)
        };
        self.dropping_result = outer;
        if marked {
            self.dropped_results.insert(e.span);
        }
        h
    }

    /// The function type `t` giving what is not known (`error`), for an arrow converted after a
    /// check of its own: its parameters are typed by `t`, what it gives by its body.
    pub(super) fn params_only(&mut self, t: TyId) -> Option<TyId> {
        let t = self.cx.ty.core(t).unwrap_or(t);
        let TyKind::FnPtr {
            params,
            throws,
            rest,
            ..
        } = self.cx.ty.kind(t).clone()
        else {
            return None;
        };
        let ret = self.cx.ty.error;
        Some(self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        }))
    }

    /// Does the function type `t` give what `void` does, for as many parameters?
    fn gives_as_void(&self, t: TyId, void: TyId) -> bool {
        match (self.cx.ty.kind(t), self.cx.ty.kind(void)) {
            (
                TyKind::FnPtr {
                    params: p, ret: r, ..
                },
                TyKind::FnPtr {
                    params: q, ret: s, ..
                },
            ) => p.len() == q.len() && r == s,
            _ => false,
        }
    }

    /// `(() => e)()`, `e` converted to `to` in the arrow's frame and read once.
    fn in_frame(&mut self, e: &ast::Expr, to: TyId) -> hir::Expr {
        // An empty place where `e` starts: its own is that of a marked function.
        let at = Span {
            hi: e.span.lo,
            ..e.span
        };
        let arrow = ast::ExprKind::Arrow {
            type_params: vec![],
            params: vec![],
            ret: None,
            throws: None,
            body: ast::ArrowBody::Expr(Box::new(e.clone())),
            is_async: false,
        };
        let callee = ast::ExprKind::Paren(Box::new(synth(arrow, at)));
        let call = ast::ExprKind::Call {
            callee: Box::new(synth(callee, at)),
            type_args: vec![],
            args: vec![],
            optional: false,
        };
        let inner = TyKind::FnPtr {
            params: vec![],
            ret: to,
            throws: self.cx.ty.error,
            rest: false,
        };
        let inner = self.cx.ty.intern(inner);
        let outer = self.immediate_hint.replace((at, inner));
        let h = self.expr(&synth(call, at), Some(to), Want::Move);
        self.immediate_hint = outer;
        h
    }

    /// Does `e` name a module-level function or constant, which a wrapper calls by its name (a
    /// `let` would be read when called, not once)?
    fn called_by_name(&mut self, e: &ast::Expr) -> bool {
        let ast::ExprKind::Ident(id) = &e.kind else {
            return false;
        };
        if self.is_local_name(&id.name) {
            return false;
        }
        match self.cx.lookup_item_at(self.module, &id.name, id.span) {
            Some(crate::ctx::Item::Def(d)) => match &self.cx.info[d.0 as usize] {
                crate::defs::DefInfo::Fn(_) => true,
                crate::defs::DefInfo::Global(g) => !g.mutable,
                _ => false,
            },
            _ => false,
        }
    }

    /// The shape of the parameters of the function type `t`.
    fn fn_shape(&self, t: TyId) -> Shape {
        match self.cx.ty.kind(t) {
            TyKind::FnPtr { params, rest, .. } => Shape::of(params.len(), *rest),
            _ => unreachable!("ICE: a function type"),
        }
    }

    /// The element type `elem` an array literal's context gives, when it is known; else its
    /// elements are joined ([`Self::mark_void_siblings`]).
    pub(super) fn known_elem(&mut self, elem: Option<TyId>, es: &[ast::Expr]) -> Option<TyId> {
        let elem = elem.filter(|t| !self.cx.ty.has_error(*t));
        if elem.is_none() && es.len() > 1 {
            let es: Vec<&ast::Expr> = es.iter().collect();
            self.mark_void_siblings(&es);
        }
        elem
    }

    /// The statements of the function body `b`, the values it returns joined where its result is
    /// inferred ([`Self::mark_void_siblings`]).
    pub(crate) fn fn_body_stmts(&mut self, b: &ast::Block, out: &mut Vec<hir::Stmt>) {
        if self.f.ret.is_none() {
            let mut values = vec![];
            returned_values(b, &mut values);
            self.f.returns_kept = self.mark_join(&values, Join::Returns);
        }
        self.stmts_into(&b.stmts, out);
    }

    /// [`Self::mark_void_siblings`] of the arguments passed for one type parameter.
    pub(super) fn mark_void_args(&mut self, c: &Callable, args: &[ast::Expr]) {
        if args.len() < 2 {
            return;
        }
        let params: Vec<TyId> = c.params.iter().map(|p| p.ty).collect();
        for (i, p) in params.iter().enumerate() {
            if !matches!(self.cx.ty.kind(*p), TyKind::Param(_)) || params[..i].contains(p) {
                continue;
            }
            let same: Vec<&ast::Expr> = (params.iter().zip(args))
                .filter_map(|(q, a)| (q == p).then_some(a))
                .collect();
            self.mark_void_siblings(&same);
        }
    }

    /// Is `h` the new length of an array (`xs.push(x)`), or a conditional of such?
    pub(crate) fn is_push_length(&self, h: &hir::Expr) -> bool {
        use hir::{Callee, ExprKind as H, Intrinsic as I};
        match &h.kind {
            H::Cast(x) => self.is_push_length(x),
            H::Call {
                callee: Callee::Intrinsic(I::ArrayPush),
                ..
            } => true,
            // Several items, or a spread (`push_items.rs`): the length read after them.
            H::Block(hir::Block { value: Some(v), .. }) => {
                self.is_push_length(v)
                    || matches!(
                        v.kind,
                        H::Call {
                            callee: Callee::Intrinsic(I::ArrayLen),
                            ..
                        }
                    )
            }
            H::If { then, els, .. } => self.is_push_length(then) && self.is_push_length(els),
            _ => false,
        }
    }

    /// The value `h` dropped: a block that gives nothing (a `?:` with one arm giving `void`).
    pub(crate) fn dropped_value(&mut self, h: hir::Expr) -> hir::Expr {
        let (unit, span) = (self.cx.ty.unit, h.span);
        if h.ty == unit {
            return h;
        }
        let block = hir::Block {
            stmts: vec![hir::Stmt {
                kind: hir::StmtKind::Expr(h),
                span,
            }],
            value: None,
            span,
        };
        self.mk(hir::ExprKind::Block(block), unit, span)
    }
}

/// The name and the value of the property `p` of an object literal.
fn prop(p: &ast::ObjectProp) -> Option<(&ast::Ident, Cow<'_, ast::Expr>)> {
    match p {
        ast::ObjectProp::KeyValue(name, v) => Some((name, Cow::Borrowed(v))),
        ast::ObjectProp::Shorthand(name) => {
            let value = synth(ast::ExprKind::Ident(name.clone()), name.span);
            Some((name, Cow::Owned(value)))
        }
        _ => None,
    }
}

/// What a function gives, for [`FnCx::mark_void_siblings`].
#[derive(Clone, Copy, PartialEq, Eq)]
enum Gives {
    Nothing,
    PromiseOfNothing,
    Value,
    /// An `async` arrow giving a value.
    AsyncValue,
    /// A promise of a value, not from an `async` arrow.
    PromiseValue,
    /// Never ends (its type may say `void` or `Promise<void>` all the same).
    Never,
    /// No function.
    Other,
}

/// Where functions are joined ([`FnCx::mark_join`]).
enum Join<'e> {
    /// Values side by side: array elements, properties, arguments for one type parameter.
    Values,
    /// The branches of the `?:` `cond ? then : els` at `span`.
    Branches(&'e ast::Expr, &'e ast::Expr, &'e ast::Expr, Span),
    /// The values a function returns.
    Returns,
}

/// Do the returned functions `vs` (in order), told by `gives`, check as before: each arrow gives
/// what every function returned before it gives (it is checked against them; one that never
/// ends goes with any)?
fn returns_as_before(vs: &[&ast::Expr], gives: &[(&ast::Expr, Gives)]) -> bool {
    let value = |g: &Gives| matches!(g, Gives::Value | Gives::AsyncValue | Gives::PromiseValue);
    let mut seen: Vec<bool> = vec![];
    for e in vs {
        let Some((_, g)) = gives.iter().find(|(x, _)| x.span == e.span) else {
            continue;
        };
        if is_arrow(e) && *g == Gives::Never {
            continue;
        }
        if is_arrow(e) && seen.iter().any(|v| *v != value(g)) {
            return false;
        }
        seen.push(value(g));
    }
    true
}

/// May a statement of `stmts` not complete (a call of a function giving `never`, a `throw`, a
/// loop), so the end of the function may not be reached (told without types)?
fn may_not_complete(stmts: &[ast::Stmt]) -> bool {
    use ast::{ExprKind as E, StmtKind as S};
    stmts.iter().any(|s| match &s.kind {
        S::Expr(e) => !matches!(e.kind, E::Assign { .. } | E::Update { .. }),
        S::Var(v) => v
            .init
            .as_ref()
            .is_some_and(|e| matches!(e.kind, E::Call { .. } | E::Await(_) | E::New { .. })),
        S::Block(b) | S::Unsafe(b) => may_not_complete(&b.stmts),
        S::If { els: None, .. } => false,
        S::Throw(_)
        | S::If { .. }
        | S::Try { .. }
        | S::Switch { .. }
        | S::While { .. }
        | S::DoWhile { .. }
        | S::For { .. }
        | S::ForOf { .. }
        | S::Labeled { .. } => true,
        _ => false,
    })
}

/// Does block `b` hold an `await` or a `yield` (in nested functions too: told without types)?
fn suspends(b: &ast::Block) -> bool {
    struct Find(bool);
    impl<'a> velt_syntax::visit::Visit<'a> for Find {
        fn expr(&mut self, e: &'a ast::Expr) {
            self.0 |= matches!(
                e.kind,
                ast::ExprKind::Await(_) | ast::ExprKind::Yield { .. }
            );
        }
        fn stmt(&mut self, s: &'a ast::Stmt) {
            self.0 |= matches!(s.kind, ast::StmtKind::ForOf { is_await: true, .. });
        }
    }
    let mut find = Find(false);
    velt_syntax::visit::walk_block(b, &mut find);
    find.0
}

/// Is `e` an arrow with a parameter whose type is not written?
fn takes_untyped(e: &ast::Expr) -> bool {
    matches!(&e.kind, ast::ExprKind::Arrow { params, .. } if params.iter().any(|p| p.ty.is_none()))
}

fn is_arrow(e: &ast::Expr) -> bool {
    matches!(e.kind, ast::ExprKind::Arrow { .. })
}

fn is_name(e: &ast::Expr) -> bool {
    matches!(
        e.kind,
        ast::ExprKind::Ident(_) | ast::ExprKind::Member { .. }
    )
}

/// May `e` be a function (told without its type)?
fn may_be_fn(e: &ast::Expr) -> bool {
    use ast::ExprKind as A;
    is_arrow(e)
        || is_name(e)
        || matches!(
            e.kind,
            A::Call { .. } | A::Index { .. } | A::NonNull(_) | A::Cast { .. } | A::Await(_)
        )
        || matches!(
            e.kind,
            A::Binary {
                op: ast::BinaryOp::Nullish | ast::BinaryOp::Or | ast::BinaryOp::And,
                ..
            }
        )
}

/// May the arrow body `b` give nothing (told without its types)?
fn may_give_nothing(b: &ast::ArrowBody) -> bool {
    match b {
        ast::ArrowBody::Block(b) => !crate::nested_closures::scan::returns_value(b),
        ast::ArrowBody::Expr(e) => expr_may_give_nothing(e),
    }
}

fn expr_may_give_nothing(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Paren(x) | ast::ExprKind::Await(x) => expr_may_give_nothing(x),
        ast::ExprKind::Cond { then, .. } => expr_may_give_nothing(then),
        ast::ExprKind::Unary { op, .. } => *op == ast::UnaryOp::Void,
        ast::ExprKind::Call { .. } => true,
        _ => false,
    }
}

/// `e`, or the arms of a conditional.
fn arms<'e>(e: &'e ast::Expr, out: &mut Vec<&'e ast::Expr>) {
    match &e.kind {
        ast::ExprKind::Paren(x) => arms(x, out),
        ast::ExprKind::Cond { then, els, .. } => {
            arms(then, out);
            arms(els, out);
        }
        _ => out.push(e),
    }
}

/// The values of the `return`s of body `b`, outside nested functions.
fn returned_values<'e>(b: &'e ast::Block, out: &mut Vec<&'e ast::Expr>) {
    b.stmts.iter().for_each(|s| stmt_returned(s, out));
}

fn stmt_returned<'e>(s: &'e ast::Stmt, out: &mut Vec<&'e ast::Expr>) {
    use ast::StmtKind as S;
    match &s.kind {
        S::Return(Some(e)) => out.push(e),
        S::If { then, els, .. } => {
            returned_values(then, out);
            if let Some(s) = els {
                stmt_returned(s, out);
            }
        }
        S::While { body, .. }
        | S::DoWhile { body, .. }
        | S::For { body, .. }
        | S::ForOf { body, .. } => returned_values(body, out),
        S::Block(b) | S::Unsafe(b) => returned_values(b, out),
        S::Labeled { body, .. } => stmt_returned(body, out),
        S::Switch { cases, .. } => {
            for c in cases {
                c.body.iter().for_each(|s| stmt_returned(s, out));
            }
        }
        S::Try {
            body,
            catch,
            finally,
        } => {
            returned_values(body, out);
            if let Some((_, c)) = catch {
                returned_values(c, out);
            }
            if let Some(f) = finally {
                returned_values(f, out);
            }
        }
        _ => {}
    }
}
