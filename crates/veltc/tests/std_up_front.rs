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

fn vir(program: &str, eager: bool) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), program).unwrap();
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
    let demand = vir(PROGRAM, false);
    assert!(demand.contains("recordFromSpreadDefined"), "{demand}");
    let eager = vir(PROGRAM, true);
    assert!(demand == eager, "the VIR differs with std up front");
}

/// Programs that call a hook whose module isn't loaded up front, and the hook.
const LATE_HOOKS: &[(&str, &str)] = &[
    (
        "timerCallback",
        "const f: any = () => console.log(\"tick\");\nsetTimeout(f, 1);\n",
    ),
    (
        "anyElements",
        "const v: any = [1, 2];\nconst [a, b] = v;\nconsole.log(a, b);\n",
    ),
    (
        "anyArgOrThrow",
        "const v: any = [1, 2];\ntry {\n  v.forEach(1);\n} catch (e) {\n  console.log(String(e));\n}\n",
    ),
];

/// A module that imports a class (`Set`) isn't loaded up front: std's text of an `any` asks the
/// value for each class the program has, so it would ask for one more there.
#[test]
fn std_up_front_brings_no_class_a_program_does_not_use() {
    let program = "const o: any = { a: 1 };\nconsole.log(String(o.a));\n";
    let demand = vir(program, false);
    assert!(demand.contains("anyText"), "{demand}");
    assert!(
        demand == vir(program, true),
        "the VIR differs with std up front"
    );
}

/// A check with std up front may demand any module that isn't loaded there, whichever hook needs
/// it: no list of them has to name it (`velt_loader::loaded_up_front`).
#[test]
fn a_hook_of_a_module_not_loaded_up_front_is_demanded_with_std_up_front() {
    for (hook, program) in LATE_HOOKS {
        let demand = vir(program, false);
        assert!(demand.contains(hook), "{hook} isn't called: {demand}");
        assert!(
            demand == vir(program, true),
            "{hook}: the VIR differs with std up front"
        );
    }
}
