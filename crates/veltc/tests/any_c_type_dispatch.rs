//! An opaque C type (`declare c type`) has no values, only pointers to them, so no `any` holds one:
//! a dispatch over the classes a dynamic value may hold (sema `object_own.rs`, here `String(v)`'s
//! `Object.prototype.toString.call(v)` in std/lang/hooks/any_text.velt) has no arm for it. One
//! there made that dispatch depend on whether the module declaring the type was read up front or
//! on demand: std's writer declares `timespec` in a module read on demand (out_linux.velt), and
//! the VIR of 13 goldens differed between the two (`eager_std_identity`).

mod no_window;
mod test_dir;

const SRC: &str = "const v: any = {};
console.log(String(v));
";

/// Opaque C types of the modules std's prelude reads on every program (the clocks:
/// std/lang/hooks/clock_win32.velt, clock_linux.velt, clock_darwin.velt).
const PRELUDE_C_TYPES: &[&str] = &["LARGE_INTEGER", "_FILETIME", "timespec"];

#[test]
fn an_opaque_c_type_has_no_arm_in_a_dispatch_over_dynamic_values() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), SRC).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
        .current_dir(dir.path())
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v = String::from_utf8_lossy(&out.stdout);
    // Each arm passes its class's name to std (`anyTagUnsupported`), a static string in the VIR.
    assert!(v.contains("anyTagUnsupported"), "{v}");
    for name in PRELUDE_C_TYPES {
        assert!(
            !v.contains(&format!("\"{name}\"")),
            "an arm for the opaque C type `{name}`"
        );
    }
}
