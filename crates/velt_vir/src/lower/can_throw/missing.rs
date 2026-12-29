//! For tests: a function whose errors the scan doesn't see, as if it had missed them.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;

use velt_sema::hir::{Def, DefId, Program};

use super::solve::is_std;
use super::{CanThrow, Standing};

thread_local! {
    static IGNORED: RefCell<Option<String>> = const { RefCell::new(None) };
    static PASSES: Cell<usize> = const { Cell::new(0) };
    static SOLVED: Cell<usize> = const { Cell::new(0) };
}

/// Does the scan find nothing in the function `name`?
pub(super) fn ignored(name: &str) -> bool {
    IGNORED.with(|i| i.borrow().as_deref() == Some(name))
}

/// A pass ends that found an error to leave a function said to throw nothing.
pub(super) fn missed() {
    PASSES.with(|p| p.set(p.get() + 1));
}

/// What can throw is solved for a program's lowering.
pub(super) fn solved() {
    SOLVED.with(|n| n.set(n.get() + 1));
}

/// `f`, a lowering, and how often what can throw was solved for it.
pub(crate) fn solved_in<T>(f: impl FnOnce() -> T) -> (T, usize) {
    SOLVED.with(|n| n.set(0));
    let v = f();
    (v, SOLVED.with(Cell::get))
}

/// `f`, a lowering, where the errors of the function `name` are not seen; and how many of its
/// passes missed one.
pub(crate) fn ignoring_errors_of<T>(name: &str, f: impl FnOnce() -> T) -> (T, usize) {
    IGNORED.with(|i| i.replace(Some(name.to_string())));
    PASSES.with(|p| p.set(0));
    let v = f();
    IGNORED.with(|i| i.replace(None));
    (v, PASSES.with(Cell::get))
}

/// The functions of std that are still said to throw nothing where a pass missed that they throw.
pub(crate) fn lost_misses(p: &Program) -> Vec<String> {
    let types = &mut p.types.clone();
    let none = CanThrow::of(
        p,
        types,
        &BTreeSet::new(),
        Standing::default(),
        (true, false),
        None,
        vec![],
    );
    let missed: BTreeSet<DefId> = (0..p.defs.len() as u32)
        .map(DefId)
        .filter(|&d| matches!(p.def(d), Def::Fn(f) if is_std(&f.name) && !f.is_async && !f.is_generator))
        .filter(|d| !none.throws(*d))
        .collect();
    let mut lost = vec![];
    // (One at a time: what one of them throws another may.)
    for &d in missed.iter().take(40) {
        let found = CanThrow::of(
            p,
            types,
            &BTreeSet::from([d]),
            Standing::default(),
            (true, false),
            None,
            vec![],
        );
        if !found.throws(d) && !found.plain.contains(&d) {
            if let Def::Fn(f) = p.def(d) {
                lost.push(f.name.clone());
            }
        }
    }
    lost
}
