//! What the versions of a running program leave for its next start (`lower::Seeds::start`).

use crate::{CountedSeed, KeptLowering, LowerOptions};

use super::super::std_src::check_src;

/// The seed for the next version, and what the next start begins with.
fn version(src: &str, before: Option<&CountedSeed>) -> (CountedSeed, Option<CountedSeed>) {
    let nothing = CountedSeed::default();
    let opts = LowerOptions {
        counted_seed: Some(before.unwrap_or(&nothing)),
        ..Default::default()
    };
    let (_, seed, mut kept) =
        KeptLowering::lower(Box::new(check_src(src)), &opts).expect("lowered");
    (seed, kept.take_start())
}

/// A version that doesn't write through `any` any more has std's part for it, as the values made
/// before may need it. The next start is to do without, whatever number of versions came between.
#[test]
fn a_start_after_an_edit_that_drops_a_part_of_std_is_from_nothing() {
    let program = |body: &str| format!("function main() {{ {body} }}\n");
    let writes = program("const h: any = { n: 0 }; h.n = 2; console.log(h.n);");
    let plain = program("console.log(\"plain\");");
    let (first, start) = version(&writes, None);
    assert!(start.is_some(), "the first");
    let (same, start) = version(&writes, Some(&first));
    assert!(start.is_some(), "one that writes as well");
    let (dropped, start) = version(&plain, Some(&same));
    assert!(start.is_none(), "the one that dropped it");
    let (_, start) = version(&plain, Some(&dropped));
    assert!(start.is_none(), "one after it");
    assert!(version(&plain, None).1.is_some(), "a new start");
}
