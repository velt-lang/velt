//! For tests: a function whose errors the scan doesn't see, as if it had missed them.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;

use velt_sema::hir::{Def, DefId, Program};

use super::solve::is_std;
use super::{CanThrow, Standing};

thread_local! {
    static IGNORED: RefCell<Option<String>> = const { RefCell::new(None) };
    static PASSES: Cell<usize> = const { Cell::new(0) };
}

/// Does the scan find nothing in the function `name`?
pub(super) fn ignored(name: &str) -> bool {
    IGNORED.with(|i| i.borrow().as_deref() == Some(name))
}

/// A pass ends that found an error to leave a function said to throw nothing.
pub(super) fn missed() {
    PASSES.with(|p| p.set(p.get() + 1));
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
        true,
        &|_| None,
    );
    let missed: BTreeSet<DefId> = (0..p.defs.len() as u32)
        .map(DefId)
        .filter(|&d| matches!(p.def(d), Def::Fn(f) if is_std(&f.name) && !f.is_async && !f.is_generator))
        .filter(|d| !none.throws(*d) && !none.plain.contains(d))
        .collect();
    let mut lost = vec![];
    // (One at a time: what one of them throws another may.)
    for &d in missed.iter().take(40) {
        if !CanThrow::of(
            p,
            types,
            &BTreeSet::from([d]),
            Standing::default(),
            true,
            &|_| None,
        )
        .throws(d)
        {
            if let Def::Fn(f) = p.def(d) {
                lost.push(f.name.clone());
            }
        }
    }
    lost
}
