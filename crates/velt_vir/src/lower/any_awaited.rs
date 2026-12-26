//! A call through `any` whose result goes straight into an `await` (`await f(x)`, `await o.m()`):
//! the promise an async function gives there is left unstarted, as an awaited typed call's is
//! (async_fn/start.rs), and the `await` runs it from its start. Any other call through `any`
//! starts it as it boxes it (any_member.rs `any_box_declared`), since nobody may await it.
//!
//! The call site knows; the callee's slot boxes the promise. The site tells it with [`AWAITED`] in
//! the argument count, which must never be read as a count. So the bit is put in at the slot call
//! itself and nowhere before ([`FnLower::any_call_slot`], the one place that makes it: the steps a
//! call site runs instead of or after the slot, a proxy's traps among them, have the plain count),
//! and the slots of a program with an `await` of an `any` take it off before anything else
//! ([`FnLower::take_awaited`]). A slot whose whole work is a call of another one (of the function
//! an `any` field holds, of a subclass) tells that one the same; any other (a proxy's) doesn't, and
//! the one it calls starts the promise.

use velt_common::std_hooks::{hook_index, HOOKS};
use velt_sema::hir::{self, ExprKind as K, Intrinsic as I, StmtKind as S, TyId};

use super::any_member::{SLOT_APPLY, SLOT_CALL};
use super::glue::Glue;
use super::{cint, FnLower};
use crate::vir::{self, BinOp, Const, Operand, Place, Rvalue, Ty};

/// The bit of a slot's argument count that says the call's result is awaited at once.
const AWAITED: i128 = 1 << 62;

/// Is the result of a call of a slot awaited at once (module docs)?
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Awaits {
    No,
    Yes,
    /// In a slot that hands its call on: as this slot's own call is.
    AsCalled,
}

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
            (Glue::AnyCallHeld, &[_, _, _, c, _]) => c,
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

    /// The call of slot `slot` (`AnyCall`, or `AnyApply` with no `key`) of the `any` `data`,
    /// `desc`, with the owned arguments at `argv`, `argc` of them, its result for the address
    /// `out`: its status. The callee is told whether the result is `awaits` (module docs).
    pub(super) fn any_call_slot(
        &mut self,
        (data, desc, key): (Operand, Operand, Option<Operand>),
        (argv, argc, out): (Operand, Operand, Operand),
        awaits: Awaits,
    ) -> Operand {
        let argc = match (awaits, self.awaited_result.clone()) {
            (Awaits::Yes, _) if self.await_any_fn().is_some() => {
                self.with_bit(argc, cint(AWAITED, Ty::U64))
            }
            (Awaits::AsCalled, Some(bit)) => self.with_bit(argc, bit),
            _ => argc,
        };
        let slot = match key {
            Some(_) => SLOT_CALL,
            None => SLOT_APPLY,
        };
        let mut args = vec![data];
        args.extend(key);
        args.extend([argv, argc, out]);
        let mut params = vec![Ty::Ptr; args.len()];
        params[args.len() - 2] = Ty::U64;
        self.any_slot(desc, slot, args, params)
    }

    /// `argc` for a function that ends the call this slot is asked for: with what it was told.
    pub(super) fn told_awaited(&mut self, argc: Operand) -> Operand {
        match self.awaited_result.clone() {
            Some(bit) => self.with_bit(argc, bit),
            None => argc,
        }
    }

    /// `argc` with `bit` in it.
    fn with_bit(&mut self, argc: Operand, bit: Operand) -> Operand {
        match (&argc, &bit) {
            (Operand::Const(Const::Int(n), _), Operand::Const(Const::Int(b), _)) => {
                cint(n.get() | b.get(), Ty::U64)
            }
            _ => self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitOr, argc, bit)),
        }
    }

    /// In the `AnyCall` slot of class `d`: the argument count for the slots of its subclasses, which
    /// it hands the call on to; `argc` itself for a class with none.
    pub(super) fn subclass_count(&mut self, argc: vir::Local, d: hir::DefId) -> vir::Local {
        let Some(bit) = self.awaited_result.clone() else {
            return argc;
        };
        if !self.cx.has_subclasses(d) {
            return argc;
        }
        let n = self.with_bit(Operand::Copy(Place::local(argc)), bit);
        self.copy_to_temp(n, Ty::U64)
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
