//! A closure a `read` callback makes and stores into the caller's container
//! (`fs.push(() => take())`) is kept by a transfer bracket (caller_stores.rs `reader_keep`:
//! std's `xferKeepBegin`, the env's transfer glue, `xferEnd`). When each capture the transfer
//! would act on is the caller's and a test of its value finds it the caller's own
//! (callers_own.rs `callers_value_own`), the glue gives every env back as it is: this test,
//! made at the store from the closure's env layout (and the env of a closure it captured that
//! the callback bound by a `let`), skips the bracket then (#3126).

use velt_sema::hir::{self, DefId, PassMode, TyId};

use super::operand::proj;
use super::FnLower;
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Ty};

/// How deep a stored closure's captured closures are followed.
const DEPTH: u32 = 4;

/// What the test reads of one env.
enum Step {
    /// The caller's value at this field, tested (`callers_value_own`).
    Value(u32, TyId),
    /// A closure of the callback's at this field: its env, tested the same way.
    Closure(u32, DefId, Vec<Step>),
}

impl FnLower<'_, '_> {
    /// For the stored value `e` of type `ty`: when it is a closure whose transfer the test can
    /// decide, the value, kept by `keep` only when the test fails.
    pub(super) fn keep_unless_own(
        &mut self,
        e: &hir::Expr,
        ty: TyId,
        keep: impl FnOnce(&mut Self, Operand) -> Operand,
    ) -> Option<Operand> {
        let hir::ExprKind::Closure(def) = e.kind else {
            return None;
        };
        let steps = self.pretest_steps(def, 0)?;
        let vt = self.cx.ty(ty);
        let v = self.consume(e);
        let p = Place::local(self.copy_to_temp(v, vt));
        if self.dead() {
            return Some(Operand::Copy(p));
        }
        let (own, other, done) = (self.new_block(), self.new_block(), self.new_block());
        self.pretest_env(def, &p, &steps, other);
        self.goto(own);
        self.switch_to(own);
        self.goto(done);
        self.switch_to(other);
        let kept = keep(self, Operand::Copy(p.clone()));
        self.assign(p.clone(), Rvalue::Use(kept));
        self.goto(done);
        self.switch_to(done);
        Some(Operand::Copy(p))
    }

    /// The test of closure `def`'s env, or `None` when a capture its transfer acts on is one
    /// the test can't decide.
    fn pretest_steps(&mut self, def: DefId, depth: u32) -> Option<Vec<Step>> {
        if depth > DEPTH || self.weak_capture_name(def).is_some() {
            return None;
        }
        let callers = super::glue::callers_captures(self.cx, def);
        let header = self.cx.env_header(def);
        let mut steps = vec![];
        for (field, mode, ty) in self.value_captures(def) {
            if mode != PassMode::Owned || !self.cx.reaches_lock_set(ty) {
                continue;
            }
            if callers.contains(&field) {
                if self.callers_own_type(ty) {
                    continue;
                }
                if !self.decided_inside(ty) {
                    return None;
                }
                steps.push(Step::Value(field, ty));
                continue;
            }
            // A closure the callback bound by a `let` and never assigned.
            let outer = self.cx.fn_def(def).captures[(field - header) as usize].outer;
            let inner = self.let_closure(outer)?;
            let s = self.pretest_steps(inner, depth + 1)?;
            steps.push(Step::Closure(field, inner, s));
        }
        for (field, ty) in self.cell_captures(def) {
            if !callers.contains(&field) && self.cx.reaches_lock_set(ty) {
                return None;
            }
        }
        Some(steps)
    }

    /// The closure the current function binds `l` to by its `let`, when nothing assigns `l`.
    pub(super) fn let_closure(&mut self, l: hir::LocalId) -> Option<DefId> {
        let hir::Def::Fn(f) = self.cx.hir.def(self.cx.cur_def?) else {
            return None;
        };
        let local = &f.body.locals[l.0 as usize];
        if local.boxed || local.mutable {
            return None;
        }
        match super::callers_own::let_init(&f.body.block, l)?.kind {
            hir::ExprKind::Closure(d) => Some(d),
            _ => None,
        }
    }

    /// Branches to `other` unless every value `steps` reads of the env of the closure value at
    /// `p` (closure `def`'s) is the caller's own.
    fn pretest_env(&mut self, def: DefId, p: &Place, steps: &[Step], other: crate::vir::BlockId) {
        if steps.is_empty() {
            return;
        }
        let (env, bit) = self.closure_env(p);
        // A wrapper's env is another closure's.
        if let Some(bit) = bit {
            let none = Rvalue::Binary(BinOp::Eq, bit, super::cint(0, Ty::U64));
            let none = self.rvalue_temp(Ty::Bool, none);
            let next = self.new_block();
            self.branch(none, next, other);
            self.switch_to(next);
        }
        let nn = self.non_null(env.clone());
        let next = self.new_block();
        self.branch(nn, next, other);
        self.switch_to(next);
        let targs = self.targs.clone();
        let ea = self.cx.env_agg(def, &targs);
        let ep = self.operand_place(env, Ty::Ptr);
        let base = proj(&ep, Proj::Deref(Ty::Agg(ea)));
        for s in steps {
            match s {
                Step::Value(field, ty) => {
                    let slot = proj(&base, Proj::Field(*field));
                    let own = self.callers_value_own(&slot, *ty);
                    let next = self.new_block();
                    self.branch(own, next, other);
                    self.switch_to(next);
                }
                Step::Closure(field, inner, s) => {
                    let slot = proj(&base, Proj::Field(*field));
                    self.pretest_env(*inner, &slot, s, other);
                }
            }
        }
    }
}
