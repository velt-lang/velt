//! The object literals that a function without a written result type returns, which differ (#5896).

mod common;

use common::programs::{err_src, ok_src};

const F: &str =
    "function f(x: boolean) {\n  if (x) return { a: 1 };\n  return { a: 1, b: 2 };\n}\n";

#[test]
fn a_field_one_of_them_leaves_out_is_read() {
    ok_src(&format!(
        "{F}const b: number | undefined = f(true).b;\nconsole.log(b);\n"
    ));
}

#[test]
fn a_field_none_of_them_has_is_an_error() {
    let e = err_src(&format!("{F}console.log(f(true).c);\n"));
    assert_eq!(e.matches("error:").count(), 1, "{e}");
    assert!(e.contains("no field `c`"), "{e}");
}

#[test]
fn a_field_one_of_them_leaves_out_may_be_undefined() {
    err_src(&format!(
        "{F}const b: number = f(true).b;\nconsole.log(b);\n"
    ));
}

#[test]
fn a_written_union_of_other_objects_stays_strict() {
    let e = err_src(&format!(
        "{F}type U = {{ p: number }} | {{ p: number; q: number }};\n\
         function g(u: U) {{\n  return u.q;\n}}\nconsole.log(f(true).b, g({{ p: 1 }}));\n"
    ));
    assert!(e.contains("no field `q`"), "{e}");
}

/// Whichever is checked first: a read of the same union written as a type, or the function.
#[test]
fn the_order_of_the_declarations_says_nothing() {
    let read = "type U = { a: number } | { a: number; b: number };\n\
                function early(u: U): number | undefined {\n  return u.b;\n}\n";
    let run = "console.log(early(f(true)), f(false).b);\n";
    ok_src(&format!("{read}{F}{run}"));
    ok_src(&format!("{F}{read}{run}"));
}
