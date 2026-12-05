//! A `for...of` over a chain of `map` and `filter` helpers on a `Map`'s iterator is fused into a
//! loop over the iterator (velt_sema `body/for_helpers.rs`): no helper function is in its VIR. A
//! helper kept as a value is made by its function (`iterMap`, std/lang/map/iterator_helpers.velt).
//! The output is the same either way (golden `std/map_set_iterator_fused`), so only the program
//! tells whether the loop was fused.

mod no_window;
mod test_dir;

/// The VIR of `src` as `velt build --emit vir` prints it.
fn vir(src: &str) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn a_for_of_over_map_and_filter_helpers_makes_no_helper() {
    let v = vir(
        "const m = new Map<string, number>([[\"a\", 1], [\"b\", 2]]);
for (const v of m.values().map((x) => x * 2).filter((y, i) => i / 2 != 0.5)) {
  console.log(v);
}
",
    );
    assert!(!v.contains("iterMap"), "the loop made a `map` helper");
    assert!(!v.contains("iterFilter"), "the loop made a `filter` helper");
    // A position is counted only for the callback that takes one (`filter`'s, the second link).
    assert!(!v.contains("<i0@"), "a position counted for `(x) => x * 2`");
    assert!(v.contains("<i1@"), "no position counted for `(y, i) => …`");
}

#[test]
fn a_helper_kept_as_a_value_is_made_by_its_function() {
    let v = vir(
        "const m = new Map<string, number>([[\"a\", 1], [\"b\", 2]]);
const h = m.values().map((x) => x * 2);
for (const v of h) {
  console.log(v);
}
",
    );
    assert!(v.contains("iterMap"), "no `iterMap` for a stored helper");
}

/// The fused loop's own locals (the callbacks, the position counters) are no variables of the
/// program: `velt check --perf` names none of them, with or without a position.
#[test]
fn a_fused_loop_has_no_perf_note_about_its_own_locals() {
    let dir = test_dir::TestDir::new();
    std::fs::write(
        dir.path().join("main.velt"),
        "function main() {
  const m = new Map<string, number>([[\"a\", 1], [\"b\", 2]]);
  for (const v of m.values().map((x) => x * 2)) {
    console.log(v);
  }
  for (const v of m.values().filter((x, i) => i > 0)) {
    console.log(v);
  }
}

main();
",
    )
    .unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["check", "main.velt", "--perf"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    assert!(!err.contains("`<"), "a note names a hidden local:\n{err}");
}
