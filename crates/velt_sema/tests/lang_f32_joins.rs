//! `f32`s joined with numbers (velt_sema body/number_reads.rs): what a check notes of them stays
//! small in a large program. The values are in the golden `lang/number_f32_joined`.

mod common;

use common::programs::ok_src;

/// Each list holds the one before twice: what gives them their `f32`s is noted once for each, not
/// twice as often at each level (28 levels took all memory).
#[test]
fn lists_of_an_f32_nested_twice_at_each_level_are_checked_at_once() {
    let mut src = String::from("function main() {\n  const x: f32 = 1.5;\n  const a0 = [x];\n");
    for i in 1..=40 {
        let of = i - 1;
        src.push_str(&format!("  const a{i} = [a{of}, a{of}];\n"));
    }
    src.push_str("  console.log(a40.length);\n}\n");
    ok_src(&src);
}
