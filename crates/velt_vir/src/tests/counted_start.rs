//! A debug build starts from the counted types its last one left (`lower_started`): one pass, and
//! the program a first build gives.

use crate::lower::PASSES;
use crate::{lower_started, CountedSeed, LowerOptions};

use super::counted_seed::{
    COLLECTED, TWIN, V1, V3, V3_FN_COMPARED, WALK_V1, WALK_V2, WEAKREF_V1, WEAK_V1,
};
use super::std_src::check_src;

/// The program as the build after `last`'s lowers it (`lower_started`): its text, the seed it
/// leaves, as the text the build cache holds, and the passes.
fn build(src: &str, last: Option<&str>) -> (String, String, usize) {
    let hir = check_src(src);
    let seed = last.and_then(CountedSeed::from_text);
    let opts = LowerOptions {
        counted_seed: seed.as_ref(),
        shapes: true,
        ..Default::default()
    };
    let before = PASSES.with(|n| n.get());
    let (program, seed) = lower_started(&hir, &opts).expect("lowered");
    if let Err(errs) = crate::verify(&program) {
        panic!("verify failed:\n{}", errs.join("\n"));
    }
    let passes = PASSES.with(|n| n.get()) - before;
    (program.to_string(), seed.to_text(), passes)
}

/// Views of records read through `any`: instances shared by shape, whose types have placeholders
/// (lower/shape/). They have no name another build knows.
const SHAPED: &str = "type A = { a: number; b: string };
type B = { c: string; d: number };
function main() {
  const ra: any = [{ a: 1, b: \"x\" }];
  const rb: any = [{ c: \"y\", d: 2 }];
  const va = ra as A[];
  const vb = rb as B[];
  console.log(va[0].a + vb[0].d);
}
";

/// A second debug build lowers the program once, and gives the program the first gave.
#[test]
fn a_build_starts_from_the_last_ones_counted_types() {
    for src in [V1, TWIN, SHAPED, COLLECTED, WEAK_V1, WALK_V1] {
        let (first, left, passes) = build(src, None);
        assert!(passes >= 2, "a first build finds the counted types");
        let (second, again, passes) = build(src, Some(&left));
        assert!(second == first, "the same program");
        assert_eq!(again, left);
        if [V1, TWIN].contains(&src) {
            assert_eq!(passes, 1, "the last build's types are the program's: {src}");
        }
    }
}

/// An edit gives the program a first build gives, whatever the build before it counted: more
/// (V1 counts `Node`, V3 doesn't), less, or something else.
#[test]
fn a_build_after_an_edit_gives_what_a_first_build_gives() {
    let edits = [
        (V1, V3),
        (V3, V1),
        (V1, SHAPED),
        (V3_FN_COMPARED, V3),
        (WEAKREF_V1, V1),
        (WALK_V1, WALK_V2),
    ];
    for (from, to) in edits {
        let (_, left, _) = build(from, None);
        let (cold, cold_left, _) = build(to, None);
        let (warm, warm_left, _) = build(to, Some(&left));
        assert!(
            warm == cold,
            "after\n{from}\nanother program than cold:\n{to}"
        );
        assert!(
            warm_left == cold_left,
            "after\n{from}\nanother seed than cold:\n{to}"
        );
    }
}

/// A damaged entry of the build cache is no seed.
#[test]
fn a_cut_off_seed_is_none() {
    let (_, left, _) = build(V1, None);
    assert!(CountedSeed::from_text(&left).is_some());
    assert_eq!(CountedSeed::from_text(&left[..left.len() / 2]), None);
    assert_eq!(CountedSeed::from_text("n\u{f6}t a seed"), None);
    assert_eq!(CountedSeed::from_text(""), None);
}
