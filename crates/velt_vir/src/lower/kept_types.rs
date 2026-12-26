//! The types of a reload's program in the kept lowering (kept.rs).
//!
//! The kept check numbers the types an edit makes after its own, and starts from there at each save:
//! one number may be another type in the next version. In the context's table lowering's own types
//! follow the cold build's. So the program is given the numbers of that table before it is lowered
//! ([`hir::Program::move_types`]): a type of the same kind is the same one in each version, and what
//! lowering knows of it holds.
//!
//! The definitions an edit makes are numbered after the kept check's as well, and no table gives
//! them others: where a number stood for another definition in a version before, the program is
//! lowered whole.

use rustc_hash::FxHashMap;
use velt_sema::hir::{self, DefId};

/// The first type whose number stands for another type in `new` than in `old`, or that only one of
/// them has, if there is one.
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
        i >= a.len() || i >= b.len() || {
            let i = hir::TyId(i as u32);
            a.kind(i) != b.kind(i)
        }
    };
    let i = (0..a.len().max(b.len())).find(differs)?;
    Some(format!(
        "type {i} of {} was {} and is {} (of {})",
        a.len(),
        kind(old, i),
        kind(new, i),
        b.len()
    ))
}

/// The name of definition `d`, where it has one.
pub(super) fn name(d: &hir::Def) -> &str {
    match d {
        hir::Def::Fn(f) => &f.name,
        hir::Def::ExternFn(f) => &f.name,
        hir::Def::Adt(a) => &a.name,
        hir::Def::Enum(e) => &e.name,
        hir::Def::Global(g) => &g.name,
        hir::Def::Interface(i) => &i.name,
        hir::Def::Absent => "",
    }
}

/// Is each of the definitions `again` of `new`, whose code may be another than in `old`, the one its
/// number stood for? What lowering made goes by the number. `gone`: the names of those that a version
/// before `old` had and `old` lacks. Else which.
pub(super) fn same_names(
    old: &hir::Program,
    new: &hir::Program,
    again: &[DefId],
    gone: &FxHashMap<u32, String>,
) -> Result<(), String> {
    for d in again {
        let now = &new.defs[d.0 as usize];
        let was = match old.defs.get(d.0 as usize) {
            None => continue,
            Some(hir::Def::Absent) => gone.get(&d.0).map_or("", String::as_str),
            Some(was) => name(was),
        };
        if !was.is_empty() && !matches!(now, hir::Def::Absent) && was != name(now) {
            return Err(format!("the edit numbers `{}` as `{was}` was", name(now)));
        }
    }
    Ok(())
}

/// Gives `program` the type numbers of `table`, the kept context's. `cold`: how many types the cold
/// build's program had. `again`: the definitions whose code may be another than the last version's.
pub(super) fn numbered_as_kept(
    program: &mut hir::Program,
    table: &mut hir::TyTable,
    cold: usize,
    again: &[DefId],
) -> Result<(), String> {
    let same = program.types.same_until(table, cold);
    if program.types.len() == same {
        return Ok(());
    }
    // Where the types of the cold build are all there, those after them are of the edited code
    // alone. Else any definition's may have other numbers.
    let edited = (same == cold).then_some(again);
    program.move_types(same, table, edited)
}
