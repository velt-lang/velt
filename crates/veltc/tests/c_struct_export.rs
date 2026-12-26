//! C structs passed to and returned from `@export` functions by value: C calling Velt (#2187,
//! docs/internals/design/c-ffi.md "Exported functions"), the differential test of the callee's
//! side of each target's C calling convention, as tests/c_struct_by_value.rs is of the caller's.
//! For every struct shape a package's C sources (compiled by zig's clang) call Velt's exports:
//! one returning the struct (`vmk{i}`), one taking it (`vchk{i}`), one doing both (`vecho{i}`) and
//! one taking it after five integers and seven doubles, with scalars after it (`vlate{i}`), so it
//! arrives where the registers run out; C checks every field Velt returns and Velt every field C
//! passes. An export that calls C with the struct it was given (`vround`) closes the round trip.
//!
//! C calls the exports by name, which a package's C on Windows can't (its DLL can't call into
//! the executable, c-ffi.md "Limitations"): the runs are on Unix (x86-64 Linux and macOS, arm64
//! Linux and macOS), debug and release builds; Win64 and Windows on arm64 are compared with
//! clang's signatures, as the other conventions this machine can't run are.

use std::fmt::Write;
use std::path::{Path, PathBuf};

mod c_struct_shapes;
mod no_window;
mod process_tree;
#[allow(dead_code)]
mod reload_support;
mod std_copy;
mod step_output;
mod test_dir;
mod timed_output;
#[allow(dead_code)]
mod wasm_tools;
#[cfg(unix)]
#[allow(dead_code)]
mod work_dir;
mod zig_env;
mod zig_home;

use c_struct_shapes::*;
use step_output::step_output;

/// The exports' names, for clang's declarations of them.
const EXPORTS: &[&str] = &["vmk", "vchk", "vecho", "vlate", "vround"];

fn c_source(shapes: &[Vec<&Field>]) -> (String, String) {
    let mut h = String::from("#include <stddef.h>\n#include <stdint.h>\n#include <stdbool.h>\n\n");
    let mut c = String::from("#include \"abi.h\"\n\n");
    for (i, fields) in shapes.iter().enumerate() {
        c_shape(&mut h, &mut c, i, fields);
        let _ = writeln!(h, "S{i} vmk{i}(int64_t seed);\nint64_t vchk{i}(S{i} v, int64_t seed);\nS{i} vecho{i}(S{i} v);\nint64_t vlate{i}(int64_t k, int64_t a, int64_t b, int64_t c, int64_t d, int64_t e, double f, double g, double h, double i, double j, double l, double m, S{i} s, int64_t t, double u);\nint64_t drive{i}(int64_t seed);");
        let _ = writeln!(c, "int64_t drive{i}(int64_t seed) {{\n  if (chk{i}(vmk{i}(seed), seed) != 1) return -1;\n  if (vchk{i}(mk{i}(seed), seed) != 1) return -2;\n  if (chk{i}(vecho{i}(mk{i}(seed)), seed) != 1) return -3;\n  return vlate{i}(seed, 1, 2, 3, 4, 5, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, mk{i}(seed), 99, 0.5) == 1 ? 1 : -4;\n}}\n");
    }
    // The round trip: Velt's export calls C's `echo7` and `echo8` (a struct in registers and one
    // in memory) with the structs C gave it.
    h.push_str("S7 vround(S7 a, S8 b, int64_t seed);\nint64_t drive_round(int64_t seed);\n");
    c.push_str("int64_t drive_round(int64_t seed) {\n  return chk7(vround(mk7(seed), mk8(seed), seed), seed);\n}\n");
    // A NULL where Velt's struct has a non-null pointer field.
    h.push_str("typedef struct NP { void *p; int64_t n; } NP;\nint64_t vnp(NP v);\nint64_t drive_np(void);\n");
    c.push_str("int64_t drive_np(void) {\n  NP v = { 0, 7 };\n  return vnp(v);\n}\n");
    (h, c)
}

