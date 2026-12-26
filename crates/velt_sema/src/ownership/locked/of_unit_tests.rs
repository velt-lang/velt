//! What std's unit keeps for the `with` checks, and when a later check leaves some of it out.

use rustc_hash::{FxHashMap, FxHashSet};

use super::{and_callers, OfUnit, Settled};
use crate::hir::{Def, DefId};
use crate::units::codec::defs_tests::{check_by_units, inspect_once};
use crate::units::codec::hook::Hook;

/// A settled summary of a function that runs `runs`.
fn running(runs: &[u32]) -> Settled {
    Settled {
        runs: runs.iter().copied().map(DefId).collect(),
        ..Settled::default()
    }
}

/// A function made again takes those that run it with it, through any number of others, and round
/// a cycle.
#[test]
fn a_function_made_again_takes_its_callers_with_it() {
    let calls: [&[u32]; 6] = [&[1], &[2, 3], &[1], &[], &[5], &[]];
    let settled: FxHashMap<DefId, Settled> = (calls.iter().enumerate())
        .map(|(i, runs)| (DefId(i as u32), running(runs)))
        .collect();
    let gone = |d: &[u32]| {
        let mut out: Vec<u32> = and_callers(&settled, d.iter().copied().map(DefId).collect())
            .into_iter()
            .map(|d| d.0)
            .collect();
        out.sort_unstable();
        out
    };
    assert_eq!(gone(&[]), [0; 0]);
    assert_eq!(gone(&[3]), [0, 1, 2, 3]);
    assert_eq!(gone(&[2]), [0, 1, 2]);
    assert_eq!(gone(&[5]), [4, 5]);
    // One that has no summary itself.
    assert_eq!(gone(&[9]), [9]);
}

/// Most of std's functions are settled, each only when all it runs is, and one that is given a
/// class a program may extend says so.
#[test]
fn std_s_unit_keeps_what_no_program_changes() {
    type Looked = (OfUnit, FxHashSet<DefId>, FxHashMap<DefId, String>);
    let (inspect, found) = inspect_once(|cx| -> Looked {
        let bodies = (0..cx.defs.len())
            .filter(|&i| matches!(&cx.defs[i], Some(Def::Fn(_))))
            .map(|i| DefId(i as u32))
            .collect();
        let names = (0..cx.info.len() as u32)
            .filter_map(|i| Some((DefId(i), cx.adt(DefId(i))?.name.clone())))
            .collect();
        (super::of(&mut cx.clone()), bodies, names)
    });
    let hook = Hook {
        inspect: Some(inspect),
        program_facts: false,
    };
    let (program, diags) = check_by_units("console.log(1);", hook);
    assert!(program.is_some(), "{diags:?}");
    let (unit, bodies, names) = found.lock().unwrap().take().unwrap();
    let settled = &unit.settled;
    assert!(
        settled.len() * 2 > bodies.len(),
        "{} of {}",
        settled.len(),
        bodies.len()
    );
    for (d, s) in settled {
        for g in &s.runs {
            assert!(
                settled.contains_key(g) || !bodies.contains(g),
                "{d:?} runs {g:?}, which isn't settled"
            );
        }
    }
    let asked: FxHashSet<&str> = (settled.values().flat_map(|s| &s.classes))
        .filter_map(|c| names.get(c).map(String::as_str))
        .collect();
    assert!(
        asked.contains("Date"),
        "a function that is given a Date depends on what extends it: {asked:?}"
    );
}
