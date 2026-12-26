//! The finished set of counted types holds what the last pass needs, by a check that starts from
//! nothing (lower/boxing/needed.rs).

use crate::lower::LEFT_OUT;
use crate::{lower_seeded, LowerOptions};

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

/// What stops the lowering of [`SHARED`] when its finished set is without `out`.
fn stopped_without(out: Option<&str>) -> Option<String> {
    let hir = check_src(SHARED);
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
    assert_eq!(stopped_without(None), None);
    // Nothing of that name is counted.
    assert_eq!(stopped_without(Some("class Other")), None);
    for (out, name) in [
        ("class Node", "Node"),
        ("{ x: f64; tags: string[] }", "{ x: f64; tags: string[] }"),
    ] {
        let said = stopped_without(Some(out)).unwrap_or_else(|| panic!("without {out}: nothing"));
        assert!(
            said.contains(&format!("`{name}` is not in the counted set")),
            "{said}"
        );
    }
}
