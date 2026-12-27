//! The scopes of a function in the moves dataflow: what is known about a local is forgotten where
//! its scope ends. Nothing reads the local again (each round of a loop declares it anew), and a
//! state that kept it would carry the locals of every block of the function through each later
//! loop and branch: quadratic work in a function of many blocks.
//!
//! A scope is left at its end, by `break` or `continue`, and by a throw. (A `return` ends the
//! function; a `finally` it runs through is outside the scopes it leaves.)

use super::state::{Flow, State};
use super::Moves;
use crate::hir::{Block, Pat, StmtKind};
use crate::ownership::derived::pat_locals;

impl Moves<'_> {
    pub(super) fn block(&mut self, b: &Block, st: &mut Flow) {
        velt_common::work_counts::add(velt_common::work_counts::Work::CheckedBlocks, 1);
        let mut locals = vec![];
        for s in &b.stmts {
            match &s.kind {
                StmtKind::Let { local, .. } => locals.push(local.0 as usize),
                StmtKind::LetPat { pat, .. } => locals.extend(pat_indices(pat)),
                _ => {}
            }
        }
        self.ahead.extend(&locals);
        self.scope(locals, st, |m, st| {
            for s in &b.stmts {
                m.stmt(s, st);
                match &s.kind {
                    StmtKind::Let { local, .. } => _ = m.ahead.remove(&(local.0 as usize)),
                    StmtKind::LetPat { pat, .. } => {
                        pat_indices(pat).iter().for_each(|l| _ = m.ahead.remove(l))
                    }
                    _ => {}
                }
            }
            if let Some(v) = &b.value {
                m.expr(v, st);
            }
        });
    }

    /// Check `inside`, the scope of `locals`.
    pub(super) fn scope(
        &mut self,
        locals: Vec<usize>,
        st: &mut Flow,
        inside: impl FnOnce(&mut Self, &mut Flow),
    ) {
        self.open.push(locals);
        inside(self, st);
        let locals = self.open.pop().expect("ICE: scope stack");
        if let Some(s) = st {
            for &l in &locals {
                s.drop_holder(l);
                s.forget(l);
            }
        }
        // A throw out of the scope: the handler or `finally` around it starts from its state.
        if let Some(s) = self.tries.last_mut().and_then(|t| t.thrown.as_mut()) {
            locals.iter().for_each(|&l| s.forget(l));
        }
    }

    /// Control leaves the scopes opened since there were `depth`.
    pub(super) fn forget_scopes(&self, depth: usize, s: &mut State) {
        self.open[depth..]
            .iter()
            .flatten()
            .for_each(|&l| s.forget(l));
    }
}

/// The locals a pattern declares, as indices.
pub(super) fn pat_indices(p: &Pat) -> Vec<usize> {
    pat_locals(p).iter().map(|l| l.0 as usize).collect()
}
