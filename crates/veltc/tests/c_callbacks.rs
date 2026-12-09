//! C calling back into Velt (#2187 step 5, docs/internals/design/c-ffi.md "Function pointers"):
//! what the goldens (tests/golden/lang/c_functions) can't check, as its exit code differs by
//! build. A panic in a function C calls through a pointer never unwinds through C's frames, even
//! with a `catchPanic` up the stack: the process ends at the C function's boundary (a debug
//! build's panic report, a release build's abort), as for `@export`.

use std::path::Path;
use std::process::Output;

mod no_window;
#[allow(dead_code)]
mod reload_support;
#[allow(dead_code)]
mod runtime_support;
mod test_dir;

/// A package `cb` calling the platform's C library (unchecked: the header check needs zig,
/// tests/c_headers.rs), with `lib` as its source, and a program allowing it, with `main`.
fn project(dir: &Path, lib: &str, main: &str) {
    let pkg = dir.join("cb");
    let app = dir.join("app");
    std::fs::create_dir_all(pkg.join("src")).unwrap();
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(
        pkg.join("package.velt"),
        "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = { name: \"cb\", version: \"0.1.0\", native: { c: { c: { unchecked: true } } } };\n",
    )
    .unwrap();
    std::fs::write(pkg.join("src/lib.velt"), lib).unwrap();
    std::fs::write(
        app.join("package.velt"),
        "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = {\n  name: \"app\",\n  version: \"0.1.0\",\n  allowNative: [\"cb\"],\n  dependencies: { cb: { path: \"../cb\" } },\n};\n",
    )
    .unwrap();
    std::fs::write(app.join("src/main.velt"), main).unwrap();
}

fn velt(dir: &Path, args: &[&str]) -> Output {
    no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .current_dir(dir.join("app"))
        .env("NO_COLOR", "1")
        .output()
        .unwrap()
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

const SORTING_LIB: &str = r#"import { CFunction, Ptr } from "velt/ffi";

declare c("c") function qsort(
  base: i32[],
  n: usize,
  size: usize,
  cmp: CFunction<(a: Ptr<void>, b: Ptr<void>) => i32>,
): void;

function fussy(a: Ptr<void>, b: Ptr<void>): i32 {
  // SAFETY: qsort passes pointers to elements of the i32 array it sorts.
  const x = unsafe { Ptr.read(Ptr.cast<i32>(a), 0) };
  if (x < 0) {
    panic(`can't compare ${x}`);
  }
  return 0;
}

export function sorted(xs: i32[]): i32[] {
  // SAFETY: `xs` has `xs.length` elements of 4 bytes, which qsort only permutes.
  unsafe {
    qsort(xs, xs.length as usize, 4, fussy);
  }
  return xs;
}
"#;

const CATCHING_MAIN: &str = r#"import { catchPanic } from "velt/task";
import { sorted } from "cb";

async function sortSome(): Promise<i32> {
  return sorted([2, -1, 3])[0];
}

async function main() {
  console.log(sorted([2, 1]).length);
  try {
    console.log(await catchPanic(sortSome));
  } catch (e) {
    console.log("caught");
  }
  console.log("after");
}
"#;

#[test]
fn a_panic_in_a_c_function_pointer_does_not_unwind_into_c() {
    reload_support::build_runtime();
    let dir = test_dir::TestDir::new();
    project(dir.path(), SORTING_LIB, CATCHING_MAIN);
    for args in [
        &["run"][..],
        &["run", "--release"][..],
        &["run", "--release", "-g"][..],
    ] {
        let o = velt(dir.path(), args);
        let out = text(&o);
        assert!(!o.status.success(), "velt {args:?}:\n{out}");
        assert_eq!(
            String::from_utf8_lossy(&o.stdout),
            "2\n",
            "velt {args:?}:\n{out}"
        );
        assert!(
            out.contains("panic: can't compare -1") && !out.contains("caught"),
            "velt {args:?}:\n{out}"
        );
    }
}
