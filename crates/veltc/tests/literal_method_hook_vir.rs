//! The hook of an object literal's method using `this` read as a value through `any` (#4678,
//! velt_sema lazy_std `literal_method.rs`) is in a program only when it can read such a method as
//! a value: one that only calls it through `any` doesn't bring in `ThisFn` for it. The check: the
//! hook's function in the program's VIR.

mod no_window;
mod test_dir;

/// Does `src`'s VIR have the hook?
fn has_hook(src: &str) -> bool {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        // By std's unit on disk, where there is one, a debug build that holds an `any` has more of std.
        .env("VELT_UNITS", "off")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).contains("literal__methodN13literalMethod")
}

/// A program holding such a literal in an `any` `o`, then running `body`.
fn program(body: &str) -> String {
    format!("const o: any = {{ n: 5, twice(): number {{ return this.n * 2; }} }};\n{body}\n")
}

#[test]
fn calls_through_any_alone_leave_the_hook_out() {
    assert!(!has_hook(&program("console.log(o.twice(), o.n);")));
}

#[test]
fn a_literal_never_put_into_any_leaves_the_hook_out() {
    let src = "const o = { n: 5, twice(): number { return this.n * 2; } };\n\
               const a: any = { m: 1 };\nconsole.log(o.twice(), a.m, a[\"twice\"]);\n";
    assert!(!has_hook(src));
}

#[test]
fn a_read_of_the_method_by_its_name_has_the_hook() {
    assert!(has_hook(&program(
        "const f: any = o.twice;\nconsole.log(f.call(o));"
    )));
}

#[test]
fn a_read_by_a_computed_key_has_the_hook() {
    assert!(has_hook(&program(
        "const k = \"tw\" + \"ice\";\nconsole.log(o[k].call(o));"
    )));
}

#[test]
fn reflect_get_of_the_method_has_the_hook() {
    assert!(has_hook(&program(
        "console.log(Reflect.get(o, \"twice\", o).call(o));"
    )));
}

#[test]
fn a_proxy_has_the_hook() {
    assert!(has_hook(&program(
        "const p: any = new Proxy(o, {});\nconsole.log(p.twice());"
    )));
}

#[test]
fn a_literal_nested_in_a_value_put_into_any_counts() {
    let src = "const xs: any = [{ n: 5, twice(): number { return this.n * 2; } }];\n\
               const f: any = xs[0].twice;\nconsole.log(f.call(xs[0]));\n";
    assert!(has_hook(src));
}
