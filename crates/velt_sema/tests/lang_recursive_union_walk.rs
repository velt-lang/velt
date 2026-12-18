//! A recursive union read from `unknown` (#5212): checking whether the view would read a C
//! pointer walks the union's members, and each recursive member (an array or an index signature
//! of the union) reaches the union again. Without a set of the types already walked, the walk was
//! exponential in its depth limit: with four recursive members `velt check` didn't finish, and
//! sigx's `KeyJson` (two) cost about a second per check, which its `useData` overloads repeat.

mod common;

use std::sync::mpsc;
use std::time::Duration;

use common::programs::{err_src, load_src};

/// `J` with four members that hold `J` (Node: `[1,"a",{"b":true}]`). The conversion itself is
/// refused for now (#924: no run-time test for an array of `J`); the walk that hung comes first.
const FOUR_RECURSIVE_MEMBERS: &str = r#"
type J =
    | string
    | number
    | boolean
    | null
    | readonly J[]
    | { readonly [key: string]: J }
    | readonly (readonly J[])[]
    | { readonly [key: string]: readonly J[] };

function read(v: unknown): J {
    return v as J;
}

console.log(JSON.stringify(read([1, "a", { b: true }])));
"#;

#[test]
fn a_recursive_union_from_unknown_is_walked_once_per_type() {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let loaded = load_src(FOUR_RECURSIVE_MEMBERS);
        let _ = loaded.check();
        let _ = tx.send(());
    });
    // timing: the regression is a check that never ends; a linear walk takes milliseconds.
    rx.recv_timeout(Duration::from_secs(120))
        .expect("the check of a recursive union didn't finish (an exponential walk, #5212)");
}

/// A pointer inside such a union is still found: the walk stops early at a type seen before,
/// never at one it hasn't looked into.
#[test]
fn a_pointer_behind_a_recursive_union_is_still_refused() {
    let err = err_src(
        r#"
import { Ptr } from "velt/ffi";
type J = string | readonly J[] | { readonly [key: string]: J } | Ptr<u8>[];

function read(v: unknown): J {
    return v as J;
}
console.log(read(["a"]));
"#,
    );
    assert!(err.contains("C pointer"), "{err}");
}

/// A type the walk first meets past its depth limit and then again near the top (`T`, inside
/// `Deep` 62 arrays down, then as the tuple's second element) is walked again from there: its
/// pointer is still found.
#[test]
fn a_type_met_deep_first_is_walked_again_when_met_shallower() {
    let deep = format!("T{}", "[]".repeat(62));
    let err = err_src(&format!(
        r#"
import {{ Ptr }} from "velt/ffi";
type T = Ptr<u8>[][][];
type Deep = {deep};

function read(v: unknown): [Deep, T] {{
    return v as [Deep, T];
}}
console.log(read([]));
"#
    ));
    assert!(err.contains("C pointer"), "{err}");
}
