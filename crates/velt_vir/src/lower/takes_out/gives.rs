//! What a function gives back, where that is proved by its name or its body: an object as it is, or a
//! new container of such. Of any other nothing is known: it may be a new object.

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, Callee, DefId, Expr, ExprKind as E};

use crate::lower::caller_aliases::Bindings;
use crate::lower::whole::Whole;
use crate::lower::Cx;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::lower) enum Gives {
    /// An element of its first argument, as it is.
    Element,
    /// A new list or pair of elements of its arguments, each as it is.
    Elements,
    /// A parameter or a part of one.
    Parameter,
    Unknown,
}

const ELEMENT: [&str; 10] = [
    "std/prelude/array::T[].at",
    "std/prelude/array::T[].find",
    "std/prelude/array::T[].findLast",
    "std/prelude/array_edit::T[].shift",
    "std/prelude/map::Map.get",
    "std/prelude/map::Map.\u{ffff}Symbol(mapKeyAt)",
    "std/prelude/map::Map.\u{ffff}Symbol(mapValueAt)",
    "std/collections/set::Set.\u{ffff}Symbol(mapKeyAt)",
    "std/prelude/record::Record.\u{ffff}Symbol(recordGet)",
    "std/prelude/weak::WeakMap.get",
];

const ELEMENTS: [&str; 7] = [
    "std/prelude/map::Map.\u{ffff}Symbol(mapEntryAt)",
    "std/prelude/record::Record.\u{ffff}Symbol(recordValues)",
    "std/prelude/array::T[].filter",
    "std/prelude/array::T[].slice",
    "std/prelude/array::T[].concat",
    "std/prelude/sort::T[].toSorted",
    "std/prelude/array_edit::T[].toReversed",
];

/// Asked of `Cx::changes_arg` in place of a parameter: is what the function gives back a parameter, or
/// a part of one?
pub(super) const GIVES: u32 = u32::MAX;

impl Cx<'_> {
    pub(in crate::lower) fn gives(&mut self, def: DefId) -> Gives {
        let hir::Def::Fn(f) = self.hir.def(def) else {
            return Gives::Unknown;
        };
        let name = f.name.as_str();
        match name.starts_with("std/") {
            true if ELEMENT.contains(&name) => Gives::Element,
            true if ELEMENTS.contains(&name) => Gives::Elements,
            true => Gives::Unknown,
            false if self.changes_arg(def, GIVES) => Gives::Parameter,
            false => Gives::Unknown,
        }
    }
}

/// Is each value function `def` of the program returns a parameter or a part of one?
pub(super) fn gives_parameter(hir: Whole<'_>, def: DefId, seen: &mut FxHashSet<DefId>) -> bool {
    let hir::Def::Fn(f) = hir.def(def) else {
        return false;
    };
    // (A function that gives back what it gives itself may be proved, and is not.)
    if f.is_async || f.is_generator || !f.captures.is_empty() || !seen.insert(def) {
        return false;
    }
    let mut b = Bindings::default();
    b.body(&f.body.block);
    let params: FxHashSet<_> = f.params.iter().map(|p| p.local).collect();
    // A parameter given another value, or a variable a closure may give one.
    if params.iter().any(|l| b.assigned.contains(l)) || !b.closures.is_empty() {
        return false;
    }
    let mut asked = FxHashSet::default();
    let mut work: Vec<&Expr> = b.returns.clone();
    while let Some(e) = work.pop() {
        match &e.kind {
            E::Lit(_) | E::Throw(_) => {}
            E::Local(l, _) if params.contains(l) => {}
            E::Local(l, _) => {
                if asked.insert(*l) {
                    let given: Vec<_> = b.given.iter().filter(|(v, ..)| v == l).collect();
                    if given.is_empty() {
                        return false;
                    }
                    work.extend(given.into_iter().map(|&(_, e, _)| e));
                }
            }
            E::Field { base: x, .. }
            | E::Index { base: x, .. }
            | E::UnwrapSome(x, _)
            | E::UnwrapVariant { expr: x, .. }
            | E::WrapSome(x)
            | E::Downcast(x)
            | E::ToDyn { expr: x, .. } => work.push(x),
            E::If { then, els, .. } => work.extend([&**then, &**els]),
            E::Logical { lhs, rhs, .. } => work.extend([&**lhs, &**rhs]),
            E::Match { arms, .. } => work.extend(arms.iter().map(|a| &a.body)),
            E::Call {
                callee: Callee::Intrinsic(hir::Intrinsic::Share),
                args,
            } => work.extend(args),
            E::Call {
                callee: Callee::Def(d, _),
                args,
            } => {
                let known = match hir.def(*d) {
                    hir::Def::Fn(g) if g.name.starts_with("std/") => {
                        ELEMENT.contains(&g.name.as_str())
                    }
                    _ => false,
                };
                match known {
                    true => work.extend(args.first()),
                    false if gives_parameter(hir, *d, seen) => work.extend(args),
                    false => return false,
                }
            }
            _ => return false,
        }
    }
    true
}
