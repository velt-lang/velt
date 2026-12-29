//! What a class's static members cost a program that never asks an `any` for one (velt_sema
//! `static_tables`): a method held as an `any` may be given any array, so every array of its parameter's
//! element type might be a view of one, and each access of such an array asks. The class of a value
//! that is only compared brings nothing.

#[allow(dead_code)]
mod no_window;
#[allow(dead_code)]
mod reload_support;
mod test_dir;

use reload_support::{Dev, Mark};
use test_dir::TestDir;

/// The optimized VIR of a program with a static method that takes an `f32[]`, and `rest`.
fn vir_with(rest: &str) -> String {
    let src = format!(
        "class Shape {{
  constructor(public size: number) {{}}
  static from(xs: f32[]): Shape {{ return new Shape(xs.length); }}
}}
const xs: f32[] = [];
for (let i = 0; i < 100; i++) {{ xs.push(i as f32); }}
let sum = 0;
for (let i = 0; i < xs.length; i++) {{ sum += xs[i]; }}
const o: any = Shape.from(xs);
console.log(sum, o.size);
{rest}
"
    );
    let dir = TestDir::new();
    std::fs::write(dir.path().join("main.velt"), src).unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "main.velt", "--emit", "vir", "--release"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{err}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn a_class_only_compared_makes_no_array_a_view() {
    // One of the functions of a view of an `f32[]`, whichever of them are not inlined.
    let views = |rest: &str| {
        let vir = vir_with(rest);
        let mut fns = vir.lines().filter(|l| l.starts_with("fn#"));
        fns.any(|l| l.contains("P11array__viewN") && l.contains("_T3f32("))
    };
    for compared in [
        "console.log(o.constructor === Shape);",
        "console.log(o.constructor !== Shape);",
        "const p: any = [1]; console.log(o.constructor === p.constructor);",
    ] {
        assert!(!views(compared), "{compared}");
    }
    // The method may be called with any array here.
    for kept in [
        "console.log(o.constructor.from([1.5]).size);",
        "const k = o.constructor; console.log(k === Shape, k.from([1.5]).size);",
        "const k: any = Shape; console.log(k.from([1.5]).size);",
    ] {
        assert!(views(kept), "{kept}");
    }
}

/// An edit under `velt dev` that asks the class of a value for a static member, in a program that only
/// compared it, and one that takes that back.
#[test]
fn an_edit_that_asks_for_a_static_member_gets_it() {
    let dir = TestDir::new();
    let write = |name: &str, text: &str| std::fs::write(dir.path().join(name), text).unwrap();
    let shown = |code: &str| {
        format!(
            "import {{ Shape }} from \"./shape\";\n\
             export function shown(o: any): string {{ return `${{o.constructor === Shape}} ${{{code}}}`; }}\n"
        )
    };
    write(
        "shape.velt",
        "export class Shape {\n  static made = 3;\n  static twice(xs: number[]): number { return xs.length * 2; }\n}\n",
    );
    write("shown.velt", &shown("0"));
    write(
        "main.velt",
        "import { Shape } from \"./shape\";\nimport { shown } from \"./shown\";\n\
         let last = \"\";\nconst o: any = new Shape();\n\
         setInterval(() => {\n  const now = shown(o);\n  if (now !== last) { last = now; console.log(now); }\n}, 5);\n",
    );
    let dev = Dev::start_with_env(dir.path(), &["-v"], &[("VELT_DEV_VERIFY", "1")]);
    dev.wait_stdout(Mark::default(), "true 0")
        .unwrap_or_else(|e| panic!("{e}"));
    for (code, line) in [
        ("o.constructor.twice([1, 2])", "true 4"),
        ("1", "true 1"),
        ("o.constructor.made", "true 3"),
    ] {
        let mark = dev.mark();
        write("shown.velt", &shown(code));
        dev.wait_stdout(mark, line)
            .unwrap_or_else(|e| panic!("{code}: {e}"));
    }
}
