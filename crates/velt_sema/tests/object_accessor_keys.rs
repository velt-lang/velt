//! A getter or setter in an object literal whose key is known only at run time (#6005) where the
//! object, a `Record<string, any>`, doesn't fit: one message that says so. What works is the golden
//! lang/object_accessor_run_time_key.

mod common;

use common::programs::{err_src, ok_src};

#[test]
fn an_accessor_with_a_key_known_at_run_time_is_reported_once_where_it_does_not_fit() {
    let cases = [
        (
            "function f(k: string): Record<string, number> { return { a: 1, get [k]() { return 1; } }; }",
            "a getter or setter with a key known only at run time is not supported yet where a `Record<string, f64>` is expected",
        ),
        (
            "interface P { a: number }\nfunction f(k: string): P { return { a: 1, get [k + \"x\"]() { return 1; } }; }",
            "a getter or setter with a key known only at run time is not supported yet where a `P` is expected",
        ),
        (
            "function f(k: string): any { return { n: 1, get [k]() { return this.n; } }; }",
            "`this` in an object literal that has a getter or setter with a key known only at run time is not supported yet",
        ),
    ];
    for (form, message) in cases {
        // (The tests' loader loads `Proxy` for a mention of it alone.)
        let e = err_src(&format!(
            "{form}\nconsole.log(f(\"k\"), new Proxy({{}}, {{}}));\n"
        ));
        assert_eq!(e.matches(message).count(), 1, "`{form}`:\n{e}");
        assert_eq!(e.matches("error: ").count(), 1, "`{form}`:\n{e}");
    }
}

#[test]
fn a_key_that_hides_a_constant_is_known_at_run_time() {
    // (The tests' loader serves no demand: the module is imported.)
    ok_src(
        "import \"velt/lang/hooks/proxy_literal\";\nenum E { A = \"a\" }\nfunction f(E: { A: string }): any { return { get [E.A]() { return 1; } }; }\nconsole.log(f({ A: \"b\" }), E.A, new Proxy({}, {}));\n",
    );
}
