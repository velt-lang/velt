//! What a `spawn` sends to the new task.

use crate::hir::{Callee, Def, Expr, ExprKind as E};

use super::{To, Walk, Why, CROSSES};

impl Walk<'_, '_> {
    /// The operand of `spawn`: what goes to the new task. A promise that already started
    /// stays on its task, so only a call made here, or a task body, sends anything.
    pub(super) fn spawned(&mut self, p: &Expr, why: Option<Why>) {
        let cross = To::Flag(CROSSES, why);
        match &p.kind {
            E::If { cond, then, els } => {
                self.value(cond, To::Drop);
                self.spawned(then, why);
                self.spawned(els, why);
            }
            E::Block(b) if b.stmts.is_empty() && b.value.is_some() => {
                if let Some(v) = &b.value {
                    self.spawned(v, why);
                }
            }
            E::Closure(_) => self.value(p, cross),
            E::Call {
                callee: Callee::Def(g, _),
                args,
            } => {
                for a in args {
                    self.value(a, cross);
                }
                // Its function runs on the new task.
                self.g.spawned_calls.push(*g);
                // The task's result comes back to whoever awaits its handle on another task.
                if matches!(&self.cx.defs[g.0 as usize], Some(Def::Fn(_))) {
                    let n = self.ret_node(*g);
                    self.connect(n, To::Flag(CROSSES, why.map(Why::entered)));
                }
                self.value(p, To::Drop);
            }
            E::Call {
                callee: Callee::Indirect(f),
                args,
            } => {
                self.value(f, cross);
                for a in args {
                    self.value(a, cross);
                }
            }
            E::Call {
                callee: Callee::Virtual { .. } | Callee::Dyn { .. } | Callee::ParamMethod { .. },
                args,
            } => {
                for a in args {
                    self.value(a, cross);
                }
            }
            _ => self.value(p, To::Drop),
        }
    }
}
