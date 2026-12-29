//! What `JSON.stringify` throws is an `any` (#4372): what the program's own code threw while a
//! value was written, or one of Node's `TypeError`s and `RangeError`s. Reported uncaught, an
//! `any` is written as `console.log` writes it, and that glue (velt/lang/hooks/inspect_layout
//! and the format slots of every type held as `any`) changed what LLVM inlines in the program's
//! hot code (+5% instructions on bench/json/replacer_any_plain). A program none of whose
//! functions throws anything but an `Error` can only keep one of those: its report is the
//! `Error` glue's (velt_vir `frozen_mark.rs` `json_fault`), and the `any` glue isn't compiled.

mod no_window;
mod test_dir;

/// The LLVM IR of `src`, compiled as `main.velt`.
fn ir_of(src: &str) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "llvm"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A function of the uncaught report of an `any` (`console.log`'s layout of a value).
const INSPECT: &str = "inspect__layout__parse";

const REPLACED: &str = "function swap(k: string, v: any): any {
  return k === \"r\" ? { p: 7 } : v;
}
console.log(JSON.stringify({ r: 1, i: 2 }, swap));
";

#[test]
fn a_program_that_throws_nothing_reports_std_errors_without_the_any_glue() {
    let ir = ir_of(REPLACED);
    assert!(
        !ir.contains(INSPECT),
        "the uncaught `any` report is compiled"
    );
}

/// [`REPLACED`], and a `toJSON` that throws `thrown`.
fn throwing(thrown: &str) -> String {
    format!(
        "class Mine extends Error {{ tag = 1; }}\nclass Bad {{ toJSON(): string {{ throw {thrown}; }} }}\n\
         {REPLACED}console.log(JSON.stringify([new Bad()], swap));\n"
    )
}

#[test]
fn a_program_that_throws_its_own_values_keeps_the_any_report() {
    let ir = ir_of(&throwing("{ tag: 1 } as any"));
    assert!(ir.contains(INSPECT), "the uncaught `any` report is missing");
}

/// An error of a class of the program's own is reported as an `Error`: its name and message, and no
/// field, whichever glue writes it.
#[test]
fn a_program_that_throws_errors_of_its_own_needs_no_any_report() {
    let ir = ir_of(&throwing("new Mine(\"own\")"));
    assert!(
        !ir.contains(INSPECT),
        "the uncaught `any` report is compiled"
    );
}

/// What an `any` cast to an interface reports of an error nobody catches: the report of any value was in
/// every program with such a cast, of five lines too, ten times its own code.
#[test]
fn a_cast_of_an_any_needs_no_any_report() {
    const CAST: &str = "class A { n: number = 1; }
interface Held { n: number }
const loose: any = new A();
const held = loose as Held;
THROWS
console.log(held.n);
";
    for (throws, any) in [
        ("", false),
        (
            "class Own extends Error { at = [1]; } if (held.n > 1) { throw new Own(\"far\"); }",
            false,
        ),
        ("if (held.n > 1) { throw loose; }", true),
    ] {
        let ir = ir_of(&CAST.replace("THROWS", throws));
        assert_eq!(ir.contains(INSPECT), any, "{throws}");
    }
}
