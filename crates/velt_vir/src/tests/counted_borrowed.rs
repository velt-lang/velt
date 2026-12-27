//! A first build starts from what other programs count (lower/boxing/seed/starter.rs), which may fit
//! the program badly. Here it is the worst there is: all that one other program counts, with its proxies,
//! weak references, locks and names. The program is the one a build from nothing gives but for what is
//! counted, and it leaves the next build what a build from nothing leaves.

use crate::lower::PASSES;
use crate::{lower_started, CountedSeed, LowerOptions};

use super::counted_seed::{reads, writes, COLLECTED, V1, V3, WALK_V2, WEAKREF_V1, WEAK_V2};
use super::counted_start::{
    build, functions, CELLS, LINKED, LOCKED, MADE, MAPPED, PROXIED, SHAPED, UNLINKED, UNPROXIED,
};
use super::std_src::check_src;

/// `src` built from the start `start`: its text, what it leaves, and the passes.
fn build_from(src: &str, start: &str) -> (String, String, usize) {
    let hir = check_src(src);
    let seed = CountedSeed::starter_from_text(start).unwrap();
    let opts = LowerOptions {
        counted_seed: Some(&seed),
        shapes: true,
        ..Default::default()
    };
    let before = PASSES.with(|n| n.get());
    let (program, left) = lower_started(&hir, &opts).expect("lowered");
    if let Err(errs) = crate::verify(&program) {
        panic!("verify failed:\n{}", errs.join("\n"));
    }
    let passes = PASSES.with(|n| n.get()) - before;
    (program.to_string(), left.to_text(), passes)
}

#[test]
fn a_start_that_does_not_fit_changes_only_what_is_counted() {
    let programs = [
        V1, V3, CELLS, COLLECTED, LINKED, UNLINKED, LOCKED, MADE, MAPPED, PROXIED, UNPROXIED,
        SHAPED, WEAKREF_V1, WEAK_V2, WALK_V2,
    ];
    let cold: Vec<_> = programs.iter().map(|p| build(p, None)).collect();
    for (to, (right, leaves, _)) in programs.iter().zip(&cold) {
        for (from, (_, start, _)) in programs.iter().zip(&cold) {
            if CountedSeed::from_text(start).is_none_or(|s| s.is_empty()) {
                continue;
            }
            let (program, left, _) = build_from(to, start);
            let what = format!("from\n{from}\nfor\n{to}");
            // Which reads of a lock wait for each other is what the program does.
            assert_eq!(writes(&program), writes(right), "{what}");
            assert_eq!(reads(&program), reads(right), "{what}");
            let lost: Vec<_> = functions(right)
                .difference(&functions(&program))
                .cloned()
                .collect();
            assert!(lost.is_empty(), "{lost:?}, {what}");
            // The build after it is the one after a build from nothing.
            let (next, again, _) = build(to, Some(&left));
            assert!(next == build(to, Some(leaves)).0, "{what}");
            assert_eq!(again, *leaves, "{what}");
        }
    }
}
