//! Rest wrappers (#4412): a rest function `(...args: unknown[]) => R` used as a `() => R` (a cast
//! to a callable object type whose call takes no parameters, sigx's `defineFactory`) is a wrapper
//! `{ const f = value; () => f() }`, recorded as `hir::FnWrapped::Rest`. TypeScript keeps the
//! function itself, so a later conversion to a type taking parameters passes them on in Node.
//! An arrow hidden into a type listing fewer parameters than it takes has a rest entry
//! (`hidden_entry.rs`, `hir::FnWrapped::Hidden`, #4681), which these paths call as they call a
//! rest wrapper's function.
//!
//! Such a conversion (`adapt_fn`, a `(q…) => R` widened to `(p…) => R`, taking more) tests the
//! value: a rest wrapper's function (or a hidden arrow's entry) gets every argument, packed into
//! its rest array; any other function the first ones its type lists:
//!
//! ```text
//! { const g = value;
//!   if IsRestWrapper(g) { const o = RestOf(g); (p…) => o(p…) } else { (p…) => g(q…) } }
//! ```
//!
//! `crate::fn_hiding` then reports no such widening for the rest wrappers' hides (`unwrap`), and
//! still reports it for any other hide its value may come from.

use velt_syntax::ast;

use super::callback::synth;
use super::callback_wrap::{wrapper, Arg, Plan, Shape};
use crate::any::Dynamic;
use crate::body::{FnCx, LocalKind};
use crate::hir::{self, ExprKind as H, Intrinsic, TyId, TyKind, UseMode};

impl FnCx<'_, '_> {
    /// Record the wrapper `h` made (`{ const f = value; () => f() }`) as a rest wrapper
    /// (`hir::FnWrapped::Rest`): `value` is a rest function its type passes no arguments. False
    /// when `h` is no wrapper of a local.
    pub(super) fn mark_rest_wrapper(&mut self, h: &mut hir::Expr) -> bool {
        let H::Block(b) = &mut h.kind else {
            return false;
        };
        let Some(c) = (b.value.as_deref_mut()).and_then(crate::generic_fns::closure_in) else {
            return false;
        };
        let wrappers = &mut self.cx.generic_fns.wrappers;
        match wrappers.get(&c) {
            Some(hir::FnWrapped::Local(l)) => {
                let l = *l;
                wrappers.insert(c, hir::FnWrapped::Rest(l));
                true
            }
            _ => false,
        }
    }

    /// Is a function of type `inner` called with no arguments as an `outer` a rest wrapper's:
    /// `(...args: unknown[]) => R` as `() => R`, of one result type and error set, where a frame
    /// holds the wrapper's local?
    pub(super) fn rest_wrapped(&self, inner: TyId, outer: TyId) -> bool {
        let (
            TyKind::FnPtr {
                params: ip,
                ret: ir,
                throws: it,
                rest: true,
            },
            TyKind::FnPtr {
                params: op,
                ret: or,
                throws: ot,
                rest: false,
            },
        ) = (self.cx.ty.kind(inner), self.cx.ty.kind(outer))
        else {
            return false;
        };
        op.is_empty()
            && ip.len() == 1
            && self.unknown_array(ip[0])
            && ir == or
            && it == ot
            && !self.frameless()
    }

    /// Is `t` `unknown[]`?
    pub(super) fn unknown_array(&self, t: TyId) -> bool {
        (self.cx.ty.array_elem(t)).is_some_and(|e| self.cx.dynamic(e) == Some(Dynamic::Unknown))
    }

    /// Are function type `t`'s parameter, result and error types settled: no error placeholder (a
    /// callback's result or error set while a generic call infers them)?
    pub(super) fn settled(&self, t: TyId) -> bool {
        match self.cx.ty.kind(t) {
            TyKind::FnPtr {
                params,
                ret,
                throws,
                ..
            } => {
                !self.cx.ty.has_error(*ret)
                    && !self.cx.ty.has_error(*throws)
                    && !params.iter().any(|p| self.cx.ty.has_error(*p))
            }
            _ => false,
        }
    }

