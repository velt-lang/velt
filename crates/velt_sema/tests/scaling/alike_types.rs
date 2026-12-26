//! Object types with the same field names, each of which keeps the keys a spread object has beside its
//! type (#6983): a type that is one with another once lowered keeps them too, which compared each
//! type with every other.

use super::common::programs::load_src;
use super::{assert_linear_counted, check_work, counted_work, serial};

/// `n` types `{ id; value }` with another `value` each, all made by a spread of an object with more
/// keys.
fn types(n: usize) -> String {
    let one = |i: usize| {
        format!(
            "interface R{i} {{ id: string; value: {{ x{i}: number }} }}\n\
             const r{i}: R{i} = {{ ...at, value: {{ x{i}: {i} }} }};\n"
        )
    };
    let all: String = (0..n).map(one).collect();
    format!(
        "type At = {{ id: string }};\nconst raw: any = {{ id: \"a\", title: \"t\" }};\n\
         const at = raw as At;\n{all}console.log(Object.keys(r0).join());\n"
    )
}

#[test]
fn types_with_the_same_names_are_not_compared_in_pairs() {
    let looked = || [check_work().alike_types];
    let load = |n| load_src(&types(n));
    assert_linear_counted(&[100, 400], load, ["alike types"], looked, 1.5);
    // One that looks at no type would pass as well.
    let _serial = serial();
    assert!(
        counted_work(&load(100), &looked)[0] >= 100,
        "no type is looked at"
    );
}
