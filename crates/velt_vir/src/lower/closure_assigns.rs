//! The variables of a function that a closure it makes assigns by address. A closure that lives no
//! longer than its function borrows what it captures (`PassMode::BorrowMut`), and such a variable is
//! in no cell: a call of the closure (`t.v = r()` where `r` runs `t = new C()`) puts another value
//! in it all the same, so what an assignment or an element read starts from is held against that
//! call as for a variable in a cell (assign_target.rs, index_order.rs).
//! One that stores into a field of the variable (`h.xs = […]`) replaces what `h.xs[i]` starts from.

use rustc_hash::FxHashSet;

use velt_sema::hir::{self, ExprKind as K, LocalId, PassMode};

use super::module_state::walk_block_all;
use super::{Cx, FnLower};

/// The variables of the function with body `b` that the closures it makes, and the ones those
/// make, assign as a whole through a borrow.
fn assigned_by_closures(cx: &Cx<'_>, b: &hir::Block) -> FxHashSet<LocalId> {
    let mut made = vec![];
    walk_block_all(b, &mut |e| {
        if let K::Closure(d) = e.kind {
            made.push(d);
        }
    });
    let mut out = FxHashSet::default();
    for d in made {
        let f = cx.fn_def(d);
        let mut borrowed = (f.captures.iter())
            .filter(|c| c.mode == PassMode::BorrowMut && !out.contains(&c.outer));
        if borrowed.next().is_none() {
            continue;
        }
        let mut sets = assigned_by_closures(cx, &f.body.block);
        walk_block_all(&f.body.block, &mut |e| {
            if let K::Assign { place, .. } | K::CompoundAssign { place, .. } = &e.kind {
                if let K::Local(l, _) = place.kind {
                    sets.insert(l);
                }
            }
        });
        let set = (f.captures.iter())
            .filter(|c| c.mode == PassMode::BorrowMut && sets.contains(&c.inner))
            .map(|c| c.outer);
        out.extend(set);
    }
    out
}

impl FnLower<'_, '_> {
    /// May a call of a closure this function made put another value in variable `l`, which is in no
    /// cell (module docs)?
    pub(super) fn closure_assigns(&mut self, l: LocalId) -> bool {
        if self.closure_assigned.is_none() {
            let body = match self.cx.cur_def.map(|d| self.cx.hir.def(d)) {
                Some(hir::Def::Fn(f)) => Some(&f.body.block),
                _ => None,
            };
            let set = body.map(|b| assigned_by_closures(self.cx, b));
            self.closure_assigned = Some(set.unwrap_or_default());
        }
        (self.closure_assigned.as_ref()).is_some_and(|s| s.contains(&l))
    }

    /// May a call of a closure change what variable `l` holds, a field of it say (`h.xs = […]`)?
    /// A closure this function made that borrows `l` to change it, or, where this function is a
    /// closure that does so itself, another one made beside it.
    pub(super) fn closure_changes(&mut self, l: LocalId) -> bool {
        if self.closure_changed.is_none() {
            let mut set = FxHashSet::default();
            if let Some(hir::Def::Fn(f)) = self.cx.cur_def.map(|d| self.cx.hir.def(d)) {
                let changes = |c: &&hir::Capture| c.mode == PassMode::BorrowMut;
                set.extend(f.captures.iter().filter(changes).map(|c| c.inner));
                walk_block_all(&f.body.block, &mut |e| {
                    if let K::Closure(d) = e.kind {
                        let made = self.cx.fn_def(d).captures.iter();
                        set.extend(made.filter(changes).map(|c| c.outer));
                    }
                });
            }
            self.closure_changed = Some(set);
        }
        (self.closure_changed.as_ref()).is_some_and(|s| s.contains(&l))
    }
}
