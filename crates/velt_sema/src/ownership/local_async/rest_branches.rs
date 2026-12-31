//! The code that a conversion of a function to a type taking more parameters has for a function
//! that hides some (`body/expr/rest_wrappers.rs`): it passes every argument on as an `unknown`. In
//! a program that hides no function it never runs, and isn't lowered (velt_vir
//! `no_rest_wrappers`), so a function passed there isn't made a dynamic value (#4713).

use rustc_hash::FxHashSet;

use super::graph::Listed;
use crate::ctx::Ctx;
use crate::fn_hiding::Event;
use crate::hir::{Block, Callee, DefId, Expr, ExprKind as E, FnWrapped, Intrinsic};
use crate::ownership::local_closures::walk::{self, Visit};

/// The closures of the program that are made only in such code, if it never runs.
pub(super) fn dead_closures(cx: &Ctx, bodies: &Listed) -> FxHashSet<DefId> {
    let mut dead = FxHashSet::default();
    let within = cx.fn_hiding.iter().filter_map(|e| match e {
        Event::Widen {
            unwraps: true,
            within,
            ..
        } => *within,
        _ => None,
    });
    let mut work: Vec<DefId> = within.collect();
    if work.is_empty() {
        return dead;
    }
    // The closures in a body are bodies of their own; what a dead one makes is dead too.
    let mut seen = FxHashSet::default();
    while let Some(d) = work.pop() {
        if !seen.insert(d) {
            continue;
        }
        let Some(said) = bodies.of(d) else {
            continue;
        };
        dead.extend(bodies.dead(d).iter());
        work.extend(&said.makes);
    }
    let mut work: Vec<DefId> = dead.iter().copied().collect();
    while let Some(d) = work.pop() {
        if let Some(said) = bodies.of(d) {
            work.extend(said.makes.iter().filter(|c| dead.insert(**c)));
        }
    }
    match hides(cx, &dead) {
        true => FxHashSet::default(),
        false => dead,
    }
}

/// The closures that `body` makes only in such code.
pub(super) fn closures(body: &Block) -> Vec<DefId> {
    let mut find = Find::default();
    walk::block(body, &mut find);
    find.dead
}

/// Is a function of the program, or std, hidden into a type by code that a later conversion calls
/// with every argument? `dead`: the closures made only of such a function, which hide none in a
/// program without one. By units, std's of the code the program has (`lazy_std::walks`): the unit
/// holds the wrappers of all of std.
fn hides(cx: &Ctx, dead: &FxHashSet<DefId>) -> bool {
    cx.generic_fns.wrappers.iter().any(|(d, w)| match w {
        FnWrapped::Rest(_)
        | FnWrapped::Hidden(_)
        | FnWrapped::HiddenLocal(..)
        | FnWrapped::HiddenFn(..) => !dead.contains(d) && crate::body::lazy_std::walks(cx, *d),
        FnWrapped::Local(_) | FnWrapped::Fn(..) | FnWrapped::Entry(_) | FnWrapped::Method(_) => {
            false
        }
    })
}

/// Does `cond` test a function value for one that hides parameters?
pub(super) fn tests_rest(cond: &Expr) -> bool {
    matches!(
        cond.kind,
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::IsRestWrapper),
            ..
        }
    )
}

#[derive(Default)]
struct Find {
    /// The closures of a body.
    found: Vec<DefId>,
    dead: Vec<DefId>,
}

impl Visit for Find {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Closure(c) => self.found.push(*c),
            E::If { cond, then, .. } if tests_rest(cond) => {
                let mut inner = Find::default();
                walk::expr(then, &mut inner);
                self.dead.extend(inner.found);
            }
            _ => {}
        }
    }
}
