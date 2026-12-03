//! Where each closure of the checked program is made and which locals hold it, for the
//! `perf/cycle-capable` lint (docs/internals/design/cycles.md "The lint"): a closure that captures
//! a local holding closures that capture it back (two `const` arrows that call each other) closes
//! a cycle; one that captures a parameter, or a local whose closures never reach it back, only
//! shares a type with what it captures. Read from the checked program, only when the lint asks
//! (velt_vir `CycleEdge::Capture`).

use rustc_hash::FxHashMap;

use crate::hir::{Def, DefId, Expr, ExprKind as E, LocalId, Program, Stmt, StmtKind as S};
use crate::visit_ref::{self, Visit};

/// Where a closure is made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClosureSite {
    /// The function whose body holds the closure expression.
    pub parent: DefId,
    /// The locals of `parent` the closure is put in as it is made: `const f = () => …`,
    /// `f = () => …` (the closure anywhere in the value written).
    pub held_by: Vec<LocalId>,
}

/// The closures of `p`, each with where it is made.
pub fn closure_sites(p: &Program) -> FxHashMap<DefId, ClosureSite> {
    struct Walk<'a> {
        parent: DefId,
        out: &'a mut FxHashMap<DefId, ClosureSite>,
    }
    impl Walk<'_> {
        fn held(&mut self, l: LocalId, value: &Expr) {
            let (parent, out) = (self.parent, &mut *self.out);
            visit_ref::exprs_in(value, &mut |e: &Expr| {
                if let E::Closure(c) = e.kind {
                    let site = out.entry(c).or_insert_with(|| ClosureSite {
                        parent,
                        held_by: vec![],
                    });
                    if !site.held_by.contains(&l) {
                        site.held_by.push(l);
                    }
                }
            });
        }
    }
    impl Visit for Walk<'_> {
        fn stmt(&mut self, s: &Stmt) {
            if let S::Let {
                local,
                init: Some(e),
            } = &s.kind
            {
                self.held(*local, e);
            }
        }
        fn expr(&mut self, e: &Expr) {
            match &e.kind {
                E::Closure(c) => {
                    self.out.entry(*c).or_insert_with(|| ClosureSite {
                        parent: self.parent,
                        held_by: vec![],
                    });
                }
                E::Assign { place, value } => {
                    if let E::Local(l, _) = place.kind {
                        self.held(l, value);
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = FxHashMap::default();
    for (i, d) in p.defs.iter().enumerate() {
        let Def::Fn(f) = d else { continue };
        let mut w = Walk {
            parent: DefId(i as u32),
            out: &mut out,
        };
        visit_ref::block(&f.body.block, &mut w);
    }
    out
}
