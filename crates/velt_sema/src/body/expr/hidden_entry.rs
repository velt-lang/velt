//! Rest entries of hidden arrows (#4681). An arrow taking optional or defaulted parameters past
//! the function type it is a value of (`const f: () => string = (x?: number) => …`, a hide of
//! `crate::fn_hiding`) is compiled as that type: a call through it passes the parameters it
//! lists, and the closure sets the others to their defaults. In JavaScript the function keeps
//! them, so a call through `any`, or through a type taking more parameters the value is widened
//! to, passes them on.
//!
//! So the arrow is checked a second time as its **rest entry**, a closure of type `(...args:
//! unknown[]) => R` (R and the error set the arrow's) whose parameters are locals read from the
//! rest array (`args.at(k)` cast to the parameter's type, `T | undefined` for a defaulted `T`,
//! whose default the entry applies to a missing argument: `default_prologue`). The entry
//! captures what the arrow does, in the same order and modes, so it runs on the arrow's
//! environment: `hir::FnWrapped::Hidden` records it, lowering puts its code in the arrow's
//! environment header, and the rest wrapper paths (`rest_wrappers.rs`: `IsRestWrapper`,
//! `RestOf`, the `any` apply slot) call it with every argument, as they call a rest wrapper's
//! function. A call through the arrow's own type stays a call of the arrow.
//!
//! Only arrows that are no async function, closure group member or std callback, without
//! parameter patterns, a rest parameter or widened parameters, get an entry, where the types are
//! settled; any other stays a plain hide.
//!
//! A wrapper of a declared function or function value taking such parameters (`callback.rs`
//! `wrap`, recorded as `HiddenLocal` / `HiddenFn`) and a method value's closure whose method
//! does (`method_value.rs`, `Hidden`) get an entry too, a wrapper arrow `(...#args) =>
//! f((#args.at(0) as any), …)` that leaves out the trailing arguments not passed, so the
//! function fills in its defaults ([`FnCx::wrapper_entry`]). It captures what the wrapper does
//! (the local holding the function, the receiver).
//!
//! The ownership passes may change a closure's capture modes or make its captures cells after
//! this: `crate::ownership::sync_hidden_entries` gives the entry the same.

use velt_common::Span;
use velt_syntax::ast;

use super::callback::synth;
use super::callback_wrap::{plan, rest_call, wrapper, Arg, Plan, Shape};
use crate::body::{FnCx, LocalKind, Want};
use crate::hir::{self, DefId, Nothing, TyId, TyKind};

impl FnCx<'_, '_> {
    /// The parameter types of the rest entry of the arrow at `span` being checked, if it is one.
    pub(super) fn take_rest_entry(&mut self, span: Span) -> Option<Vec<TyId>> {
        match &self.rest_entry {
            Some((s, _)) if *s == span => self.rest_entry.take().map(|(_, t)| t),
            _ => None,
        }
    }

    /// The rest parameter `#args: unknown[]` of a rest entry, appended to `declared`.
    pub(super) fn entry_args(
        &mut self,
        span: Span,
        declared: &mut Vec<hir::LocalId>,
    ) -> hir::LocalId {
        let Some(defs) = self.cx.any else {
            unreachable!("ICE: a rest entry without the prelude");
        };
        let unknown = self.cx.ty.intern(TyKind::Dyn(defs.unknown, vec![]));
        let ty = self.cx.ty.array(unknown);
        let name = ast::Ident {
            name: "#args".into(),
            span: Span::new(span.file, span.lo, span.lo),
        };
        let l = self.declare_local_mut(&name, ty, LocalKind::Param, false);
        declared.push(l);
        l
    }

    /// `let p = #args.at(k) as ty;`: parameter `p` (the `k`th) of a rest entry.
    pub(super) fn entry_local(&mut self, p: &ast::ArrowParam, k: usize, ty: TyId) -> hir::Stmt {
        let read = rest_call("at", k, p.name.span);
        let h = self.expr(&read, None, Want::Move);
        let init = self.cast_dynamic(h, ty);
        let local = self.declare_local_mut(&p.name, ty, LocalKind::Let, true);
        hir::Stmt {
            kind: hir::StmtKind::Let {
                local,
                init: Some(init),
            },
            span: p.name.span,
        }
    }

