//! What printing an error costs a check (#4598): the hooks that print one are checked only in a
//! program that prints a value that may hold one, and finding that takes no round of its own.
//! The process-wide round counter (`velt_sema::check_rounds`) counts the rounds of one program:
//! this file has one test.

mod common;

use common::programs::ok_src;
use velt_sema::hir::{Def, DefId, Program};

const CODED: &str = "class Coded extends Error { code = 7; }\n";

/// Is the hook named `name` of std/lang/hooks/inspect_error.velt checked in `p`?
fn checked(p: &Program, name: &str) -> bool {
    let name = format!("std/lang/hooks/inspect_error::{name}");
    let at = (p.defs.iter()).position(|d| matches!(d, Def::Fn(f) if f.name == name));
    let at = at.unwrap_or_else(|| panic!("no {name}"));
    !p.unchecked.contains(&DefId(at as u32))
}

/// The rounds of `body` after [`CODED`], and which of the hooks it checks: the first line's, the
/// cause's and the hidden properties'.
fn print(body: &str) -> (usize, [bool; 3]) {
    let before = velt_sema::check_rounds();
    let p = ok_src(&format!("{CODED}{body}"));
    let hooks = [
        "inspectErrorHead",
        "inspectErrorCause",
        "inspectErrorHidden",
    ];
    let rounds = velt_sema::check_rounds() - before;
    (rounds as usize, hooks.map(|h| checked(&p, h)))
}

#[test]
fn an_error_is_printed_in_one_round_and_only_where_one_may_be() {
    let e = "const e = new Coded(\"boom\");\n";
    // Printed itself, in a value, and as what an `any` holds; as the reason of a rejected promise.
    for body in [
        "const p: any = Promise.reject(e);\nconsole.log(p);",
        "console.log(e);",
        "console.log({ e, n: 1 });",
        "const held: any = [e];\nconsole.log(held);",
    ] {
        let of = print(&format!("{e}{body}"));
        assert_eq!(of, (1, [true, false, false]), "{body}");
    }
    let cause = "console.log(new Error(\"out\", { cause: e }));";
    assert_eq!(print(&format!("{e}{cause}")), (1, [true, true, false]));
    let hidden = "console.log(\"%o\", e);";
    assert_eq!(print(&format!("{e}{hidden}")), (1, [true, false, true]));
    // Thrown, or written as text, with other values printed.
    for body in [
        "try { throw e; } catch (x) { console.log(\"caught\", { n: 1 }); }",
        "console.log(String(e), e.message, [1, 2]);",
    ] {
        let of = print(&format!("{e}{body}"));
        assert_eq!(of, (1, [false; 3]), "{body}");
    }
}
