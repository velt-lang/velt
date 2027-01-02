//! A function whose parameters are wider than those of the function type it is used as
//! (`(v: any) => …` where `(x: number) => void` is expected: a `then` callback, an array
//! callback, a function stored in a typed variable or passed to a generic function), or whose
//! result type is narrower (`() => void` where `() => any` is expected, an async
//! `() => Promise<R>` where `() => R | Promise<R>` is, #943), as TypeScript allows (it compares parameters bivariantly; Velt takes the half where each
//! expected parameter type converts to the function's own as an argument would, an `any` to a
//! `number` too, checked at run time). The function is wrapped,
//! `{ const f = value; (p…) => f(p…) }` (`adapt_fn`), the arrow typed by the expected type, so
//! each argument is converted where the wrapper calls the function (`ToDyn` for an `any`, to
//! the union, the interface, …) and its result converts to the expected one. A function value
//! is never used as a function of another type as it is: its parameters would read arguments
//! laid out differently (#1454).

use velt_syntax::ast;

use super::callback::Wrap;
use super::callback_wrap::{Arg, Plan, Shape};
use crate::body::recheck::Mark;
use crate::body::{FnCx, LocalKind};
use crate::fn_hiding::Origin;
use crate::hir::{self, ExprKind as H, LocalId, TyId, TyKind, UseMode};

impl FnCx<'_, '_> {
    /// `e`, a function, adapted to the function type `exp` where the two differ the way TS
    /// allows (`const f: (s: string) => void = count`, a named function taking optional
    /// parameters past `exp`'s: `callback`), converted to `exp`; `None` when `e` is checked as
    /// it is.
    pub(crate) fn adapted_fn_value(&mut self, e: &ast::Expr, exp: TyId) -> Option<hir::Expr> {
        if let Some(h) = self.frameless_named_fn(e, Some(exp)) {
            return Some(self.coerce(h, exp));
        }
        let fn_ty = self.cx.ty.core(exp).unwrap_or(exp);
        match self.cx.ty.kind(fn_ty) {
            TyKind::FnPtr { .. } => {
                self.callback_adapter(e, exp, super::callback::CallbackMode::Plain)
            }
            _ => None,
        }
    }

    /// The value of property `name` (`value`, or the variable `name` itself for `{ name }`)
    /// named by a function, adapted to the property's function type `exp` as a variable's
    /// initializer is ([`Self::adapted_fn_value`]): `{ patch }` where `patch` takes a defaulted
    /// parameter the field's type doesn't pass.
    pub(super) fn adapted_prop_fn(
        &mut self,
        name: &ast::Ident,
        value: Option<&ast::Expr>,
        exp: Option<TyId>,
    ) -> Option<hir::Expr> {
        let exp = exp?;
        let fn_ty = self.cx.ty.core(exp).unwrap_or(exp);
        if !matches!(self.cx.ty.kind(fn_ty), TyKind::FnPtr { .. }) {
            return None;
        }
        let shorthand;
        let e = match value {
            Some(v) => v,
            None => {
                shorthand = super::callback::synth(ast::ExprKind::Ident(name.clone()), name.span);
                &shorthand
            }
        };
        match &e.kind {
            ast::ExprKind::Ident(_) => self.adapted_fn_value(e, exp),
            ast::ExprKind::Member { .. } if self.frameless() => {
                self.frameless_result_widened(e, exp)
            }
            _ => None,
        }
    }

