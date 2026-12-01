//! `Date`'s zone names (std/time/zone_name.velt and its generated tables, #3570) are compiled
//! only into a program that makes a `Date` (#4204). `anyPrimitive`, which every program that
//! operates on objects held as `any` has, used to test every such value for a `Date` and call
//! its `toString()`, so a program with no `Date` carried the tables (+64 KB, +14.6% build time).
//! The test now compiles only where `Date`'s constructor is (`stdUsed("Date")`).
//!
//! The check: the symbols of the zone name's functions in the program's VIR, the names its
//! object file has (`nm` shows the same).

mod no_window;
mod test_dir;

/// The symbols of `Date`'s zone name: the hook, the module's functions and the `Date` text that
/// calls the hook.
const ZONE_SYMBOLS: &[&str] = &[
    "_V3stdP4langP5hooksP16date__zone__name",
    "_V3stdP4timeP10zone__name",
    "_V3stdP7preludeP4dateN8timeText",
];

/// The VIR of `velt build main.velt` (`main` its source).
fn vir(src: &str) -> String {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir"])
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

/// The zone symbols a function of `v` is defined by.
fn zone_functions(v: &str) -> Vec<&'static str> {
    ZONE_SYMBOLS
        .iter()
        .copied()
        .filter(|s| {
            v.lines()
                .any(|l| l.starts_with("fn#") && l.contains(&format!(" {s}")))
        })
        .collect()
}

/// Operators and member calls on `any` (so `anyPrimitive` and every class's methods are live),
/// `console.log` of unions, arrays and a caught `Error`, as tests/golden/std/array_flat_map_reduce
/// has them: no `Date`.
const NO_DATE: &str = r#"const v: any = [1, 2];
console.log(v.flatMap((x: number) => [x, x]));
const o: any = { valueOf: () => 3 };
console.log(o + 1, o * 2, o > 2, o == 3, `${o}`);
const mixed: (number | number[])[] = [1, [2, 3]];
console.log(mixed, String(mixed));
try {
  ([] as number[]).reduce((a, b) => a + b);
} catch (e) {
  console.log(e instanceof TypeError, (e as Error).message);
}
"#;

#[test]
fn a_program_with_no_date_has_none_of_the_zone_names() {
    let found = zone_functions(&vir(NO_DATE));
    assert!(found.is_empty(), "zone-name functions compiled: {found:?}");
}

#[test]
fn a_date_held_as_any_has_them() {
    // The check above finds the functions where they are compiled.
    let src = "const a: any = new Date(0);\nconsole.log((a + \"\").length > 0);\n";
    assert_eq!(zone_functions(&vir(src)), ZONE_SYMBOLS);
}
