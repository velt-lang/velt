//! What a check by units reads of std's unit to find a kept type by its name.

use rustc_hash::FxHashMap;

use super::{type_named, UnitType};
use crate::defs::DefInfo;
use crate::hir::DefId;
use crate::units::codec::defs_tests::{check_by_units, inspect_once};
use crate::units::codec::hook::Hook;

/// The name a type is kept by, and whether it is an interface's.
fn name_of(i: &DefInfo) -> Option<(String, bool)> {
    let (name, iface) = match i {
        DefInfo::Adt(a) => (&a.qual_name, false),
        DefInfo::Enum(e) => (&e.qual_name, false),
        DefInfo::Iface(i) => (&i.qual_name, true),
        _ => return None,
    };
    type_named(i, name).then(|| (name.clone(), iface))
}

/// What `Ctx::kept_def` leaves out rests on this: no name of a type of the unit is told to be none
/// of its, and the definition a module's scope has of the name is the first of the unit with it.
#[test]
fn a_type_of_the_unit_is_found_by_its_module() {
    let (inspect, found) = inspect_once(|cx| {
        let mut first: FxHashMap<(String, bool), DefId> = FxHashMap::default();
        let mut wrong = vec![];
        for (i, info) in cx.info.iter().enumerate() {
            if let Some(name) = name_of(info) {
                first.entry(name).or_insert(DefId(i as u32));
            }
        }
        let mut by_module = 0;
        for ((name, iface), d) in &first {
            let of_kind = |i: &DefInfo| matches!(i, DefInfo::Iface(_)) == *iface;
            match cx.unit_type(name, cx.info.len() as u32) {
                UnitType::At(s) => {
                    let info = &cx.info[s.0 as usize];
                    if of_kind(info) && type_named(info, name) {
                        by_module += 1;
                        if s != *d {
                            wrong.push(format!("{name}: {s:?} by its module, {d:?} first"));
                        }
                    }
                }
                UnitType::None => wrong.push(format!("{name}: not of the unit")),
                UnitType::Unknown => {}
            }
        }
        wrong.sort();
        (first.len(), by_module, wrong)
    });
    let hook = Hook {
        program_facts: false,
        inspect: Some(inspect),
    };
    check_by_units("console.log(1);\n", hook);
    let found = found.lock().unwrap().take();
    let (all, by_module, wrong) = found.expect("std was checked by units");
    assert!(wrong.is_empty(), "{wrong:#?}");
    // The others are looked for among all definitions, as before.
    assert!(by_module * 100 >= all * 95, "{by_module} of {all}");
}