    /// `h`, a function, as the function type `exp` whose parameters convert to its own and
    /// whose result its result converts to (module docs); `Err` gives `h` back when they don't.
    pub(super) fn widened_params(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        // A callback's result that the call still infers (`map`'s `U`) is the function's own,
        // where the conversion passes every argument on to what `h` holds (rest_wrappers.rs).
        let exp = match self.settled_as(h.ty, exp) {
            Some(t) if self.unwraps_rest(h.ty, t) => t,
            _ => exp,
        };
        // A module-level constant or a field initializer has no frame for the hidden local.
        if self.frameless() || !self.fn_widens(h.ty, exp, true) {
            return Err(h);
        }
        // Its result or a parameter holding the same two types converts only as it is.
        if !self.cx.wraps_fn(h.ty, exp) {
            return Err(h);
        }
        // Checked as a trial: what doesn't convert is reported by the wrapper's check, rolled
        // back to the mismatch the caller reports.
        let mark = Mark::here(self.cx);
        let frames = self.trial_frames();
        let keep = h.clone();
        let (from, span, exact) = (h.ty, h.span, self.exact_fn(&h));
        let made = self.adapt_fn(h, exp);
        let fits = matches!(&made, Ok(w) if !mark.own_failed(self.cx) && w.ty == exp);
        self.cx.wrapped_fn(fits);
        match made {
            Ok(w) if fits => {
                // A rest parameter taking only `exp`'s arguments hides the others; a function
                // taking fewer parameters is widened (`crate::fn_hiding`).
                if matches!(self.cx.ty.kind(from), TyKind::FnPtr { rest: true, .. })
                    && matches!(self.cx.ty.kind(exp), TyKind::FnPtr { rest: false, .. })
                {
                    self.cx.note_hide(exp, span, true);
                }
                match self.unwraps_rest(from, exp) {
                    true => (self.cx).note_fn_widen_unwrapping(from, exp, span, exact),
                    false => self.cx.note_fn_widen(from, exp, span, exact),
                }
                Ok(w)
            }
            made => {
                // Refused only for what the function throws or rejects with: those errors go
                // where the value is stored, as those of a function value that needs no wrapper.
                let throws = (made.ok()).filter(|w| !mark.own_failed(self.cx) && w.ty != exp);
                mark.rollback(self.cx);
                self.restore_trial_frames(frames);
                let seeded = match throws {
                    Some(w) => {
                        self.cx.fn_throws_differ(w.ty, exp);
                        self.cx.fn_sites.fn_value_seeded == Some(w.ty)
                    }
                    None => self.cx.seed_rejections(from, exp),
                };
                if seeded {
                    self.cx.fn_sites.fn_value_seeded = Some(from);
                }
                Err(keep)
            }
        }
    }

