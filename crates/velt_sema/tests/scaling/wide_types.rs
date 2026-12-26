//! Arguments of types with many fields of one type each (#7095): there are as many types as levels,
//! but eight times more ways to a type with each level. The JSON code of such a type passes them
//! all on, which took 19 seconds with eight levels.

use super::common::programs::load_src;
use super::{assert_linear_counted, check_work};

/// `n` object types with eight fields of the next one, given to a generic function that takes the
/// type parameter of the last one.
fn wide(n: usize) -> String {
    let mut out = String::new();
    for i in 0..n {
        let next = format!("W{}<T>", i + 1);
        let fields: Vec<String> = (0..8).map(|k| format!("f{k}?: {next}")).collect();
        out += &format!("type W{i}<T> = {{ {} }};\n", fields.join("; "));
    }
    out + &format!(
        "type W{n}<T> = {{ v: T }};\n\
         function take<T>(x: W0<T>): boolean {{ return x.f0 === undefined; }}\n\
         function main() {{\n  const x: W0<number> = {{}};\n  console.log(take(x));\n}}\n"
    )
}

#[test]
fn a_type_reached_by_many_fields_is_matched_once() {
    let pairs = || [check_work().slot_pairs];
    let program = |n| load_src(&wide(n));
    assert_linear_counted(&[2, 4, 6], program, ["slot_pairs"], pairs, 1.5);
    assert!(pairs()[0] > 0, "nothing was matched");
}