fn velt_lib(shapes: &[Vec<&Field>]) -> String {
    let mut v = String::from("import * as ffi from \"velt/ffi\";\nimport { Ptr } from \"velt/ffi\";\n\nfunction ptrOf(a: i64): Ptr<void> | null {\n  // SAFETY: never read through; an address made from a number.\n  return unsafe { Ptr.orNull<void>(a as usize) };\n}\n\n");
    let mut all = String::new();
    for (i, fields) in shapes.iter().enumerate() {
        velt_shape(&mut v, i, fields, "abi", "");
        let _ = writeln!(v, "@ffi.export(\"vmk{i}\")\nfunction vmk{i}(seed: i64): S{i} {{\n  return make{i}(seed);\n}}\n@ffi.export(\"vchk{i}\")\nfunction vchk{i}(v: S{i}, seed: i64): i64 {{\n  return v === make{i}(seed) ? 1 : -1;\n}}\n@ffi.export(\"vecho{i}\")\nfunction vecho{i}(v: S{i}): S{i} {{\n  return v;\n}}");
        let _ = writeln!(v, "@ffi.export(\"vlate{i}\")\nfunction vlate{i}(k: i64, a: i64, b: i64, c: i64, d: i64, e: i64, f: f64, g: f64, h: f64, i: f64, j: f64, l: f64, m: f64, s: S{i}, t: i64, u: f64): i64 {{\n  if (a + b + c + d + e !== 15 || f + g + h + i + j + l + m !== 28 || t !== 99 || u !== 0.5) {{\n    return -100;\n  }}\n  return s === make{i}(k) ? 1 : -1;\n}}\ndeclare c(\"abi\") function drive{i}(seed: i64): i64;\n");
        let _ = writeln!(
            all,
            "    out.push(`X{i} ${{drive{i}(3)}} ${{drive{i}(-2)}}`);"
        );
    }
    v.push_str("@ffi.export(\"vround\")\nfunction vround(a: S7, b: S8, seed: i64): S7 {\n  // SAFETY: C's `echo7` returns what it is given.\n  const x = unsafe { echo7(a) };\n  // SAFETY: as above, `echo8`.\n  const y = unsafe { echo8(b) };\n  return x === make7(seed) && y === make8(seed) ? x : make7(seed + 1);\n}\ndeclare c(\"abi\") function drive_round(seed: i64): i64;\n");
    v.push_str("export declare c struct NP { p: Ptr<void>; n: i64; }\n@ffi.export(\"vnp\")\nfunction vnp(v: NP): i64 {\n  return v.n;\n}\ndeclare c(\"abi\") function drive_np(): i64;\n\nexport function nullField(): i64 {\n  // SAFETY: C passes a struct with a NULL where Velt's field is never NULL.\n  return unsafe { drive_np() };\n}\n\n");
    let _ = write!(v, "export function all(): string[] {{\n  const out: string[] = [];\n  // SAFETY: C calls the exports with the structs by value.\n  unsafe {{\n{all}    out.push(`round ${{drive_round(4)}}`);\n  }}\n  return out;\n}}\n");
    v
}

fn project(dir: &Path, main: &str) -> PathBuf {
    let shapes = shapes();
    let (h, c) = c_source(&shapes);
    package(dir, (&h, &c), &velt_lib(&shapes), main)
}

#[cfg(unix)]
fn expected(shapes: &[Vec<&Field>]) -> String {
    let mut out = String::new();
    for i in 0..shapes.len() {
        let _ = writeln!(out, "X{i} 1 1");
    }
    out + "round 1\n"
}

#[cfg(unix)]
#[test]
fn c_calls_exports_with_structs_by_value_in_every_build() {
    let Some(_zig) = zig_env::zig("build C sources calling exports with structs") else {
        return;
    };
    if !runs_here() {
        return;
    }
    let dir = test_dir::TestDir::new();
    let main = "import { all } from \"abi\";\n\nfunction main() {\n  for (const line of all()) {\n    console.log(line);\n  }\n}\n";
    let app = project(dir.path(), main);
    let home = home(dir.path());
    for args in [&["run", "--release"][..], &["run"][..]] {
        let o = run(&app, &home, args);
        let out = format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        assert!(o.status.success(), "velt {args:?}:\n{out}");
        assert_eq!(
            String::from_utf8_lossy(&o.stdout),
            expected(&shapes()),
            "velt {args:?}:\n{out}"
        );
    }
}

/// A struct C passes to an export has its non-null pointer fields checked, as one a C function
/// returns does: C left `p` NULL, so the export stops the program, naming the field.
#[cfg(unix)]
#[test]
fn a_null_in_a_non_null_pointer_field_from_c_stops_the_export() {
    let Some(_zig) = zig_env::zig("build C sources passing a struct with a NULL field") else {
        return;
    };
    if !runs_here() {
        return;
    }
    let dir = test_dir::TestDir::new();
    let main = "import { nullField } from \"abi\";\n\nfunction main() {\n  console.log(\"before\");\n  console.log(nullField());\n}\n";
    let app = project(dir.path(), main);
    let home = home(dir.path());
    for args in [&["run", "--release"][..], &["run"][..]] {
        let o = run(&app, &home, args);
        let out = format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&o.stdout), "before\n", "{out}");
        assert!(
            out.contains("C passed a `NP` whose field `p` is NULL for parameter 1 of `vnp`"),
            "velt {args:?}:\n{out}"
        );
        assert!(!o.status.success(), "velt {args:?}:\n{out}");
    }
}

