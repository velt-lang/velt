//! Whether the program could see the fields of a spread that literals lost
//! (`object_copies::left_out`) is asked once for all literals of the same types.

use super::common::programs::load_src;
use super::{check_work, nonlinear_counted};

/// `n` functions, each with a conditional whose second literal has a field from a spread that the
/// first lacks; `shown`: each result is printed as JSON too.
fn program(n: usize, shown: bool) -> String {
    let mut src = String::from("const n = { b: 3 };\nconst known = { a: 1 };\n");
    for i in 0..n {
        src += &format!(
            "function f{i}(c: boolean): number {{\n  const o = c ? known : {{ a: {i}, ...n }};\n"
        );
        if shown {
            src += "  console.log(JSON.stringify(o));\n";
        }
        src += "  return o.a;\n}\n";
    }
    src += "function main() {\n";
    for i in 0..n {
        src += &format!("  f{i}(true);\n");
    }
    src + "}\n"
}

#[test]
fn literals_that_lose_a_field_are_asked_for_once_by_type() {
    let work = || {
        let w = check_work();
        [w.left_out, w.expr_checks]
    };
    let mut bad = vec![];
    for shown in [false, true] {
        let load = |n: usize| load_src(&program(n, shown));
        bad.extend(nonlinear_counted(
            &[50, 200, 400],
            load,
            ["left_out", "expr_checks"],
            work,
            1.5,
        ));
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
