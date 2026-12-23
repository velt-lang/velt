//! Members of an intersection with a type parameter (`P & { extra: string }`, `part_access`):
//! each function that reads one makes an interface, and each type argument an implementation of
//! it. Every type looked at every interface once, so the work grew with their product.

use super::common::programs::load_src;
use super::{assert_linear_counted, check_work};

/// `n` types and `n` generic functions reading two members of their parameter, each called with
/// four of the types.
fn readers(n: usize) -> String {
    let mut out = String::new();
    for i in 0..n {
        out += &format!(
            "type T{i} = {{ a{i}: number }};\n\
             function r{i}<P>(p: P & {{ extra?: string; q{i}: number }}): string {{\n  \
             return (p.extra ?? \"\") + p.q{i};\n}}\n"
        );
    }
    out += "function main() {\n";
    for i in 0..n {
        for k in 0..4 {
            let j = (i + k) % n;
            out += &format!("  console.log(r{i}<T{j}>({{ a{j}: 1, extra: \"x\", q{i}: 2 }}));\n");
        }
    }
    out + "}\n"
}

#[test]
fn members_beside_type_parameters_grow_linearly() {
    let steps = || [check_work().part_impl_steps];
    assert_linear_counted(
        &[10, 40, 160],
        |n| load_src(&readers(n)),
        ["part_impl_steps"],
        steps,
        1.2,
    );
}
