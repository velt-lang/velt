//! Whether the program holds an `Error` as the `any` that was thrown ([`holds_thrown`]).

use rustc_hash::FxHashSet;

use super::{callers_of, collect, std_def};
use crate::ctx::Ctx;
use crate::hir::DefId;

/// Does the program's code take what was thrown out of an `Error` (std's `thrownInside`), itself or in a
/// generic function of std's that it instantiates (`Promise.allSettled`'s)? What is live doesn't tell: by
/// units more of std is than the program runs.
pub(crate) fn holds_thrown(cx: &mut Ctx) -> bool {
    let units = collect(cx);
    let mut todo: Vec<DefId> = units
        .iter()
        .filter(|(_, u)| u.thrown)
        .map(|(d, _)| *d)
        .collect();
    if todo.is_empty() {
        return false;
    }
    let callers = callers_of(&units);
    let mut seen: FxHashSet<DefId> = todo.iter().copied().collect();
    while let Some(d) = todo.pop() {
        if !std_def(cx, d) {
            return true;
        }
        let of = callers.get(&d).into_iter().flatten().map(|c| c.0);
        todo.extend(of.filter(|&c| seen.insert(c)));
    }
    false
}
