//! `const` type parameters (velt_sema `body/expr/const_params.rs`): each call is typed by itself, so
//! what is wrong in one is reported alone.

mod common;

use common::programs::err_src;

/// The messages and lines of the errors of `src`.
fn errors(src: &str) -> Vec<String> {
    let all = err_src(src);
    let of = all.lines().filter_map(|l| l.split_once("error: "));
    of.map(|(_, m)| m.to_string()).collect()
}

#[test]
fn a_mistake_in_one_call_leaves_the_others_their_types() {
    let right = "function id<const K>(k: K): K { return k; }
        function f<const K extends unknown[]>(k: K): K { return k; }
        console.log(id([\"k\", { v: 1 }])[1].v);
        const r = f([\"a\", 1]);\n";
    let member = errors(&format!(
        "{right}console.log(id([\"k\", {{ v: 1 }}])[1].w);"
    ));
    assert_eq!(
        member,
        ["no field `w` on type `string | { v: f64 }`"],
        "a member no element has"
    );
    let pushed = errors(&format!("{right}r.push(true);"));
    assert_eq!(pushed, ["mismatched types"], "an element of another type");
}
