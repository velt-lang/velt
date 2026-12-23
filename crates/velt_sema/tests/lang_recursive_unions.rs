//! Union aliases that name themselves (`crate::recursive_unions`): the ones TypeScript rejects
//! too are errors at each alias, never a crash.

mod common;

use common::programs::{err_src, ok_src};

/// How many times `alias` is reported as referring to itself.
fn reported(e: &str, alias: &str) -> usize {
    e.matches(&format!("type alias `{alias}` refers to itself"))
        .count()
}

#[test]
fn aliases_holding_each_other_directly_are_errors() {
    // TS2456 on both; this overflowed the stack once.
    let e = err_src(
        "type A = number | B | A[]; type B = string | A | B[];\n\
         const a: A = 1; console.log(a);",
    );
    assert_eq!((reported(&e, "A"), reported(&e, "B")), (1, 1), "{e}");
    let e = err_src(
        "type A<T> = T | B<T> | A<T>[]; type B<T> = string | A<T> | B<T>[];\n\
         const a: A<number> = 1; console.log(a);",
    );
    assert_eq!((reported(&e, "A"), reported(&e, "B")), (1, 1), "{e}");
}

#[test]
fn an_alias_named_by_a_member_keeps_its_own_error() {
    // `B` is reported where it is declared, as on main and in tsc, not only `A`.
    let e = err_src("type B = string | B; type A = number | B | A[]; const a: A = 1;");
    assert!(e.contains("1:6"), "{e}");
    assert_eq!(reported(&e, "B"), 1, "{e}");
    let e = err_src(
        "type B<T> = T | B<T>; type A<T> = number | B<T> | A<T>[]; const a: A<string> = 1;",
    );
    assert_eq!(reported(&e, "B"), 1, "{e}");
    let e = err_src("type A = number | Nope | A[]; const a: A = 1;");
    assert!(e.contains("cannot find type `Nope`"), "{e}");
}

/// Behind no indirection, such a union would hold itself by value: an error, as without the other
/// members.
#[test]
fn an_alias_in_a_union_held_by_value_is_an_error() {
    for ty in [
        "string | (T | number)",
        "string | [T | number]",
        "string | { next: T | number }",
        "string | [T | number][] | [[T | null | number]]",
    ] {
        let e = err_src(&format!(
            "type T = {ty}; function main() {{ const t: T = \"a\"; }}"
        ));
        assert_eq!(reported(&e, "T"), 1, "{ty}: {e}");
    }
}

/// An alias inside another union in its own body (`(T | number)[]`) keeps its members there
/// (#5837).
#[test]
fn an_alias_in_a_union_of_its_own_body() {
    for (ty, value) in [
        ("string | (T | number)[]", "[\"s\", 1, [2, \"t\"]]"),
        (
            "string | { [k: string]: T | number }",
            "{ a: \"s\", b: 1, c: { d: 2 } }",
        ),
        ("string | null | (T | number)[]", "[null, 1, [\"s\"]]"),
        ("string | number | (T | string)[]", "[\"s\", 1, [\"t\"]]"),
        ("string | ((x: T | number) => T | number)", "(x) => 1"),
        ("string | Map<string, T | number>", "\"s\""),
    ] {
        ok_src(&format!(
            "type T = {ty}; function main() {{ const t: T = {value}; console.log(typeof t); }}"
        ));
    }
}
