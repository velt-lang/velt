//! A first build starts from what other programs count (lower/boxing/seed/starter.rs), which may fit
//! the program badly. Here it is the worst there is: all that one other program counts, with its proxies,
//! weak references, locks and names. The program is the one a build from nothing gives but for what is
//! counted, and it leaves the next build what a build from nothing leaves.

use crate::{lower_started, CountedSeed, LowerOptions};

use super::counted_seed::{
    lower, reads, writes, COLLECTED, V3_PLAIN, WALK_V1, WALK_V2, WEAK_V1, WEAK_V2,
};
use super::counted_start::{
    build, functions, LOCKED, MAPPED, PROXIED, SHAPED, UNLINKED, UNPROXIED,
};
use super::std_src::check_src;
use velt_sema::hir;

/// `hir` built from `seed`: its text, and what it leaves.
fn build_from(hir: &hir::Program, seed: Option<CountedSeed>) -> (String, String) {
    let opts = LowerOptions {
        counted_seed: seed.as_ref(),
        shapes: true,
        ..Default::default()
    };
    let (program, left) = lower_started(hir, &opts).expect("lowered");
    if let Err(errs) = crate::verify(&program) {
        panic!("verify failed:\n{}", errs.join("\n"));
    }
    (program.to_string(), left.to_text())
}

/// `left`, what a build left, as a start. One never says that the `await` steps are left out, the last
/// of the flags: a program built so has other functions.
fn as_start(left: &str) -> Option<String> {
    let start = format!("{}0\n", left.trim_end().strip_suffix(['0', '1'])?);
    let counts = !CountedSeed::from_text(&start)?.is_empty();
    counts.then_some(start)
}

#[test]
fn a_start_that_does_not_fit_changes_only_what_is_counted() {
    // Those of the last two would make a read of another program's lock exclusive: as they'd leave them if
    // their own lock weren't.
    let left = [WEAK_V1, WALK_V1].map(|p| (p, lower(p, None).1.to_text()));
    let starts = [COLLECTED, LOCKED, MAPPED, PROXIED, SHAPED].map(|p| (p, build(p, None).1));
    let starts: Vec<_> = starts.into_iter().chain(left).collect();
    for to in [V3_PLAIN, UNLINKED, LOCKED, UNPROXIED, WEAK_V2, WALK_V2] {
        let hir = check_src(to);
        let (right, leaves) = build_from(&hir, None);
        let after = build_from(&hir, CountedSeed::from_text(&leaves)).0;
        for (from, start) in &starts {
            let what = format!("from\n{from}\nfor\n{to}");
            let start = as_start(start).unwrap_or_else(|| panic!("no start {what}"));
            let (program, left) = build_from(&hir, CountedSeed::starter_from_text(&start));
            // Which reads of a lock wait for each other is what the program does.
            assert_eq!(writes(&program), writes(&right), "{what}");
            assert_eq!(reads(&program), reads(&right), "{what}");
            let lost: Vec<_> = functions(&right)
                .difference(&functions(&program))
                .copied()
                .collect();
            assert!(lost.is_empty(), "{lost:?}, {what}");
            // The build after it is the one after a build from nothing.
            let (next, again) = build_from(&hir, CountedSeed::from_text(&left));
            assert!(next == after, "{what}");
            assert_eq!(again, leaves, "{what}");
        }
    }
}
