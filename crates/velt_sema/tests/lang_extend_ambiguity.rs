//! A method two equally specific `extend` blocks give a type is ambiguous at its call
//! (body/expr/method.rs `check_extension_ambiguity`); a call one block answers is not.

mod common;

use common::programs::{err_src, ok_src};

const PAIR: &str = "class Pair<A, B> { constructor(public a: A, public b: B) {} }
     extend<T> Pair<T, number> { m(): string { return \"first\"; } }
     extend<T> Pair<number, T> { m(): string { return \"second\"; } }";

#[test]
fn two_blocks_neither_more_specific_are_ambiguous() {
    let r = err_src(&format!(
        "{PAIR}
         function main() {{ const p = new Pair<number, number>(1, 2); console.log(p.m()); }}"
    ));
    assert!(
        r.contains("ambiguous extension method `m` on `Pair<f64, f64>`"),
        "{r}"
    );
}

#[test]
fn a_call_one_block_answers_is_not() {
    ok_src(&format!(
        "{PAIR}
         function main() {{
           const p = new Pair<string, number>(\"a\", 2);
           const q = new Pair<number, string>(1, \"b\");
           console.log(p.m(), q.m());
         }}"
    ));
}

#[test]
fn a_class_method_of_the_name_is_no_extension_method() {
    ok_src(
        "class Pair<A, B> { constructor(public a: A, public b: B) {} m(): string { return \"own\"; } }
         extend<T> Pair<T, number> { n(): string { return \"first\"; } }
         extend<T> Pair<number, T> { n(): string { return \"second\"; } }
         function main() { const p = new Pair<number, number>(1, 2); console.log(p.m()); }",
    );
}