    /// Make the rest entry of arrow `e`, checked as closure `short` of type `fn_ty` with
    /// parameter types `full` (module docs), and record it; false when it has none (the hide
    /// stays a plain one).
    pub(super) fn hidden_entry(
        &mut self,
        e: &ast::Expr,
        (short, fn_ty): (DefId, TyId),
        full: &[TyId],
        escaping: bool,
    ) -> bool {
        let ast::ExprKind::Arrow { params, .. } = &e.kind else {
            return false;
        };
        if self.cx.any.is_none() {
            return false;
        }
        if !self.settled(fn_ty) || full.len() < params.len() {
            return false;
        }
        let TyKind::FnPtr {
            params: listed,
            ret: _,
            throws: _,
            rest: false,
        } = self.cx.ty.kind(fn_ty).clone()
        else {
            return false;
        };
        // A missing hidden argument is `undefined`, which the entry turns into the default.
        let mut tys = vec![];
        for (k, (p, &t)) in params.iter().zip(full).enumerate() {
            let u = match (k < listed.len(), &p.default) {
                (true, _) | (false, None) => t,
                (false, Some(_)) if p.optional => t,
                (false, Some(d)) => {
                    let admits = self.cx.dynamic(t).is_some()
                        || (self.cx.ty.nothing_of(t)).is_some_and(|n| n.has_undefined());
                    let u = match admits {
                        true => t,
                        false => self.cx.ty.option_of(t, Nothing::Undefined),
                    };
                    if !crate::body::defaults::in_callee(self.cx, d, u) {
                        return false;
                    }
                    u
                }
            };
            tys.push(u);
        }
        let entry_ty = self.entry_type(fn_ty);
        let Some(entry) = self.trial_entry(e, entry_ty, short, Some(tys), escaping) else {
            return false;
        };
        self.cx
            .generic_fns
            .wrappers
            .insert(short, hir::FnWrapped::Hidden(entry));
        self.cx.note_hidden_entry(fn_ty, e.span, Some(short));
        true
    }

    /// The rest entry of wrapper `w` (`callback.rs` `wrap`), which calls `call`, a function
    /// taking `fixed` parameters, `required` of them required, more than the wrapper's type
    /// lists: `(...#args: unknown[]) => call((#args.at(0) as any), …)`, leaving out the trailing
    /// arguments not passed (the function fills in their defaults). `None` when it has none.
    pub(super) fn wrapper_entry(
        &mut self,
        call: &ast::Expr,
        (fixed, required): (usize, usize),
        w: &hir::Expr,
        span: Span,
    ) -> Option<DefId> {
        let hir::ExprKind::Closure(wd) = w.kind else {
            return None;
        };
        if self.cx.any.is_none() || !self.settled(w.ty) {
            return None;
        }
        let want = Shape::of(1, true);
        let p = plan(want, Shape::of(fixed, false), fixed, required);
        let dyn_ = |a: Vec<Arg>| a.into_iter().map(|x| Arg::Dyn(Box::new(x))).collect();
        let p = Plan {
            arms: p.arms.into_iter().map(dyn_).collect(),
            base: p.base,
        };
        let arrow = wrapper(call.clone(), want, &p, false, span);
        let entry_ty = self.entry_type(w.ty);
        let target = self.set_target(None);
        let entry = self.trial_entry(&arrow, entry_ty, wd, None, true);
        self.set_target(target);
        entry
    }

