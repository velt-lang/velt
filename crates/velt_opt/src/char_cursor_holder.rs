//! What holds the string a pointer in a loop points to (`char_cursor`).

use velt_vir::vir::{Function, Local, Operand, Place, Rvalue};

use super::{each_def, escapes, is_deref};

/// What holds the string `p` points to.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Holder {
    /// The local `l`, `p` being `&l` (or a copy of it).
    Local(Local),
    /// A part of the local `l`, `p` being `&l.…` without a dereference (or a copy of it): the
    /// string of a `string | null` local. Kept as `l` is: a write to any part of `l` counts as
    /// one to the string, and a loop that assigns the pointer again assigns the same address.
    Field(Local),
    /// A local whose address escapes ([`escapes`]): something else may write it.
    Escaped,
    /// Memory: `p` is (a copy of) the pointer `root`, which the loop must not assign.
    Memory(Local),
}

/// What holds the string at pointer `p`: a local when `p` is assigned once, to `&l` or to a copy
/// of such a pointer (following at most `depth` copies), or `&l` each time, as in the copies an earlier
/// pass made of a loop; memory at `p` (or at the pointer it is a copy of) otherwise.
pub(super) fn holder_of(func: &Function, p: Local, depth: u32) -> Holder {
    // Assignments of the pointer itself (a write through it is a write to the string's
    // holder, which `keeps` looks for in the loop).
    let mut defs = vec![];
    each_def(func, &mut |dest, rv| {
        if dest.local == p && dest.proj.is_empty() {
            defs.push(rv.cloned());
        }
    });
    if let [Some(Rvalue::AddrOf(first)), rest @ ..] = defs.as_slice() {
        if (rest.iter()).all(|d| matches!(d, Some(Rvalue::AddrOf(q)) if q == first)) {
            defs.truncate(1);
        }
    }
    match defs.as_slice() {
        // A local whose address goes nowhere the loop's checks can't follow; one that escapes
        // (into a closure's environment, say, whose code, inlined or not, may assign it through
        // a pointer it loads back) has no cursor.
        [Some(Rvalue::AddrOf(l))] if l.proj.iter().all(|p| !is_deref(p)) => {
            match (escapes(func, l.local), l.proj.is_empty()) {
                (true, _) => Holder::Escaped,
                (false, true) => Holder::Local(l.local),
                (false, false) => Holder::Field(l.local),
            }
        }
        // A copy of another pointer (a parameter's, before copy propagation).
        [Some(Rvalue::Use(Operand::Copy(q)))] if q.proj.is_empty() && q.local != p && depth > 0 => {
            holder_of(func, q.local, depth - 1)
        }
        _ => Holder::Memory(p),
    }
}

/// The part of a local whose address the pointer `p` is, as [`holder_of`] finds it.
pub(super) fn address_of(func: &Function, p: Local, depth: u32) -> Option<Place> {
    let mut at: Option<Option<Place>> = None;
    let mut one = true;
    each_def(func, &mut |dest, rv| {
        if dest.local != p || !dest.proj.is_empty() {
            return;
        }
        let place = match rv {
            Some(Rvalue::AddrOf(l)) => Some(l.clone()),
            Some(Rvalue::Use(Operand::Copy(q)))
                if q.proj.is_empty() && q.local != p && depth > 0 =>
            {
                address_of(func, q.local, depth - 1)
            }
            _ => None,
        };
        one &= at.as_ref().is_none_or(|a| *a == place);
        at = Some(place);
    });
    at.flatten().filter(|_| one)
}
