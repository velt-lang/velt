//! Which programs have the Unicode tables of regular expressions (velt_sema `regex_tables.rs`): 80 KB that
//! only a pattern which names a property, or has another case past ASCII, asks for.

mod no_window;
mod test_dir;

/// Does the program `src` have the tables?
fn has_tables(src: &str) -> bool {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--release", "--emit", "vir"])
        .current_dir(dir.path())
        .env("VELT_PREBUILT_HOOKS", "0")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{src}\n{err}");
    let vir = String::from_utf8_lossy(&out.stdout);
    assert!(
        vir.contains("parse__pattern"),
        "no regular expression: {src}"
    );
    // The names of the general categories, the first table.
    vir.contains("C|Other,Cc|Control")
}

#[test]
fn a_program_of_plain_literals_has_no_tables() {
    for src in [
        "console.log(/(\\d+)-([a-z]+)/i.test(\"12-AB\"), \"a b\".split(/\\s+/).length);",
        // The same class made of texts the compiler sees, and a copy.
        "const re = new RegExp(\"[^a-z]+\", \"gi\"); console.log(\"a1b\".replace(re, \"\"), new RegExp(\"x\").source);",
    ] {
        assert!(!has_tables(src), "{src}");
    }
}

#[test]
fn a_pattern_that_may_ask_for_one_brings_them() {
    for src in [
        "console.log(/\\p{Lu}/u.test(\"É\"));",
        "console.log(/é/i.test(\"É\"));",
        // A pattern the compiler doesn't know, by each way to the constructor.
        "const text = [\"a\"].join(\"\"); console.log(new RegExp(text).test(\"a\"));",
        "const text = [\"i\"].join(\"\"); console.log(new RegExp(\"a\", text).test(\"a\"));",
        "console.log(new RegExp(/a/, \"i\").test(\"A\"));",
        "function mk(C: new (p: string) => RegExp): RegExp { return new C(\"a\"); } console.log(mk(RegExp).test(\"a\"));",
        "const held: new (p: string) => RegExp = RegExp; console.log(new held(\"a\").test(\"a\"));",
        "class Named extends RegExp { constructor(p: string) { super(p); } } console.log(new Named(\"a\").test(\"a\"));",
        "class Plain extends RegExp {} const text = [\"a\"].join(\"\"); console.log(new Plain(text).test(\"a\"));",
    ] {
        assert!(has_tables(src), "{src}");
    }
}