    /// A hide of the function value `v` to `exp` (`callback.rs`), where `v` may itself be a
    /// closure with a rest entry or a rest wrapper (an earlier hide's value): `{ const h = v; if
    /// IsRestWrapper(h) { const o = RestOf(h); (p…) => o(p…) } else { wrapper of h } }`, the first
    /// wrapper with the entry `(...#args) => o(...#args)`, so a call through `any` passes every
    /// argument on to what `v` holds, as Node does; `other` makes the second (`wrap`). `None`
    /// where no frame holds the locals, or a rest array can't hold one of `exp`'s arguments.
    pub(super) fn rehide(
        &mut self,
        v: hir::Expr,
        exp: TyId,
        other: impl FnOnce(&mut Self, hir::Expr) -> hir::Expr,
    ) -> Result<hir::Expr, hir::Expr> {
        let (from, span) = (v.ty, v.span);
        let params = match self.cx.ty.kind(exp) {
            TyKind::FnPtr {
                params,
                rest: false,
                ..
            } => params.clone(),
            _ => return Err(v),
        };
        let fixed = params.len();
        if !params.into_iter().all(|p| self.packs(p)) {
            return Err(v);
        }
        if self.cx.any.is_none() || self.frameless() || !self.settled(from) || !self.settled(exp) {
            return Err(v);
        }
        let ident = |s: &Self, base: &str| ast::Ident {
            name: format!("#{base}{}", s.f.locals.len()),
            span,
        };
        self.push_scope();
        let hname = ident(self, "rehidden");
        let held = self.declare_local(&hname, from, LocalKind::Const);
        let borrow = |s: &Self| s.mk(hir::ExprKind::Local(held, hir::UseMode::Borrow), from, span);
        // What `v` holds has an entry: a wrapper of it, with an entry of its own.
        self.push_scope();
        let o_ty = self.entry_type(from);
        let oname = ident(self, "rest");
        let o = self.declare_local(&oname, o_ty, LocalKind::Const);
        let rest_of = self.intrinsic(hir::Intrinsic::RestOf, vec![borrow(self)], o_ty, span);
        let callee = synth(ast::ExprKind::Ident(oname), span);
        let shape = Shape::of(fixed, false);
        let all = self.wrapper_with_entry(callee, o, (from, exp), shape, span);
        self.pop_scope();
        let then = self.let_then(o, rest_of, all, span);
        // Any other function: the wrapper `other` makes of it.
        let moved = self.mk(hir::ExprKind::Local(held, hir::UseMode::Move), from, span);
        let els = other(self, moved);
        self.pop_scope();
        let cond = self.intrinsic(
            hir::Intrinsic::IsRestWrapper,
            vec![borrow(self)],
            self.cx.ty.bool_,
            span,
        );
        let ty = els.ty;
        let kind = hir::ExprKind::If {
            cond: Box::new(cond),
            then: Box::new(self.coerce(then, ty)),
            els: Box::new(els),
        };
        let pick = self.mk(kind, ty, span);
        let mut v = v;
        self.force_move(&mut v);
        Ok(self.let_then(held, v, pick, span))
    }

    /// `(p…) => o(p…)` of function type `exp` and shape `shape`, `callee` naming local `o`, the
    /// rest function or entry of a value of type `from`: a wrapper with the entry `(...#args) =>
    /// o(...#args)`, which passes on every argument of a call through `any` or a wider type.
    pub(super) fn wrapper_with_entry(
        &mut self,
        callee: ast::Expr,
        o: hir::LocalId,
        (from, exp): (TyId, TyId),
        shape: Shape,
        span: Span,
    ) -> hir::Expr {
        let arrow = wrapper(callee.clone(), shape, &shape.same(), false, span);
        let mut all = self.closure(&arrow, Some(exp), true);
        self.mark_converts(&mut all, from, exp);
        let spread = Shape::of(1, true);
        let entry_arrow = wrapper(callee, spread, &spread.same(), false, span);
        let entry = match all.kind {
            hir::ExprKind::Closure(wd) => {
                let entry_ty = self.entry_type(all.ty);
                self.trial_entry(&entry_arrow, entry_ty, wd, None, true)
            }
            _ => None,
        };
        let wrapped = match entry {
            Some(e) => hir::FnWrapped::HiddenLocal(o, e),
            None => hir::FnWrapped::Local(o),
        };
        self.mark_wraps(&mut all, wrapped);
        all
    }