    /// Does a conversion of a function of type `from` to `exp` test for a rest wrapper
    /// ([`Self::unwrapping_adapter`]): `(q…) => R` to `(p…) => R2`, taking more parameters,
    /// none of which a call may leave out (a rest array would hold an `undefined` where Node's
    /// is shorter), and each of which the rest array can hold (a `Request`, which holds a lock,
    /// converts to no `unknown`)?
    pub(super) fn unwraps_rest(&mut self, from: TyId, exp: TyId) -> bool {
        let (
            TyKind::FnPtr {
                params: own,
                rest: false,
                ..
            },
            TyKind::FnPtr {
                params,
                rest: false,
                ..
            },
        ) = (self.cx.ty.kind(from), self.cx.ty.kind(exp))
        else {
            return false;
        };
        // An interface adapter borrows a function parameter in place (`adapt_fn_as`).
        let tests = !self.adapting
            && self.settled(from)
            && self.settled(exp)
            && self.cx.any.is_some()
            && own.len() < params.len()
            && !params.iter().any(|p| self.may_be_absent(*p));
        tests && params.clone().into_iter().all(|p| self.packs(p))
    }

    /// Does an argument of type `p` convert to `unknown`, an element of a rest array?
    pub(super) fn packs(&mut self, p: TyId) -> bool {
        self.cx.dynamic(p).is_some()
            || (self.cx.rest_holds(p) && self.takes_static(Dynamic::Unknown, p))
    }

    /// Does a conversion of a function of type `from` to `exp` keep a rest wrapper one
    /// ([`Self::unwrapping_adapter`]), or test for one ([`Self::unwraps_rest`])? `() => R` to
    /// another `() => R2` keeps it: a rest wrapper of the converted rest function.
    pub(super) fn adapts_rest(&mut self, from: TyId, exp: TyId) -> bool {
        if self.unwraps_rest(from, exp) {
            return true;
        }
        let none = |t: TyId| match self.cx.ty.kind(t) {
            TyKind::FnPtr { params, rest, .. } => params.is_empty() && !rest,
            _ => false,
        };
        from != exp
            && none(from)
            && none(exp)
            && !self.adapting
            && self.settled(from)
            && self.settled(exp)
            && self.cx.any.is_some()
            && !self.frameless()
    }

