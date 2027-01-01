//! A local that was the name of a part of another value (`let xs = this.xs;`) and is given a new one
//! (`xs = xs.filter(…);`): what is changed by its name after that is no part of the other value.

use crate::ctx::Ctx;
use crate::fresh_returns::fresh_value;
use crate::hir::{Expr, ExprKind as E, LocalId, StmtKind as S};

use super::{Flow, Node, Walk, Whose};

/// Is `value` a new one: also what a block fills that it declares as one (`[...xs, 9]`)?
fn made_here(cx: &Ctx, value: &Expr) -> bool {
    if fresh_value(cx, value) {
        return true;
    }
    let E::Block(b) = &value.kind else {
        return false;
    };
    let Some(E::Local(t, _)) = b.value.as_ref().map(|v| &v.kind) else {
        return false;
    };
    (b.stmts.iter()).any(|s| match &s.kind {
        S::Let { local, init } => local == t && init.as_ref().is_some_and(|i| fresh_value(cx, i)),
        _ => false,
    })
}

impl Flow {
    /// Local `l` is declared at node `at` as the part `of` a value.
    pub(super) fn names(&mut self, l: LocalId, of: (Whose, Vec<String>), at: Option<Node>) {
        self.parts.insert(l, of);
        self.named_at.extend(at.map(|n| (l, n)));
    }

    /// Local `l` was assigned `value` before node `at`.
    pub(super) fn renews(&mut self, cx: &Ctx, l: LocalId, value: &Expr, at: Option<Node>) {
        if self.parts.contains_key(&l) && made_here(cx, value) {
            self.renewed.extend(at.map(|n| (l, n)));
        }
    }

    /// May local `w` be a new value at node `at`, or may what it is a part of have been where that got
    /// its name?
    pub(super) fn may_be_new(&self, mut w: Whose, mut at: Node) -> bool {
        for _ in 0..8 {
            let Whose::Local(l) = w else { return false };
            let mut given = self.renewed.iter().filter(|r| r.0 == l);
            if given.any(|r| self.leads(r.1, at)) {
                return true;
            }
            let (Some((of, _)), Some(n)) = (self.parts.get(&l), self.named_at.get(&l)) else {
                return false;
            };
            (w, at) = (*of, *n);
        }
        false
    }

    fn leads(&self, from: Node, to: Node) -> bool {
        self.walk(Walk {
            from: &[from],
            stop: &[to],
            cut: &[],
        })[to]
    }
}
