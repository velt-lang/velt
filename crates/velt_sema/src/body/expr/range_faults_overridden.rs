//! `d.toISOString()` in a program with a class that extends `Date` and overrides the method (#8525):
//! a call through the class's table, which holds the std method that stops the program for an
//! invalid date. Its variant that throws (range_faults.rs) is called in place of a direct call
//! only. So an object of a class that doesn't override it gets a direct one:
//!
//! ```text
//! match (d) { InstanceOf(Stamp) => d.toISOString(), _ => Date.toISOString(d) }
//! ```

use velt_common::std_hooks::range_fault;

use crate::body::places::is_path;
use crate::body::{FnCx, LocalKind};
use crate::hir::{self, Callee, DefId, ExprKind as H, PatKind as P, TyKind, UseMode};

impl FnCx<'_, '_> {
    /// The call `h`, by the object's class where it goes through a table to a std method that stops
    /// with a `RangeError` (module docs); any other call as it is.
    pub(in crate::body::expr) fn overridden_fault(&mut self, h: hir::Expr) -> hir::Expr {
        let Some((own, overriding)) = self.overridden_faults(&h) else {
            return h;
        };
        let (span, ty) = (h.span, h.ty);
        let H::Call { callee, mut args } = h.kind else {
            return h;
        };
        let mut recv = args.remove(0);
        let mut stmts = vec![];
        if !is_path(&recv) {
            let (at, t) = (recv.span, recv.ty);
            let init = self.share_if_place(recv);
            let l = self.new_local("<receiver>", t, false, at, LocalKind::Temp);
            stmts.push(hir::Stmt {
                kind: hir::StmtKind::Let {
                    local: l,
                    init: Some(init),
                },
                span: at,
            });
            recv = self.mk(H::Local(l, UseMode::Borrow), t, at);
        }
        let call = |cx: &mut Self, callee, recv| {
            let args = vec![recv];
            cx.mk(H::Call { callee, args }, ty, span)
        };
        let mut arms = vec![];
        for class in overriding {
            arms.push(hir::Arm {
                pat: self.pat(P::InstanceOf(class), recv.ty, span),
                guard: None,
                body: call(self, callee.clone(), recv.clone()),
            });
        }
        let this = self.cx.fn_info(own).params.first().map(|p| p.ty);
        let given = self.receiver(recv.clone(), this, hir::PassMode::Borrow, false);
        let direct = call(self, Callee::Def(own, vec![]), given);
        self.note_range_fault(&direct);
        arms.push(hir::Arm {
            pat: self.pat(P::Wildcard, recv.ty, span),
            guard: None,
            body: direct,
        });
        let scrutinee = Box::new(recv);
        let value = self.mk(H::Match { scrutinee, arms }, ty, span);
        match stmts.is_empty() {
            true => value,
            false => self.with_temps_value(stmts, value),
        }
    }

    /// The std method that `h`, a call without arguments through a class's table, calls for an object
    /// of no class below that overrides it, and the topmost ones that do.
    fn overridden_faults(&mut self, h: &hir::Expr) -> Option<(DefId, Vec<DefId>)> {
        let H::Call {
            callee: Callee::Virtual { slot },
            args,
        } = &h.kind
        else {
            return None;
        };
        let ([recv], false) = (args.as_slice(), self.cx.scopes[self.module].is_std) else {
            return None;
        };
        let TyKind::Adt(d, _) = *self.cx.ty.kind(recv.ty) else {
            return None;
        };
        let held = |cx: &Self, d: DefId| cx.cx.vtable_of(d)?.get(*slot as usize).copied();
        let own = held(self, d)?;
        range_fault(&self.cx.try_fn(own)?.name)?;
        let below = crate::ownership::subclasses_now(self.cx, d);
        let overrides = |cx: &Self, s: DefId| held(cx, s).is_some_and(|m| m != own);
        let base = |cx: &Self, s: DefId| match cx.cx.ty.kind(cx.cx.adt(s)?.base?) {
            TyKind::Adt(b, _) => Some(*b),
            _ => None,
        };
        // (A class below one of them is an instance of it.)
        let topmost = |cx: &Self, s: &DefId| {
            overrides(cx, *s) && !base(cx, *s).is_some_and(|b| overrides(cx, b))
        };
        let classes = below.into_iter().filter(|s| topmost(self, s)).collect();
        Some((own, classes))
    }
}
