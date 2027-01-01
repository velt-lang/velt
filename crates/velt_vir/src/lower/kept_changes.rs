//! In what a save's program differs from the last one for the functions that aren't lowered again: the types by
//! number, and the interfaces.

use std::sync::Arc;

use rustc_hash::FxHashSet;
use velt_common::FileId;
use velt_sema::hir;
use velt_sema::interface::{
    Change, Summary, DEFERRED, EXTRA_KEYS, IMPLEMENTATIONS, KEY_ORDERS, MARKS, MODULE_STATE,
    SHAPES, SHAPE_FNS, VIEWS,
};

/// The first type of `old`'s whose number stands for another type in `new`, or for none, if there is one.
pub fn other_types(old: &hir::Program, new: &hir::Program) -> Option<String> {
    let (a, b) = (&old.types, &new.types);
    let kind = |p: &hir::Program, i: usize| {
        if i >= p.types.len() {
            return "none".to_string();
        }
        let kind = p.types.kind(hir::TyId(i as u32));
        let def = match kind {
            hir::TyKind::Adt(d, _) | hir::TyKind::Dyn(d, _) => p.defs.get(d.0 as usize),
            _ => None,
        };
        let name = match def {
            Some(hir::Def::Adt(a)) => format!("`{}` ", a.name),
            Some(hir::Def::Enum(e)) => format!("`{}` ", e.name),
            Some(hir::Def::Interface(n)) => format!("`{}` ", n.name),
            _ => String::new(),
        };
        name + &format!("{kind:?}").chars().take(200).collect::<String>()
    };
    let differs = |&i: &usize| {
        i >= b.len() || {
            let i = hir::TyId(i as u32);
            a.kind(i) != b.kind(i)
        }
    };
    let i = (0..a.len()).find(differs)?;
    Some(format!(
        "type {i} of {} was {} and is {} (of {})",
        a.len(),
        kind(old, i),
        kind(new, i),
        b.len()
    ))
}

/// What lowering is asked for again, or notes that it asked (not_there.rs, kept_answers.rs, kept_views.rs), where
/// it is of new definitions.
const ASKED: [&str; 12] = [
    "declarations",
    "decorators",
    "flags",
    MARKS,
    SHAPES,
    KEY_ORDERS,
    IMPLEMENTATIONS,
    MODULE_STATE,
    DEFERRED,
    VIEWS,
    EXTRA_KEYS,
    SHAPE_FNS,
];

/// The closures whose interface changed, and the functions of `files` that only one of the versions has. Refuses
/// the splice for any other interface change.
pub(super) fn changed_closures(
    (old, was): (&hir::Program, &Arc<Summary>),
    (new, is): (&hir::Program, &Arc<Summary>),
    files: &[FileId],
) -> Result<FxHashSet<String>, String> {
    // The last version's, where the two plainly are the same (`KeptLowering::same_interfaces`).
    if Arc::ptr_eq(was, is) {
        debug_assert!(other_types(old, new).is_none() && new.defs.len() == old.defs.len());
        return Ok(FxHashSet::default());
    }
    if let Some(which) = other_types(old, new) {
        return Err(format!("the edit makes other types: {which}"));
    }
    if new.defs.len() < old.defs.len() {
        return Err("the edit has fewer definitions".into());
    }
    // A closure of a function in an edited file is lowered again with it, whatever its
    // interface. So is a function that wasn't there: only code that was edited can name it, or could name one
    // that is gone. Any other interface is everyone's.
    let own: FxHashSet<&str> = (new.defs.iter().chain(&old.defs))
        .filter_map(|d| match d {
            hir::Def::Fn(f) if files.contains(&f.span.file) => Some(f.name.as_str()),
            hir::Def::Global(g) if files.contains(&g.span.file) => Some(g.name.as_str()),
            _ => None,
        })
        .collect();
    let closure_of_own =
        |name: &str| (name.find("::{closure#")).is_some_and(|at| own.contains(&name[..at]));
    let came_or_went = |name: &str| {
        own.contains(name) && was.has(name) != is.has(name) && !name.contains(['#', '{'])
    };
    let mut closures = FxHashSet::default();
    let mut others = vec![];
    for change in was.changes(is) {
        match change {
            Change::Fn(name) if closure_of_own(&name) || came_or_went(&name) => {
                closures.insert(name);
            }
            // What of std is new to the program is told apart (not_there.rs), and lowering asks for no more of
            // these than it notes.
            Change::News(what) if ASKED.contains(&what) => {}
            Change::Made(MARKS | KEY_ORDERS) => {}
            fact @ Change::Fact(_) if fact.is_undeclared() || fact.is_of_deferred() => {}
            other => others.push(other.to_string()),
        }
    }
    if others.is_empty() {
        return Ok(closures);
    }
    const SHOWN: usize = 5;
    others.truncate(SHOWN);
    Err(format!(
        "the edit changes the interface of {}",
        others.join(", ")
    ))
}