    /// Function type `exp` with the result and error types checking hasn't settled taken from
    /// `from`; `None` when it has none, or `from`'s are no better.
    fn settled_as(&mut self, from: TyId, exp: TyId) -> Option<TyId> {
        if self.settled(exp) || !self.settled(from) {
            return None;
        }
        let (own, throws_own) = match self.cx.ty.kind(from) {
            TyKind::FnPtr { ret, throws, .. } => (*ret, *throws),
            _ => return None,
        };
        let TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        } = self.cx.ty.kind(exp).clone()
        else {
            return None;
        };
        let error = self.cx.ty.error;
        let pick = |t: TyId, own: TyId| if t == error { own } else { t };
        let t = TyKind::FnPtr {
            params,
            ret: pick(ret, own),
            throws: pick(throws, throws_own),
            rest,
        };
        let t = self.cx.ty.intern(t);
        self.settled(t).then_some(t)
    }

    /// For each parameter of an arrow (`params`, typed `own`) checked against a function type
    /// passing `exp`: the type passed when the arrow's declared type is wider (`(v: any) => …`
    /// for `(x: number) => void`). Such a parameter takes the passed type and converts to the
    /// declared one where the arrow starts (`widened_param`), as `(n: number) => { let v: any =
    /// n; … }` would: the closure is of the expected type, so no wrapper calls it. `None` for a
    /// parameter taken as it is (no annotation, the same type, a rest parameter, an optional one or
    /// one with a default: those keep their own rules, and one the passed type doesn't convert to,
    /// which the arrow's type then reports as the mismatch it is). A pattern too, but in a module
    /// constant or a field initializer, where no wrapper can convert what is passed (`frameless`).
    /// `std_ints`: which parameters take an index of a standard callback, a number in the body.
    pub(super) fn entry_widened(
        &mut self,
        params: &[ast::ArrowParam],
        own: &[TyId],
        exp: Option<&[TyId]>,
        std_ints: &[bool],
        n_params: usize,
    ) -> Vec<Option<TyId>> {
        let mut out = vec![None; params.len()];
        let Some(exp) = exp else {
            return out;
        };
        // The arrow's own frame is open.
        let frameless = self.detached && self.outer.len() == 1;
        for (k, p) in params.iter().enumerate().take(n_params) {
            let (Some(&o), Some(&e)) = (own.get(k), exp.get(k)) else {
                break;
            };
            let plain = p.ty.is_some()
                && !p.rest
                && !p.optional
                && (p.pattern.is_none() || frameless)
                && p.default.is_none();
            // A `never` is never passed (the reason of a promise that can't reject): the
            // arrow is called by no one, and keeps its own type.
            if plain
                && !self.cx.ty.is_bottom(e)
                && !self.cx.ty.has_error(o)
                && !self.cx.ty.has_error(e)
                && self.param_differs(o, e)
            {
                // A standard callback's index is a number first (`widened_param`).
                let index = std_ints.get(k) == Some(&true) && self.cx.ty.is_int(e);
                let from = if index { self.cx.ty.f64 } else { e };
                if from == o || self.passed_converts(from, o, p.name.span) {
                    out[k] = Some(e);
                }
            }
        }
        out
    }

    /// The hidden parameter of type `passed` for the arrow parameter `p` declared `own`, and the
    /// statement binding `p` to it converted (`entry_widened`). `std_int`: `p` takes an index
    /// of a standard callback (`xs.map((x, i: number) => …)`), an integer that is a number in
    /// the body, as when `i` is not annotated.
    pub(super) fn widened_param(
        &mut self,
        p: &ast::ArrowParam,
        passed: TyId,
        own: TyId,
        std_int: bool,
    ) -> (LocalId, hir::Stmt) {
        let span = p.name.span;
        let hidden = format!("#passed{}", self.f.locals.len());
        let l = self.new_local(&hidden, passed, false, span, LocalKind::Param);
        let mode = if self.cx.is_copy(passed) {
            UseMode::Copy
        } else {
            UseMode::Move
        };
        let mut read = self.mk(H::Local(l, mode), passed, span);
        // A standard callback's index (an integer) is a number, then converts (to an `any`, a
        // union with `number`, …): an `any` holds a number, as in JS.
        if std_int && self.cx.ty.is_int(passed) {
            let f64_ = self.cx.ty.f64;
            read = self.mk(H::Cast(Box::new(read)), f64_, span);
        }
        let init = match self.try_coerce(read, own) {
            // `entry_widened` tried it: reached only for what it couldn't see (none known).
            Ok(h) => h,
            Err(h) => {
                self.report_mismatch(own, &h);
                h
            }
        };
        self.f.param_names.push(span);
        let shadow = self.declare_local_mut(&p.name, own, LocalKind::Let, true);
        self.note_readonly_array(shadow, p.ty.as_deref());
        let stmt = hir::Stmt {
            kind: hir::StmtKind::Let {
                local: shadow,
                init: Some(init),
            },
            span,
        };
        (l, stmt)
    }

    /// Does a value of type `from` convert to `to` (tried on a hidden local, rolled back)?
    pub(super) fn passed_converts(
        &mut self,
        from: TyId,
        to: TyId,
        span: velt_common::Span,
    ) -> bool {
        let mark = Mark::here(self.cx);
        let frames = self.trial_frames();
        let l = self.new_local("#trial", from, false, span, LocalKind::Let);
        let mode = if self.cx.is_copy(from) {
            UseMode::Copy
        } else {
            UseMode::Move
        };
        let read = self.mk(H::Local(l, mode), from, span);
        let ok = self.try_coerce(read, to).is_ok() && !mark.own_failed(self.cx);
        mark.rollback(self.cx);
        self.restore_trial_frames(frames);
        ok
    }

    /// What `h` is known to be (`crate::fn_hiding`): an arrow or a declared function, whose
    /// type lists all its parameters; a local of the body being checked (not a closure's),
    /// whose writes (and a parameter's arguments) the pass reads; or, in a closure, a `const`
    /// holding a closure (which the pass doesn't take to be that closure when it is a wrapper).
    pub(super) fn exact_fn(&self, h: &hir::Expr) -> Origin {
        match &h.kind {
            H::Closure(d) | H::FnRef(d, _) => Origin::Closure(*d),
            H::Call {
                callee: hir::Callee::Def(g, _),
                ..
            } => Origin::Returned(*g),
            // A variable shared instead of moved (`names.rs`, in a `try` with a `catch`) is
            // that variable's value.
            H::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::Share),
                args,
                ..
            } if matches!(args.as_slice(), [a] if matches!(a.kind, H::Local(..))) => {
                self.exact_fn(&args[0])
            }
            H::Local(l, _) => match (self.cx.checking.last(), self.f.closure_consts.get(l)) {
                (Some(d), _) if self.outer.is_empty() => Origin::Local(*d, *l),
                (_, Some(c)) => Origin::Closure(*c),
                _ => Origin::Unknown,
            },
            _ => Origin::Unknown,
        }
    }

    /// Does a function field of type `from` convert to `to` for an object copy
    /// (`object_copy`): a wrapper of the shapes [`Self::fn_widens`] takes, one taking fewer
    /// parameters included (the copy's function passes the first ones, as a function value's
    /// wrapper does; #3038), whose conversions check, tried on a hidden local? Also a nullable
    /// function (`(() => T) | null` as `((x: A) => T) | null`), which converts as such a value
    /// does: `null` as it is, a function through the wrapper.
    pub(super) fn fn_field_widens(&mut self, from: TyId, to: TyId) -> bool {
        let (f, t) = match (self.cx.ty.opt_payload(from), self.cx.ty.opt_payload(to)) {
            (Some(f), Some(t)) => (f, t),
            _ => (from, to),
        };
        !self.frameless()
            && self.fn_widens(f, t, true)
            && self.passed_converts(from, to, velt_common::Span::default())
    }

    /// Do two parameter types differ as values (not two forms of one object type, the same but
    /// for `readonly`, or function types the same but for their error-set variables)?
    fn param_differs(&mut self, a: TyId, b: TyId) -> bool {
        a != b
            && self.cx.canon(a) != self.cx.canon(b)
            && !self.cx.same_layout(a, b)
            && self.cx.plain_type(a) != self.cx.plain_type(b)
    }

    /// Where no frame holds the hidden local `widened_params` keeps a function value in (a
    /// module-level constant, a field initializer): an arrow with a rest parameter of a wider
    /// type (`(...ys: any[]) => …` for `(...xs: number[]) => void`), checked by its own
    /// parameter types and called in place by a wrapper typed by `exp`, which passes the rest
    /// arguments on as a new array (`immediate_wrapper`; other parameters convert where the
    /// arrow starts, `entry_widened`). `None` when its parameters are the expected ones, or the
    /// wrapper doesn't check (the arrow's own check reports what is wrong).
    pub(super) fn frameless_widened_params(
        &mut self,
        e: &ast::Expr,
        exp: Option<TyId>,
    ) -> Option<hir::Expr> {
        let ast::ExprKind::Arrow { params, .. } = &e.kind else {
            return None;
        };
        if !self.frameless() || !params.last().is_some_and(|p| p.rest) {
            return None;
        }
        let fn_ty = self.hint(exp)?;
        let TyKind::FnPtr {
            params: want,
            ret,
            throws,
            rest: true,
        } = self.cx.ty.kind(fn_ty).clone()
        else {
            return None;
        };
        if params.len() != want.len() || self.cx.ty.has_error(fn_ty) {
            return None;
        }
        let mut own = Vec::with_capacity(want.len());
        for (p, &w) in params.iter().zip(&want) {
            own.push(match &p.ty {
                Some(t) => self.resolve_quiet(t)?,
                None => w,
            });
        }
        if !own
            .iter()
            .zip(&want)
            .any(|(&o, &w)| self.param_differs(o, w))
        {
            return None;
        }
        let inner = self.cx.ty.intern(TyKind::FnPtr {
            params: own,
            ret,
            throws,
            rest: true,
        });
        let shape = Shape::of(want.len(), true);
        self.widen_trial(fn_ty, |s| {
            s.immediate_wrapper(e, inner, (shape, &shape.same()), Wrap::Call, exp)
        })
    }

    /// Where no frame holds a hidden local: a module-level function or constant `arg` (named,
    /// it captures nothing) whose parameter types are wider than `exp`'s, or whose result type
    /// differs where `exp` returns `any` or `unknown` (a promise, a number, #4021), wrapped as
    /// `(p…) => f(p…)` calling it by name.
    pub(super) fn frameless_named_widened(
        &mut self,
        arg: &ast::Expr,
        exp: TyId,
    ) -> Option<hir::Expr> {
        if !self.frameless() {
            return None;
        }
        if let Some(h) = self.frameless_result_widened(arg, exp) {
            return Some(h);
        }
        if !matches!(arg.kind, ast::ExprKind::Ident(_)) {
            return None;
        }
        let fn_ty = self.cx.ty.core(exp).unwrap_or(exp);
        let TyKind::FnPtr {
            params: want,
            ret: want_ret,
            rest,
            ..
        } = self.cx.ty.kind(fn_ty).clone()
        else {
            return None;
        };
        if self.cx.ty.has_error(fn_ty) {
            return None;
        }
        let top = matches!(
            self.cx.dynamic(want_ret),
            Some(crate::any::Dynamic::Any | crate::any::Dynamic::Unknown)
        );
        let sig = self.named_fn_sig(arg, top);
        // A module constant (not a generic function, which has no signature here either: it is
        // wrapped by name, its type arguments inferred from `exp` in the wrapper).
        let constant = sig.is_none() && self.names_module_constant(arg);
        let (own, own_rest, own_ret) = match sig {
            Some(sig) => (sig.params, sig.rest, sig.ret),
            // A module-level constant holding a function: its type, read without a trace.
            None => {
                let mark = Mark::here(self.cx);
                let frames = self.trial_frames();
                let t = self.expr(arg, None, crate::body::Want::Move).ty;
                mark.rollback(self.cx);
                self.restore_trial_frames(frames);
                match self.cx.ty.kind(t) {
                    TyKind::FnPtr {
                        params, rest, ret, ..
                    } => (params.clone(), *rest, Some(*ret)),
                    _ => return None,
                }
            }
        };
        let shape = Shape::of(want.len(), rest);
        // A function taking fewer parameters gets the first ones (#943).
        let fewer = !own_rest && own.len() < shape.fixed;
        // Its result converts to `any` or `unknown` in the wrapper.
        let result = top && own_ret.is_some_and(|r| r != want_ret && !self.cx.ty.has_error(r));
        if !fewer
            && (Shape::of(own.len(), own_rest) != shape
                || !result
                    && !own
                        .iter()
                        .zip(&want)
                        .any(|(&o, &w)| self.param_differs(o, w)))
        {
            return None;
        }
        let plan = match fewer {
            true => Plan::one((0..own.len()).map(Arg::Param).collect()),
            false => shape.same(),
        };
        let callee = super::callback::Callee::Named(arg.clone());
        let w = self.widen_trial(fn_ty, |s| {
            s.wrap(callee, shape, &plan, Wrap::Call, Some(exp))
        })?;
        if !constant {
            return Some(w);
        }
        Some(self.wrapped_constant(arg, fn_ty, w))
    }

    /// Where no frame holds a hidden local: a function that a constant or a member holds (`{ handler:
    /// api.load }`), whose result is one of the union `exp` returns, converted in a body
    /// ([`Self::converted_in_body`]).
    fn frameless_result_widened(&mut self, arg: &ast::Expr, exp: TyId) -> Option<hir::Expr> {
        let held = match &arg.kind {
            ast::ExprKind::Ident(_) => self.names_module_constant(arg),
            _ => super::callback::is_name(arg) && self.named_fn_sig(arg, false).is_none(),
        };
        let fn_ty = self.cx.ty.core(exp).unwrap_or(exp);
        let (
            true,
            TyKind::FnPtr {
                params, ret, rest, ..
            },
        ) = (held, self.cx.ty.kind(fn_ty).clone())
        else {
            return None;
        };
        // What a method throws is not known here: what the function given does.
        let unknown = |t: &TyId| self.cx.ty.has_error(*t);
        if params.iter().chain([&ret]).any(unknown) {
            return None;
        }
        let mark = Mark::here(self.cx);
        let frames = self.trial_frames();
        let have = self.expr(arg, None, crate::body::Want::Move).ty;
        mark.rollback(self.cx);
        self.restore_trial_frames(frames);
        let TyKind::FnPtr {
            ret: own, throws, ..
        } = *self.cx.ty.kind(have)
        else {
            return None;
        };
        if self.cx.ty.has_error(own) || !self.result_widens(own, ret) {
            return None;
        }
        let to = self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        });
        let made = self.converted_in_body(arg, to)?;
        // Only the constant itself is read again: a getter on the way to the member runs once.
        // Not a class (`{ f: A.s }`) or a namespace, which are no values and are there before any.
        let mut root = arg;
        while let ast::ExprKind::Member { object, .. } = &root.kind {
            root = object;
        }
        let value = match &root.kind {
            ast::ExprKind::Ident(id) => {
                let item = self.cx.lookup_item_at(self.module, &id.name, id.span);
                matches!(item, Some(crate::ctx::Item::Def(d)) if self.cx.global(d).is_some())
            }
            _ => true,
        };
        Some(match value {
            true => self.after_reading(root, made),
            false => made,
        })
    }

    /// Does `arg` name a module-level value that is no function declaration (a `const`)?
    fn names_module_constant(&mut self, arg: &ast::Expr) -> bool {
        let ast::ExprKind::Ident(id) = &arg.kind else {
            return false;
        };
        if self.peek_local_ty(&id.name).is_some() {
            return false;
        }
        // An imported name is its defining item's (`Item::Def`), also through a re-export.
        match self.cx.lookup_item_at(self.module, &id.name, id.span) {
            Some(crate::ctx::Item::Def(d)) => {
                !matches!(self.cx.info[d.0 as usize], crate::defs::DefInfo::Fn(_))
            }
            _ => false,
        }
    }

    /// A module constant `arg` converted to `exp` ([`Self::converted_in_body`]); `w`, the wrapper
    /// calling it by name, when that doesn't check.
    fn wrapped_constant(&mut self, arg: &ast::Expr, exp: TyId, w: hir::Expr) -> hir::Expr {
        let value = self.converted_in_body(arg, exp).unwrap_or(w);
        self.after_reading(arg, value)
    }

    /// The function `arg` names converted to `exp`: `(() => arg)()`, the arrow typed `() => exp`,
    /// so the conversion is made in its body, where a frame holds the hidden local, and the
    /// value stands for the function named (`viaConst === typed`, as in Node, `hir::
    /// Program::fn_wrappers`). `None` when the arrow doesn't check.
    fn converted_in_body(&mut self, arg: &ast::Expr, exp: TyId) -> Option<hir::Expr> {
        let span = arg.span;
        let thunk = ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind: ast::ExprKind::Arrow {
                type_params: vec![].into(),
                params: vec![].into(),
                ret: None,
                throws: None,
                body: ast::ArrowBody::Expr(Box::new(arg.clone())),
                is_async: false,
            },
            span,
        };
        let thunk_ty = self.cx.ty.intern(TyKind::FnPtr {
            params: vec![],
            ret: exp,
            throws: self.cx.ty.never,
            rest: false,
        });
        self.widen_trial(exp, |s| {
            let c = s.closure(&thunk, Some(thunk_ty), false);
            let call = H::Call {
                callee: hir::Callee::Indirect(Box::new(c)),
                args: vec![],
            };
            s.mk(call, exp, span)
        })
    }

    /// Where no frame holds a hidden local: the argument `h`, the function `arg` gives, whose type was
    /// told before the parameter's was (`[...names.flatMap(keys)]` of a module constant, where `U` is
    /// what `keys` returns), converted to `exp` in a body, as in a function.
    pub(super) fn frameless_arg(
        &mut self,
        h: hir::Expr,
        arg: Option<&ast::Expr>,
        exp: TyId,
    ) -> hir::Expr {
        let differs = self.frameless() && h.ty != exp && self.fn_widens(h.ty, exp, true);
        let Some(arg) = arg.filter(|_| differs) else {
            return h;
        };
        match self.try_coerce(h, exp) {
            Ok(h) => h,
            Err(h) => self.converted_in_body(arg, exp).unwrap_or(h),
        }
    }

    /// `value`, made of the constant `arg`, which is read where the value is made too, so a read
    /// before its initializer runs is reported as for any other (`crate::module_state`, #4021).
    fn after_reading(&mut self, arg: &ast::Expr, value: hir::Expr) -> hir::Expr {
        let read = self.expr(arg, None, crate::body::Want::Move);
        let (ty, span) = (value.ty, value.span);
        let block = hir::Block {
            stmts: vec![hir::Stmt {
                kind: hir::StmtKind::Expr(read),
                span,
            }],
            value: Some(Box::new(value)),
            span,
        };
        self.mk(H::Block(block), ty, span)
    }

    /// `make()` kept when it reports nothing and gives a `fn_ty`, else rolled back.
    fn widen_trial(
        &mut self,
        fn_ty: TyId,
        make: impl FnOnce(&mut Self) -> hir::Expr,
    ) -> Option<hir::Expr> {
        let mark = Mark::here(self.cx);
        let frames = self.trial_frames();
        let w = make(self);
        if !mark.own_failed(self.cx) && w.ty == fn_ty {
            return Some(w);
        }
        mark.rollback(self.cx);
        self.restore_trial_frames(frames);
        None
    }

    /// Are `from` and `to` function types of the same shape whose parameter or result types
    /// differ, or is `from` one taking fewer parameters, or a rest parameter for `to`'s fixed
    /// ones? `fewer`: a function taking fewer parameters counts.
    /// Whether each of `to`'s converts to `from`'s, and `from`'s result and errors to `to`'s,
    /// is what the wrapper's check finds (the conversions of arguments and results, object
    /// copies included). But for a result that never arrives: only a function that gives none
    /// converts to one (#4929). The wrapper's check doesn't ask, as an arrow whose context
    /// expects `never` has the result of its body (`closure`, `never_ctx`).
    pub(super) fn fn_widens(&self, from: TyId, to: TyId, fewer: bool) -> bool {
        let t = &self.cx.ty;
        match (t.kind(from), t.kind(to)) {
            (
                TyKind::FnPtr {
                    params: fp,
                    ret: fr,
                    rest: frest,
                    ..
                },
                TyKind::FnPtr {
                    params: tp,
                    ret: tr,
                    rest: trest,
                    ..
                },
            ) => {
                let same = fp.len() == tp.len() && frest == trest && (fp != tp || fr != tr);
                // Fewer parameters: the wrapper passes the first ones (#943).
                let fewer = fewer && !frest && fp.len() < tp.len() - usize::from(*trest);
                // A rest parameter for fixed ones (`(...args: unknown[]) => R` as a `(p1: T1)
                // => R`): the wrapper's call packs the arguments past `from`'s fixed ones.
                let packs =
                    *frest && !*trest && fp.len() <= tp.len() + 1 && !self.packs_absent(from, to);
                let arrives = t.is_bottom(*tr) && !t.is_bottom(*fr);
                (same || fewer || packs) && !arrives && !t.has_error(from) && !t.has_error(to)
            }
            _ => false,
        }
    }

    /// Would the wrapper for a rest parameter taking `to`'s fixed ones put a parameter into the
    /// rest array that may be left out (`b?: number`, or any type admitting `undefined`)? A
    /// function type doesn't record which arguments a call passed, so the wrapper would pass
    /// `undefined` for a missing one, and the rest array would be one longer than in Node.
    fn packs_absent(&self, from: TyId, to: TyId) -> bool {
        let t = &self.cx.ty;
        let (
            TyKind::FnPtr {
                params: fp,
                rest: true,
                ..
            },
            TyKind::FnPtr {
                params: tp,
                rest: false,
                ..
            },
        ) = (t.kind(from), t.kind(to))
        else {
            return false;
        };
        let fixed = fp.len().saturating_sub(1);
        tp.iter().skip(fixed).any(|p| self.may_be_absent(*p))
    }

    /// May an argument of parameter type `p` be left out of a call: an optional parameter's
    /// `T | undefined`, or `void`?
    pub(super) fn may_be_absent(&self, p: TyId) -> bool {
        let t = &self.cx.ty;
        t.nothing_of(p).is_some_and(|n| n.has_undefined()) || matches!(t.kind(p), TyKind::Unit)
    }

    /// The note on a mismatch of function type (or callable object type) `found` where `exp`
    /// is expected that [`Self::packs_absent`] refused.
    pub(super) fn packs_absent_note(&mut self, exp: TyId, found: TyId) -> Option<String> {
        let (f, e) = match (self.call_type(found), self.call_type(exp)) {
            (Some(f), Some(e)) => (f, e),
            _ => return None,
        };
        if !self.packs_absent(f, e) {
            return None;
        }
        Some(self.absent_rest_note())
    }

    /// Why a rest parameter doesn't take arguments that may be left out.
    pub(super) fn absent_rest_note(&self) -> String {
        "a function with a rest parameter is not converted to a function type whose parameters past its fixed ones may be left out (optional or admitting `undefined`): a function type doesn't record how many arguments a call passed, so the rest array would hold an `undefined` for each one left out, which Node's would not; declare the expected parameters required, or write the function's parameters as they are expected (`(a, b?) => …`)".to_string()
    }

    /// `t` itself when it is a function type, or the function of a callable object type.
    pub(super) fn call_type(&mut self, t: TyId) -> Option<TyId> {
        if matches!(self.cx.ty.kind(t), TyKind::FnPtr { .. }) {
            return Some(t);
        }
        if !self.cx.is_callable_object(t) {
            return None;
        }
        let TyKind::Adt(d, args) = self.cx.ty.kind(t).clone() else {
            return None;
        };
        let f = self.cx.adt(d)?.fields.first()?.ty;
        Some(self.cx.subst(f, &args))
    }
}