    /// The function value `h`, of type `(q…) => R`, as function type `exp` (`adapts_rest`):
    /// taking more parameters, a rest wrapper's function (a hidden arrow's entry) called with
    /// every argument, any other with those its type lists (module docs); `() => R` as another
    /// `() => R2`, a rest wrapper as a rest wrapper of its function converted (`(...args) =>
    /// f(...args)`), any other as a plain wrapper.
    pub(super) fn unwrapping_adapter(&mut self, h: hir::Expr, exp: TyId) -> hir::Expr {
        let TyKind::FnPtr {
            params,
            ret,
            throws,
            ..
        } = self.cx.ty.kind(h.ty).clone()
        else {
            unreachable!("ICE: unwrapping_adapter of a non-function");
        };
        let listed = params.len();
        let shape = match self.cx.ty.kind(exp) {
            TyKind::FnPtr { params, .. } => Shape::of(params.len(), false),
            _ => unreachable!("ICE: unwrapping_adapter to a non-function"),
        };
        let span = h.span;
        let (bool_, from) = (self.cx.ty.bool_, h.ty);
        let Some(defs) = self.cx.any else {
            unreachable!("ICE: unwrapping_adapter without the prelude");
        };
        let unknown = self.cx.ty.intern(TyKind::Dyn(defs.unknown, vec![]));
        let rest_ty = self.cx.ty.array(unknown);
        let o_ty = self.cx.ty.intern(TyKind::FnPtr {
            params: vec![rest_ty],
            ret,
            throws,
            rest: true,
        });
        let ident = |s: &Self, base: &str| ast::Ident {
            name: format!("#{base}{}", s.f.locals.len()),
            span,
        };
        self.push_scope();
        let name = ident(self, "adapted");
        let local = self.declare_local(&name, from, LocalKind::Const);
        self.note_adapted(local, &h, span);
        let borrow = |s: &Self| s.mk(H::Local(local, UseMode::Borrow), from, span);
        // A rest wrapper: its rest function, shared, called with every argument.
        self.push_scope();
        let rname = ident(self, "rest");
        let rest_local = self.declare_local(&rname, o_ty, LocalKind::Const);
        let rest_of = self.intrinsic(Intrinsic::RestOf, vec![borrow(self)], o_ty, span);
        let callee = synth(ast::ExprKind::Ident(rname), span);
        let all = match shape.fixed {
            0 => self.rewrapped(callee, rest_local, (from, exp), span),
            _ => {
                // With an entry of its own: widened again, it passes every argument on too.
                let all = self.wrapper_with_entry(callee, rest_local, (from, exp), shape, span);
                let made = super::dynamic_fn_throws::closure_def(&all);
                self.cx.note_widened(exp, span, made);
                all
            }
        };
        self.pop_scope();
        let then = self.let_then(rest_local, rest_of, all, span);
        // Any other function: called with the arguments its type lists.
        let callee = synth(ast::ExprKind::Ident(name), span);
        let plan = Plan::one((0..listed).map(Arg::Param).collect());
        let arrow = wrapper(callee, shape, &plan, false, span);
        let mut none = self.adapting_closure(&arrow, (exp, from), true);
        self.mark_converts(&mut none, from, exp);
        self.mark_wraps(&mut none, hir::FnWrapped::Local(local));
        self.pop_scope();
        let cond = self.intrinsic(Intrinsic::IsRestWrapper, vec![borrow(self)], bool_, span);
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(none),
        };
        let pick = self.mk(kind, exp, span);
        let mut h = h;
        self.force_move(&mut h);
        self.let_then(local, h, pick, span)
    }

    /// The rest function `callee` (in local `rest`) of a rest wrapper of type `from`, as a rest
    /// wrapper of type `exp` (both `() => R`): `{ const g = (...args) => callee(...args); () =>
    /// g() }`, `g` of `exp`'s result and error set.
    fn rewrapped(
        &mut self,
        callee: ast::Expr,
        rest: hir::LocalId,
        (from, exp): (TyId, TyId),
        span: velt_common::Span,
    ) -> hir::Expr {
        let TyKind::FnPtr { ret, throws, .. } = self.cx.ty.kind(exp).clone() else {
            unreachable!("ICE: rewrapped to a non-function");
        };
        let rest_ty = self.local_ty(rest);
        let TyKind::FnPtr { params, .. } = self.cx.ty.kind(rest_ty).clone() else {
            unreachable!("ICE: rewrapped of a non-function");
        };
        let g_ty = self.cx.ty.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest: true,
        });
        let spread = Shape::of(1, true);
        let inner = wrapper(callee, spread, &spread.same(), false, span);
        // It takes what the function type it stands for takes (`Self::open_executor`).
        let open = self.cx.infers_any_error(exp).then_some(span);
        let outer = std::mem::replace(&mut self.open_executor, open);
        let mut g = self.closure(&inner, Some(g_ty), true);
        self.open_executor = outer;
        self.mark_wraps(&mut g, hir::FnWrapped::Local(rest));
        let name = ast::Ident {
            name: format!("#rest{}", self.f.locals.len()),
            span,
        };
        let local = self.declare_local(&name, g_ty, LocalKind::Const);
        let none = Shape::of(0, false);
        let call = synth(ast::ExprKind::Ident(name), span);
        let arrow = wrapper(call, none, &none.same(), false, span);
        let mut w = self.closure(&arrow, Some(exp), true);
        self.mark_converts(&mut w, from, exp);
        self.mark_wraps(&mut w, hir::FnWrapped::Rest(local));
        self.cx.note_rest_rewrap(exp, span);
        self.let_then(local, g, w, span)
    }

    /// `{ const local = init; value }`.
    pub(super) fn let_then(
        &mut self,
        local: hir::LocalId,
        init: hir::Expr,
        value: hir::Expr,
        span: velt_common::Span,
    ) -> hir::Expr {
        let ty = value.ty;
        let block = hir::Block {
            stmts: vec![hir::Stmt {
                kind: hir::StmtKind::Let {
                    local,
                    init: Some(init),
                },
                span,
            }],
            value: Some(Box::new(value)),
            span,
        };
        self.mk(H::Block(block), ty, span)
    }
}
