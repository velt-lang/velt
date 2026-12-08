//! A program whose code converts no `any` to or from a type holding a tuple has no tuple view
//! (velt_vir `tuple_view.rs`): it loads none of std/lang/hooks/tuple_view.velt, and its VIR is
//! what it was before tuple views, with std read on demand and up front (`VELT_EAGER_STD=1`,
//! which reads the module anyway: its class is left out of the dispatch over the classes a
//! dynamic value may hold). A program that converts an `any` to a tuple type demands the hooks.

mod no_window;
mod test_dir;

/// `String(v)` of an `any`: `Object.prototype.toString.call(v)`'s dispatch over the classes a
/// dynamic value may hold (sema `object_own.rs`), one arm per class.
const DYNAMIC: &str = "const v: any = {};
console.log(String(v));
";

/// An `any` converted to a tuple type: a view of the array it holds.
const VIEW: &str = "const xs: any = [1, \"a\"];
const t = xs as [number, string];
t[0] = 2;
console.log(xs[0]);
";

fn vir(src: &str, eager: bool) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let mut c = no_window::command(env!("CARGO_BIN_EXE_velt"));
    c.args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .env("NO_COLOR", "1")
        .env("VELT_BUILD_CACHE", "off");
    match eager {
        true => c.env("VELT_EAGER_STD", "1"),
        false => c.env_remove("VELT_EAGER_STD"),
    };
    let out = c.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn a_program_without_tuple_conversions_has_no_tuple_view_class() {
    for eager in [false, true] {
        let v = vir(DYNAMIC, eager);
        assert!(v.contains("anyTagUnsupported"), "{v}");
        assert!(
            !v.contains("\"TupleView\""),
            "a `TupleView` arm (eager: {eager})"
        );
        assert!(
            !v.contains("tupleView"),
            "a tuple view hook (eager: {eager})"
        );
        // Nothing of the module's: its class's constructor, table or glue.
        assert!(
            !v.contains("tuple__view"),
            "tuple_view.velt's code (eager: {eager})"
        );
    }
}

#[test]
fn a_conversion_to_a_tuple_type_demands_the_tuple_view_hooks() {
    let v = vir(VIEW, false);
    assert!(v.contains("tupleViewNew"), "{v}");
}
