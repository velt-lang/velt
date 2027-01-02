//! `xs.splice(i, n);` as a statement makes no array of the removed elements: the call is std's
//! `[ARRAY_CUT]` (velt_sema `body/expr/unused_splice.rs`).

mod common;

use common::hir_walk::{calls, func};
use common::programs::{err_src, ok_src};
use velt_sema::hir::{Callee, Def};

/// The std methods of arrays that `f` calls.
fn called(src: &str) -> Vec<String> {
    let p = ok_src(src);
    (calls(func(&p, "f")).iter())
        .filter_map(|(c, _)| match c {
            Callee::Def(d, _) => match p.def(*d) {
                Def::Fn(f) => f.name.rsplit_once("T[].").map(|(_, n)| n.to_string()),
                _ => None,
            },
            _ => None,
        })
        .map(|n| match n.contains("arrayCut") {
            true => "cut".to_string(),
            false => n,
        })
        .collect()
}

fn of(body: &str) -> Vec<String> {
    called(&format!(
        "function f(xs: string[]): void {{ {body} }}\nfunction main() {{ f([\"a\", \"b\"]); }}"
    ))
}

#[test]
fn a_statement_only_removes() {
    for body in [
        "xs.splice(0, 1);",
        "xs.splice(1);",
        "void xs.splice(0, 1);",
        "if (xs.length > 1) xs.splice(0, 1);",
    ] {
        assert_eq!(of(body), ["cut"], "{body}");
    }
}

#[test]
fn what_takes_the_elements_or_inserts_some_is_a_splice() {
    for body in [
        "const gone = xs.splice(0, 1); console.log(gone.length);",
        "xs.splice(0, 1, \"c\");",
        "xs.splice(0, 1, ...xs);",
        "console.log(xs.splice(0, 1).length);",
    ] {
        assert!(of(body).contains(&"splice".to_string()), "{body}");
    }
}

#[test]
fn a_method_of_that_name_of_the_programs_stays() {
    let src = "class L { splice(a: number, b: number): void { console.log(a + b); } }
function f(l: L): void { l.splice(0, 1); }
function main() { f(new L()); }";
    assert!(called(src).is_empty());
}

#[test]
fn promises_taken_out_are_still_said_to_be_lost() {
    let e = err_src(
        "async function p(): Promise<void> {}
async function main(): Promise<void> { const ps = [p(), p()]; ps.splice(0, 1); await Promise.all(ps); }",
    );
    assert!(e.contains("floating promise"), "{e}");
}
