//! A getter or setter in an object literal whose key is known only at run time (#6005): one
//! message that says what works, wherever the literal goes. (An expression as the key is the
//! parser's to report: velt_syntax's tests/ts_syntax.rs.)

mod common;

use common::programs::err_src;

#[test]
fn an_accessor_with_a_key_known_at_run_time_is_reported_once() {
    let decls = "const later: string = String(1);\nenum E { A = \"a\" }\n";
    let forms = [
        "function f(k: string): void { const o = { get [k]() { return 1; } }; console.log(o); }",
        "function f(k: string): any { return { set [k](v: any) { console.log(v); } }; }",
        "function f(k: string): Record<string, any> { return { a: 1, get [k]() { return 1; } }; }",
        "function f(E: { A: string }): any { return { get [E.A]() { return 1; } }; }",
        "function f(): any { return { get [later]() { return 1; } }; }",
    ];
    for form in forms {
        let e = err_src(&format!("{decls}{form}\n"));
        let n = e
            .matches("a getter or setter in an object literal needs a key the compiler knows")
            .count();
        assert_eq!(n, 1, "`{form}`:\n{e}");
    }
}
