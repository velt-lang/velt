//! The finished set of counted types holds what the last pass needs, by a check that starts from
//! nothing (lower/boxing/needed.rs).

use crate::lower::{LEFT_OUT, PASSES};
use crate::{lower_seeded, lower_started, LowerOptions};

use super::reads_built::program;
use super::std_src::check_src;

/// A class and an object type that a closure shares with a second binding, and writes to.
const SHARED: &str = "class Node { v: number = 0; }
type Point = { x: number; tags: string[] };
function main() {
  const a = new Node();
  const b = a;
  const p: Point = { x: 1, tags: [\"a\"] };
  const q = p;
  const move = () => { b.v += 1; q.x += b.v; q.tags.push(\"b\"); };
  move();
  console.log(a.v, a === b, p.x, p === q, p.tags.length);
}
";

/// What stops the lowering of `src` when its finished set is without `out`.
fn stopped_without(src: &str, out: Option<&str>) -> Option<String> {
    let hir = check_src(src);
    LEFT_OUT.set(out.map(str::to_string));
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        lower_seeded(&hir, &LowerOptions::default()).is_ok()
    }));
    LEFT_OUT.set(None);
    match done {
        Ok(ok) => {
            assert!(ok);
            None
        }
        Err(panic) => Some(*panic.downcast::<String>().expect("a message")),
    }
}

#[test]
fn a_finished_set_without_a_type_the_program_needs_is_an_ice() {
    assert_eq!(stopped_without(SHARED, None), None);
    // Nothing of that name is counted.
    assert_eq!(stopped_without(SHARED, Some("class Other")), None);
    for (out, name) in [
        ("class Node", "Node"),
        ("{ x: f64; tags: string[] }", "{ x: f64; tags: string[] }"),
    ] {
        let said =
            stopped_without(SHARED, Some(out)).unwrap_or_else(|| panic!("without {out}: nothing"));
        assert!(
            said.contains(&format!("`{name}` is not in the counted set")),
            "{said}"
        );
    }
}

/// A read that builds a cycle around what its lock holds, by a generator that asks for the mode
/// (lower/boxing/reads_built.rs): two sets that no start carries.
#[test]
fn a_finished_set_without_what_a_read_builds_is_an_ice() {
    let src = program("let s = 0; for (const n of held(y)) s += n; return s;", "");
    assert_eq!(stopped_without(&src, None), None);
    for (out, said) in [
        (
            "lock_builds Item[]",
            "`Item[]` is not in the counted set `lock_builds`",
        ),
        (
            "gens_ask held",
            "`held` is not in the counted set `gens_ask`",
        ),
    ] {
        let stop =
            stopped_without(&src, Some(out)).unwrap_or_else(|| panic!("without {out}: nothing"));
        assert!(stop.contains(said), "{stop}");
    }
}

/// A build that starts from the last one's types goes on from nothing when it stops, but not when
/// it stops for these being too few: that would hide what the check is for.
#[test]
fn a_start_without_a_type_the_program_needs_is_an_ice_too() {
    let hir = check_src(SHARED);
    let (_, seed) = lower_started(&hir, &LowerOptions::default()).expect("lowered");
    let opts = LowerOptions {
        counted_seed: Some(&seed),
        ..Default::default()
    };
    let started = || lower_started(&hir, &opts).is_ok();
    LEFT_OUT.set(Some("class Node".into()));
    let before = PASSES.with(|n| n.get());
    let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(started));
    let passes = PASSES.with(|n| n.get()) - before;
    LEFT_OUT.set(None);
    let said = *done.unwrap_err().downcast::<String>().expect("a message");
    assert!(said.contains("`Node` is not in the counted set"), "{said}");
    // From nothing it takes more.
    assert_eq!(passes, 1);
}
