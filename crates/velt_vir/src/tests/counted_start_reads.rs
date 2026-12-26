//! What a build's start doesn't carry of `RwLock` reads: whether a read builds tracked objects around
//! what the lock holds, and which generators ask for the mode (lower/boxing/reads_built.rs). Each
//! build finds both itself, whatever the last one was of.

use super::counted_start::build;
use super::reads_built::{program, HEAD};

/// Do reads of `v` stand between std's `cycleLocked` and `cycleUnlocked`?
fn guarded(v: &str) -> bool {
    v.contains("cycleLocked") || v.contains("velt_hook_cycle_locked")
}

/// Does the body of the generator `held` ask for the mode?
fn asks(v: &str) -> bool {
    let body = (v.lines())
        .skip_while(|l| !(l.starts_with("fn#") && l.contains("held$poll(")))
        .take_while(|l| *l != "}");
    (body.into_iter()).any(|l| l.contains("lkMode") || l.contains("velt_hook_lk_mode"))
}

/// The versions, and what a build from nothing gives of each: is a read guarded, does `held` ask?
fn versions() -> [(&'static str, String, bool, bool); 5] {
    let looped = "for (const n of held(it)) console.log(n);";
    let in_read = "let s = 0; for (const n of held(y)) s += n; return s;";
    let no_lock = format!(
        "{HEAD}function main() {{
  const it = new Item(1);
  const same = it;
  console.log(same.n, hold(it));
  {looped}
}}
"
    );
    [
        ("no lock", no_lock, false, false),
        (
            "a read that builds",
            program("return hold(y);", looped),
            true,
            false,
        ),
        (
            "a read that doesn't",
            program("return y.n;", looped),
            false,
            false,
        ),
        (
            "a generator in the read",
            program(in_read, looped),
            true,
            true,
        ),
        (
            "a generator kept",
            program(
                "return y.n;",
                "const g = held(it); console.log(g.next().value ?? 0);",
            ),
            false,
            true,
        ),
    ]
}

#[test]
fn a_build_finds_what_reads_build_and_which_generators_ask_whatever_came_before() {
    let versions = versions();
    let first: Vec<_> = versions.iter().map(|(_, v, ..)| build(v, None)).collect();
    for ((name, _, guard, ask), (v, ..)) in versions.iter().zip(&first) {
        assert_eq!(
            (guarded(v), asks(v)),
            (*guard, *ask),
            "from nothing: {name}"
        );
    }
    for ((from, ..), (_, left, _)) in versions.iter().zip(&first) {
        for ((to, src, guard, ask), (cold, ..)) in versions.iter().zip(&first) {
            let (warm, ..) = build(src, Some(left));
            assert_eq!(
                (guarded(&warm), asks(&warm)),
                (*guard, *ask),
                "{from}, then {to}"
            );
            assert!(from != to || warm == *cold, "the same program: {to}");
        }
    }
}
