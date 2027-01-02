//! The captured variables whose cells the collector tracks (lower/boxing/cycles_walked.rs
//! `walked_roots`), beside weak maps and from one version to the next.

use super::{change, lower};

/// A function that names itself through a variable that gets it later, beside a weak map of `VALUE`.
fn late(value: &str) -> String {
    "class Key { n: number = 1; }
type F = () => number;
const held = new WeakMap<Key, VALUE>();
function ring(k: number): F {
  let f: F | null = null;
  f = () => (f == null ? 1 : k);
  return f;
}
function main() {
  const key = new Key();
  held.set(key, INIT);
  console.log(ring(1)(), held.has(key));
}
"
    .replace("VALUE", value)
    .replace(
        "INIT",
        match value {
            "string" => "\"s\"",
            "F[]" => "[ring(2)]",
            _ => "ring(2)",
        },
    )
}

/// Does the lowered program have the glue of a tracked cell?
fn tracks_a_cell(src: &str) -> bool {
    lower(src, None).0.contains("cyclecell")
}

/// The weak core gives what it walks a record and marks its count word, where a tracked cell has the
/// number of its slot: a cell it may come to is not tracked. Tracked all the same, each such cell left
/// a record behind when it was freed (1,079 MB against 328 MB after 300,000 rounds of the golden
/// `cycle_captured_variables_weakly_held`).
#[test]
fn a_variable_that_a_weak_map_walks_is_not_tracked() {
    assert!(tracks_a_cell(&late("string")), "a weak map of strings");
    assert!(!tracks_a_cell(&late("F")), "a weak map of such functions");
    assert!(!tracks_a_cell(&late("F | null")), "of the variable's type");
    assert!(!tracks_a_cell(&late("F[]")), "of lists of them");
}

/// The running program's cells have slots, or the weak core's marks: a version that changes which is
/// no swap.
#[test]
fn a_variable_that_a_weak_map_starts_to_walk_is_a_representation_change() {
    let now = change(&late("string"), &late("F")).unwrap_or_default();
    assert!(
        now.contains("cycle-capable as a captured variable"),
        "{now}"
    );
    let back = change(&late("F"), &late("string")).unwrap_or_default();
    assert!(
        back.contains("cycle-capable as a captured variable"),
        "{back}"
    );
    assert_eq!(change(&late("string"), &late("string")), None);
}
