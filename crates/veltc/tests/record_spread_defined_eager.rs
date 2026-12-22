//! `{ ...r }` in a program that can define properties on records calls std's
//! `recordFromSpreadDefined` (std/lang/record/spread_defined.velt, velt_sema `record_literal.rs`),
//! a module sema demands during the check only where `Record`'s defined properties are loaded, so
//! it is not among the modules read up front (`ON_DEMAND_MODULES`). With std up front
//! (`VELT_EAGER_STD=1`) the check must still be able to demand it (veltc driver `std_load.rs`
//! `serve`); otherwise such a program stopped the compiler: "std's `recordFromSpreadDefined` ... is
//! not loaded, which the compiler calls". The VIR is the same either way.

mod no_window;
mod test_dir;

/// A record with a property `Object.defineProperty` defined, and a spread of a record.
const PROGRAM: &str = "const hidden: Record<string, number> = { a: 1 };
Object.defineProperty(hidden, \"h\", {
  value: 2,
  enumerable: false,
  writable: false,
  configurable: true,
});
const r: Record<string, number> = { b: 3 };
const copy = { ...r };
console.log(Object.keys(copy).length, hidden.a);
";

fn vir(eager: bool) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), PROGRAM).unwrap();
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
        "eager: {eager}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn a_spread_with_defined_properties_builds_with_std_up_front() {
    let demand = vir(false);
    assert!(demand.contains("recordFromSpreadDefined"), "{demand}");
    let eager = vir(true);
    assert!(demand == eager, "the VIR differs with std up front");
}