/// The conventions this machine can't run, Windows' among them: every export's signature in the
/// LLVM IR of a release build for the target, as clang (zig's) declares the same function for C
/// calling it. On arm64 a struct of one pointer is compared as the integer register it takes, and
/// a struct past the registers (`vlate{i}`) with the registers it leaves unused before it
/// ([`aapcs64_stack`]).
#[test]
fn export_signatures_match_clangs_on_the_other_targets() {
    let Some(zig) = zig_env::zig("compare export signatures with clang's") else {
        return;
    };
    let dir = test_dir::TestDir::new();
    let main =
        "import { all } from \"abi\";\n\nfunction main() {\n  console.log(all().length);\n}\n";
    let app = project(dir.path(), main);
    let home = home(dir.path());
    let c = dir.path().join("abi/native/abi.c");
    let lone = (shapes().iter())
        .position(|fs| fs.len() == 1 && fs[0].c == PTR.c)
        .unwrap();
    for (target, zig_target) in [
        ("x86_64-pc-windows-msvc", "x86_64-windows-gnu"),
        ("aarch64-apple-darwin", "aarch64-macos"),
        ("aarch64-unknown-linux-gnu", "aarch64-linux-gnu"),
        ("aarch64-pc-windows-msvc", "aarch64-windows-gnu"),
    ] {
        let args = ["build", "--release", "--emit", "llvm", "--target", target];
        let o = velt(&app, &home, &args);
        let ir = String::from_utf8_lossy(&o.stdout).into_owned();
        assert!(
            o.status.success(),
            "{target}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        let ll = dir.path().join(format!("{zig_target}.ll"));
        let o = step_output(
            no_window::command(&zig)
                .args(["cc", "-target", zig_target, "-ffreestanding", "-O1", "-S"])
                .args(["-emit-llvm", "-o"])
                .arg(&ll)
                .arg(&c),
        );
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let theirs = grouped_signatures(&std::fs::read_to_string(&ll).unwrap(), "declare", EXPORTS);
        let ours = signatures(&ir, "define", EXPORTS);
        let arm = target.starts_with("aarch64");
        let mut compared = 0;
        let mut padded = 0;
        for (name, (ret, ps)) in &theirs {
            let mut sig = match arm {
                true => (ret.clone(), aapcs64_stack(ps, target.contains("apple"))),
                false => (ret.clone(), ps.concat()),
            };
            padded += usize::from(sig.1 != ps.concat());
            if arm && name.ends_with(&lone.to_string()) && !name.ends_with(&format!("1{lone}")) {
                for t in sig.0.iter_mut().chain(&mut sig.1) {
                    if t == "ptr" {
                        *t = "int".to_string();
                    }
                }
            }
            let ours = (ours.get(name))
                .unwrap_or_else(|| panic!("{target}: no `{name}` defined in Velt's IR"));
            assert_eq!(ours, &sig, "{target}: `{name}` (Velt's, clang's)");
            compared += 1;
        }
        assert!(compared > 60, "{target}: only {compared} compared");
        assert!(
            !arm || padded > 3,
            "{target}: only {padded} structs past the registers"
        );
    }
}

/// The registers Velt's definition takes for parameters `ps` as clang's declaration has them
/// (each parameter's registers apart), on arm64. A struct that doesn't fit in the registers left
/// goes on the stack, and the registers of its kind go unused (AAPCS64, C.12 and C.14): Velt's
/// definition takes them as parameters first, so LLVM leaves the struct on the stack. Outside
/// Apple's convention a float struct there is in 8-byte words. A parameter past the registers
/// here is either such a struct or no float.
fn aapcs64_stack(ps: &[Vec<String>], apple: bool) -> Vec<String> {
    const REGS: usize = 8;
    let (mut ngrn, mut nsrn) = (0, 0);
    let mut out = vec![];
    for p in ps {
        let n = p.len();
        let float = p.iter().all(|t| t == "float" || t == "double");
        let used = match float {
            _ if p == &["sret"] => {
                out.extend(p.iter().cloned());
                continue;
            }
            true => &mut nsrn,
            false => &mut ngrn,
        };
        if *used + n <= REGS {
            *used += n;
            out.extend(p.iter().cloned());
            continue;
        }
        let pad = if float { "double" } else { "int" };
        out.extend(std::iter::repeat_n(pad.to_string(), REGS - *used));
        *used = REGS;
        match float && !apple && p[0] == "float" {
            true => out.extend(std::iter::repeat_n("double".to_string(), n.div_ceil(2))),
            false => out.extend(p.iter().cloned()),
        }
    }
    out
}

/// An export taking a struct has no WebAssembly form, as any export: an error, not a crash.
#[test]
fn an_export_with_a_struct_is_an_error_on_webassembly() {
    let dir = test_dir::TestDir::new();
    let probe = "import * as ffi from \"velt/ffi\";\n\
        export declare c struct P { x: f64; y: f64; }\n\
        @ffi.export(\"std_probe_take\")\n\
        function take(p: P): P {\n  return p;\n}\n\
        export function run(): f64 {\n  return 1;\n}\n";
    let std = std_copy::with_probe(dir.path(), probe);
    let app = dir.path().join("app");
    std::fs::create_dir_all(&app).unwrap();
    let main =
        "import { run } from \"velt/probe\";\n\nfunction main() {\n  console.log(run());\n}\n";
    std::fs::write(app.join("main.velt"), main).unwrap();
    let o = step_output(
        no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args([
                "build",
                "--emit",
                "vir",
                "--target",
                "wasm32-wasip1",
                "main.velt",
            ])
            .current_dir(&app)
            .env("NO_COLOR", "1")
            .env("VELT_STD", &std),
    );
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(!o.status.success(), "{err}");
    assert!(
        err.contains("`@export(\"std_probe_take\")` has no WebAssembly form"),
        "{err}"
    );
    assert!(!err.contains("ICE"), "{err}");
}
