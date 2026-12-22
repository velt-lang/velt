//! A call through `any` whose result goes straight into an `await` (`await f(x)`, `await o.m()`):
//! the promise an async function gives there is left unstarted, as an awaited typed call's is
//! (async_fn/start.rs), and the `await` runs it from its start. Any other call through `any`
//! starts it as it boxes it (any_member.rs `any_box_declared`), since nobody may await it.
//!
//! The call site knows; the callee's slot boxes the promise. So the site sets [`AWAITED`] in the
//! argument count it passes, and the slots of a program with an `await` of an `any` take it off
//! first and look at it only where they box a promise. A slot whose whole work is a call of another
//! one (of the function an `any` field holds, of a subclass) hands it on ([`awaited_count`]); any
//! other (a proxy's) passes the count without it, and that one starts the promise.

use velt_common::std_hooks::{hook_index, HOOKS};
use velt_sema::hir::{self, ExprKind as K, Intrinsic as I, StmtKind as S, TyId};

use super::glue::Glue;
use super::{cint, FnLower};
use crate::vir::{self, BinOp, Operand, Place, Rvalue, Ty};

/// The bit of an argument count that says the call's result is awaited at once.
pub(super) const AWAITED: i128 = 1 << 62;

impl FnLower<'_, '_> {
    /// Std's `awaitAny`, which an `await` of an `any` waits for, when the program has one: only
    /// then may an argument count hold [`AWAITED`]. Found by its row of the hook table, as
    /// lowering looks for its calls and makes none: it is no hook lowering demands.
    fn await_any_fn(&self) -> Option<hir::DefId> {
        let hook = &HOOKS[hook_index::await_any];
        self.cx.std_hook_live(&hook.qualified())
    }

    /// Is `b` the block velt_sema's `await_dynamic` makes of `await f(x)` with `f: any`: `{ let t
    /// = f(x); <a thenable stops>; await awaitAny(t) }`? Its call is lowered as awaited at once.
    pub(super) fn awaits_any_call(&self, b: &hir::Block) -> bool {
        let ([s, _], Some(v)) = (b.stmts.as_slice(), &b.value) else {
            return false;
        };
        let S::Let {
            local,
            init: Some(init),
        } = &s.kind
        else {
            return false;
        };
        let K::Call {
            callee: hir::Callee::Intrinsic(I::AnyCall | I::AnyApply),
            ..
        } = &converted(init).kind
        else {
            return false;
        };
        let Some(p) = awaited(v) else {
            return false;
        };
        let K::Call {
            callee: hir::Callee::Def(d, _),
            args,
        } = &p.kind
        else {
            return false;
        };
        let held =
            matches!(args.as_slice(), [a] if matches!(&a.kind, K::Local(l, _) if l == local));
        held && self.await_any_fn() == Some(*d)
    }

    /// In the slot `g` of a call through `any`, with the parameters `args`: [`AWAITED`] taken off
    /// its argument count, kept for [`Self::start_boxed_promise`]. Nothing in another slot.
    pub(super) fn take_awaited(&mut self, g: Glue, args: &[vir::Local]) {
        let argc = match (g, args) {
            (Glue::AnyCall, &[_, _, _, c, _]) | (Glue::AnyApply, &[_, _, c, _]) => c,
            _ => return,
        };
        if self.await_any_fn().is_none() {
            return;
        }
        let p = Place::local(argc);
        let bit = cint(AWAITED, Ty::U64);
        let set = Rvalue::Binary(BinOp::BitAnd, Operand::Copy(p.clone()), bit);
        self.awaited_result = Some(self.rvalue_temp(Ty::U64, set));
        let rest = cint(AWAITED - 1, Ty::U64);
        self.assign(
            p.clone(),
            Rvalue::Binary(BinOp::BitAnd, Operand::Copy(p), rest),
        );
    }

    /// The argument count for a slot this one hands its call on to: `argc` ([`take_awaited`]
    /// took the bit off it) with the bit it came with; `argc` itself unless `handed` on at all.
    ///
    /// [`take_awaited`]: Self::take_awaited
    pub(super) fn awaited_count(&mut self, argc: vir::Local, handed: bool) -> vir::Local {
        let Some(awaited) = self.awaited_result.clone().filter(|_| handed) else {
            return argc;
        };
        let n = Place::local(self.temp(Ty::U64));
        let count = Operand::Copy(Place::local(argc));
        self.assign(n.clone(), Rvalue::Binary(BinOp::BitOr, count, awaited));
        n.local
    }

    /// [`Self::awaited_count`] for the slots of `d`'s subclasses, `argc` for a class with none.
    pub(super) fn awaited_count_to_subclass(
        &mut self,
        argc: vir::Local,
        d: hir::DefId,
    ) -> vir::Local {
        let handed = self.cx.has_subclasses(d);
        self.awaited_count(argc, handed)
    }

    /// The promise `v` of type `t`, a call's result being boxed, is started unless the call is
    /// awaited at once (module docs); nothing for a `t` that is no promise.
    pub(super) fn start_boxed_promise(&mut self, v: &Operand, t: TyId) {
        let awaited = self.awaited_result.clone();
        let Some(awaited) = awaited.filter(|_| self.is_promise_ty(t)) else {
            return self.start_promise(v, t);
        };
        let free = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, awaited, cint(0, Ty::U64)),
        );
        let (start, done) = (self.new_block(), self.new_block());
        self.branch(free, start, done);
        self.switch_to(start);
        self.start_promise(v, t);
        self.goto(done);
        self.switch_to(done);
    }
}

/// What `v` awaits, when it is an `await`: also one among the program's top-level statements, a
/// block that marks where it waits (velt_sema `top_level_await.rs`: `{ topLevelAwaitAt(site);
/// await p }`, or `{ …; let v = await p; topLevelAwaitAt(outer); v }`).
fn awaited(v: &hir::Expr) -> Option<&hir::Expr> {
    match &converted(v).kind {
        K::Await(p) => Some(p),
        K::Block(b) => {
            let stmts = b.stmts.iter().filter_map(|s| match &s.kind {
                S::Let { init: Some(e), .. } | S::Expr(e) => Some(e),
                _ => None,
            });
            (stmts.chain(b.value.as_deref())).find_map(|e| match &e.kind {
                K::Await(p) => Some(&**p),
                _ => None,
            })
        }
        _ => None,
    }
}

/// `e` out of its conversions between dynamic types.
fn converted(mut e: &hir::Expr) -> &hir::Expr {
    while let K::Call {
        callee: hir::Callee::Intrinsic(I::AnyTo),
        args,
    } = &e.kind
    {
        match args.as_slice() {
            [a] => e = a,
            _ => break,
        }
    }
    e
}
