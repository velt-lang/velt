//! `T | void` and `T | undefined` (#4986): one type for lowering. Sema keeps `T | void` apart
//! only to take a `void` value as `undefined` (`Types::void_union`); a program converting
//! between the two, values and function types alike, lowers exactly as the same program with
//! `undefined` written for `void`.

mod no_window;
mod test_dir;

/// The VIR of `src`, compiled as `main.velt`.
fn vir_of(src: &str) -> String {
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

/// Values and function values of `number | void` and `boolean | void` types, converted to
/// and from the same types written with `undefined` (`U`).
const SRC: &str = "
type OnKey = (k: string) => boolean | VOID;
function maybe(flag: boolean): number | VOID {
  if (flag) return 1;
  return undefined;
}
function fire(cb: OnKey, k: string): boolean | undefined {
  return cb(k);
}
const a: number | VOID = maybe(true);
const b: number | undefined = a;
const c: number | VOID = b;
const h: () => number | VOID = () => 2;
const k: () => number | undefined = h;
const back: () => number | VOID = k;
const keys: OnKey[] = [(s) => s === \"x\", (s) => (s.length > 3 ? true : undefined)];
console.log(a, b, c, k(), back(), fire(keys[0], \"x\"), fire(keys[1], \"ab\"));
";

#[test]
fn a_void_union_lowers_as_the_undefined_union() {
    let with_void = vir_of(&SRC.replace("VOID", "void"));
    let with_undefined = vir_of(&SRC.replace("VOID", "undefined"));
    assert!(
        with_void == with_undefined,
        "the VIR differs:\n--- void ---\n{with_void}\n--- undefined ---\n{with_undefined}"
    );
}