    /// The rest entry of closure `w`, which calls `held`, a local holding an `any`, with the
    /// arguments its type lists: `(...#args) => held(...#args)`, so a widening passes every
    /// argument on to the function held, as Node does. A conversion that lowering makes inside
    /// another (`dynamic_fn_views`) gets it where the program widens a value of its type
    /// (`dyn_fn.widened`). One in a body has it made too, and `crate::fn_hiding::settle_entries`
    /// gives it to the closure once every body is checked, where such a value is widened
    /// (`dyn_fn.waiting`; `None` here).
    pub(super) fn dynamic_entry(&mut self, held: &ast::Ident, w: &hir::Expr) -> Option<DefId> {
        let hir::ExprKind::Closure(wd) = w.kind else {
            return None;
        };
        let widened = self.dyn_fn.widened.clone();
        if !self.settled(w.ty) {
            return None;
        }
        match &widened {
            Some(widened) if !self.cx.widens_fn(widened, w.ty) => return None,
            Some(_) => {}
            // Std's own conversions are checked without the program.
            None if self.cx.scopes[self.module].is_std => return None,
            None => {}
        }
        let callee = synth(ast::ExprKind::Ident(held.clone()), w.span);
        let spread = Shape::of(1, true);
        let arrow = wrapper(callee, spread, &spread.same(), false, w.span);
        let entry_ty = self.entry_type(w.ty);
        let outer = std::mem::replace(&mut self.dyn_fn.forwarding, true);
        let entry = self.trial_entry(&arrow, entry_ty, wd, None, true);
        self.dyn_fn.forwarding = outer;
        // It throws what the closure does.
        self.cx.dynamic_fn_closures.extend(entry);
        if widened.is_none() {
            self.dyn_fn.waiting = entry;
            return None;
        }
        self.dyn_fn.entered = entry.is_some();
        entry
    }

    /// `(...args: unknown[]) => R`, of function type `t`'s result and error set.
    fn entry_type(&mut self, t: TyId) -> TyId {
        let (TyKind::FnPtr { ret, throws, .. }, Some(defs)) =
            (self.cx.ty.kind(t).clone(), self.cx.any)
        else {
            unreachable!("ICE: a rest entry of a non-function");
        };
        let unknown = self.cx.ty.intern(TyKind::Dyn(defs.unknown, vec![]));
        let args = self.cx.ty.array(unknown);
        self.cx.ty.intern(TyKind::FnPtr {
            params: vec![args],
            ret,
            throws,
            rest: true,
        })
    }

    /// Check arrow `e` as the rest entry (of type `entry_ty`) of closure `of`, with parameter
    /// types `tys` when it is a hidden arrow's second check, as a trial: kept, and recorded as
    /// `of`'s entry, when it checks without errors and captures as `of` does.
    fn trial_entry(
        &mut self,
        e: &ast::Expr,
        entry_ty: TyId,
        of: DefId,
        tys: Option<Vec<TyId>>,
        escaping: bool,
    ) -> Option<DefId> {
        let mark = crate::body::recheck::Mark::here(self.cx);
        let frames = self.trial_frames();
        let diags = self.cx.diags.len();
        self.rest_entry = tys.map(|t| (e.span, t));
        let h = self.closure_in(e, Some(entry_ty), escaping);
        self.rest_entry = None;
        let errors = mark.own_errors(self.cx);
        let entry = match h.kind {
            hir::ExprKind::Closure(d) if !errors && h.ty == entry_ty => Some(d),
            _ => None,
        };
        let Some(entry) = entry.filter(|&d| self.same_captures(of, d)) else {
            mark.rollback(self.cx);
            self.restore_trial_frames(frames);
            return None;
        };
        // What the second check warns about, the first did.
        self.cx.diags.truncate(diags);
        (self.cx.generic_fns.wrappers).insert(entry, hir::FnWrapped::Entry(of));
        Some(entry)
    }

    /// Do closures `a` and `b` capture the same variables in the same order and modes?
    fn same_captures(&self, a: DefId, b: DefId) -> bool {
        let caps = |d: DefId| match &self.cx.defs[d.0 as usize] {
            Some(hir::Def::Fn(f)) => Some(
                (f.captures.iter())
                    .map(|c| (c.outer, c.mode))
                    .collect::<Vec<_>>(),
            ),
            _ => None,
        };
        caps(a).is_some() && caps(a) == caps(b)
    }
}
