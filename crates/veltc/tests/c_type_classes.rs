//! A `declare c type` is not a class (#4125): it gets no class id and no arm in a dispatch over
//! the program's classes, so a program's class ids and dispatches are the same whether or not it
//! (or a C binding std has loaded) declares one. Before, one in a hook module std reads up front
//! (`clock_linux.velt`'s `timespec`) shifted every later class id and added an arm to
//! `Object.prototype.toString`'s dispatch, so VIR differed with std read up front and on demand.

use std::path::Path;
use std::process::Command;

mod no_window;
mod test_dir;

/// Every value kind a dispatch over classes reads: classes and a subclass, objects, arrays,
/// strings, numbers, a `Map`, through `toString`, `instanceof`, `console.log`, `JSON`, `in`,
/// `Object.keys`, `Reflect.has` and a downcast.
const PROGRAM: &str = "class Point {
  x = 1;
  y = 2;
}

class Labeled extends Point {
  label = \"p\";
}

function show(v: any): string {
  return Object.prototype.toString.call(v);
}

function main() {
  const values: any[] = [new Point(), new Labeled(), {}, [1], \"s\", 2, new Map<string, number>()];
  for (const v of values) {
    console.log(show(v), v instanceof Point, v instanceof Labeled, typeof v);
    console.log(v);
    console.log(JSON.stringify(v), Object.keys(v), \"x\" in v, Reflect.has(v, \"y\"));
  }
  const asPoint = values[1] as Point;
  console.log(asPoint.x);
}
";

/// `velt build --emit vir` of `source` (for `target`, else the host), with std read on demand.
fn vir(dir: &Path, source: &str, target: Option<&str>) -> String {
    let file = dir.join("p.velt");
    std::fs::write(&file, source).unwrap();
    let mut cmd: Command = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.arg("build").arg(&file).args(["--emit", "vir"]);
    if let Some(t) = target {
        cmd.args(["--target", t]);
    }
    cmd.env("VELT_HOME", dir.join("home"))
        .env("VELT_BUILD_CACHE", "off")
        .env("VELT_BUILD_STAMP", "off")
        .env_remove("VELT_EAGER_STD");
    let o = cmd.output().unwrap();
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "{err}");
    String::from_utf8_lossy(&o.stdout).into_owned()
}

/// The class id tests of `vir` (`_n = eq _m, <id>_u64`, locals renumbered), in order: the class
/// ids a dispatch compares against, arm by arm.
fn class_tests(vir: &str) -> Vec<String> {
    vir.lines()
        .filter(|l| l.contains(" = eq _") && l.trim_end().ends_with("_u64"))
        .map(|l| l.rsplit(", ").next().unwrap_or("").to_string())
        .collect()
}

/// The program and the program with a `declare c type` have the same class ids and the same
/// dispatches, and the C type is in none of them, for `target`.
fn same_classes_with_a_c_type(target: Option<&str>) {
    let tmp = test_dir::TestDir::new();
    let without = vir(tmp.path(), PROGRAM, target);
    let with = vir(
        tmp.path(),
        &format!("{PROGRAM}\ndeclare c type velt_test_handle_t;\n"),
        target,
    );
    let (a, b) = (class_tests(&without), class_tests(&with));
    assert!(a.len() > 20, "the program has class dispatches: {a:?}");
    assert_eq!(
        a, b,
        "class ids or dispatch arms changed with a `declare c type`"
    );
    assert!(
        !with.contains("\"velt_test_handle_t\""),
        "the C type is named in a dispatch"
    );
}

#[test]
fn a_c_type_changes_no_class_id_or_dispatch() {
    same_classes_with_a_c_type(None);
}

#[test]
fn a_c_type_changes_no_class_id_or_dispatch_on_webassembly() {
    same_classes_with_a_c_type(Some("wasm32-wasip1"));
}

/// A pointer to a C type still has no dynamic form: converting it to `any` stays the error it was.
#[test]
fn a_pointer_to_a_c_type_is_still_not_an_any() {
    let tmp = test_dir::TestDir::new();
    let file = tmp.path().join("p.velt");
    let source = "import { Ptr } from \"velt/ffi\";

declare c type velt_test_handle_t;

function main() {
  const p: Ptr<velt_test_handle_t> | null = null;
  const a: any = p;
  console.log(a);
}
";
    std::fs::write(&file, source).unwrap();
    let o = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .arg("check")
        .arg(&file)
        .env("VELT_HOME", tmp.path().join("home"))
        .env("VELT_BUILD_CACHE", "off")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(!o.status.success(), "{err}");
    assert!(
        err.contains("a C pointer (`Ptr<velt_test_handle_t> | null`) can't be converted to `any`"),
        "{err}"
    );
}
