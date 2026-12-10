//! C structs passed by value in a variadic C function's `...` (#2187, docs/internals/design/
//! c-ffi.md "C structs"): a differential test of each target's variadic convention against C
//! compiled by zig's clang, as tests/c_struct_by_value.rs is of the named one. For every struct
//! shape C reads with `va_arg` what Velt passes: the struct alone (`va{i}`), after seven integers
//! (`vli{i}`) and after five integers and seven doubles (`vlf{i}`), so it lands where the
//! registers run out, with scalars after it. A variadic function also takes an HFA as a fixed
//! argument (`vfix`: Windows on arm64 passes it in integer registers too) and returns a struct
//! in memory (`vret`).
//!
//! Cranelift (debug builds) can't pass a float variadic argument on x86-64 Linux and macOS
//! (`%al`, codegen_cl's variadic.rs): there a debug build of a program passing a struct of
//! floats in `...` is that error, and the integer structs' calls (`ints()`) run in every build.

use std::fmt::Write;
use std::path::Path;

mod c_struct_shapes;
mod no_window;
#[allow(dead_code)]
mod reload_support;
#[allow(dead_code)]
mod runtime_support;
// The wasm32 run's (Unix).
#[cfg(unix)]
mod std_copy;
mod test_dir;
#[allow(dead_code)]
mod wasm_tools;
#[cfg(unix)]
mod work_dir;
mod zig_env;

use c_struct_shapes::*;

/// Is shape `fields` free of floats, so that every target passes its words in integer
/// registers or memory?
fn integer_only(fields: &[&Field]) -> bool {
    fields.iter().all(|f| f.c != "float" && f.c != "double")
}

fn c_source(shapes: &[Vec<&Field>]) -> (String, String) {
    let mut h = String::from(
        "#include <stddef.h>\n#include <stdint.h>\n#include <stdbool.h>\n#include <stdarg.h>\n\n",
    );
    let mut c = String::from("#include \"abi.h\"\n\n");
    for (i, fields) in shapes.iter().enumerate() {
        c_shape(&mut h, &mut c, i, fields);
        let _ = writeln!(h, "int64_t va{i}(int32_t k, ...);\nint64_t vli{i}(int32_t k, ...);\nint64_t vlf{i}(int32_t k, ...);");
        let _ = writeln!(c, "int64_t va{i}(int32_t k, ...) {{\n  va_list ap;\n  va_start(ap, k);\n  S{i} v = va_arg(ap, S{i});\n  int64_t t = va_arg(ap, int64_t);\n  va_end(ap);\n  return t != 99 ? -100 : chk{i}(v, k);\n}}");
        let _ = writeln!(c, "int64_t vli{i}(int32_t k, ...) {{\n  va_list ap;\n  va_start(ap, k);\n  int64_t s = 0;\n  for (int j = 0; j < 7; j++) s += va_arg(ap, int64_t);\n  S{i} v = va_arg(ap, S{i});\n  int64_t t = va_arg(ap, int64_t);\n  va_end(ap);\n  return s != 28 || t != 99 ? -100 : chk{i}(v, k);\n}}");
        // Callers in C, whose calls clang's IR shows (`variadic_calls_match_clangs`).
        let ints = "(int64_t)1, (int64_t)2, (int64_t)3, (int64_t)4, (int64_t)5";
        let _ = writeln!(c, "int64_t cva{i}(void) {{ return va{i}(1, mk{i}(1), (int64_t)99); }}\nint64_t cvli{i}(void) {{ return vli{i}(1, {ints}, (int64_t)6, (int64_t)7, mk{i}(1), (int64_t)99); }}\nint64_t cvlf{i}(void) {{ return vlf{i}(1, {ints}, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, mk{i}(1), (int64_t)99, 0.5); }}");
        let _ = writeln!(c, "int64_t vlf{i}(int32_t k, ...) {{\n  va_list ap;\n  va_start(ap, k);\n  int64_t s = 0;\n  for (int j = 0; j < 5; j++) s += va_arg(ap, int64_t);\n  double d = 0;\n  for (int j = 0; j < 7; j++) d += va_arg(ap, double);\n  S{i} v = va_arg(ap, S{i});\n  int64_t t = va_arg(ap, int64_t);\n  double u = va_arg(ap, double);\n  va_end(ap);\n  return s != 15 || d != 28.0 || t != 99 || u != 0.5 ? -100 : chk{i}(v, k);\n}}\n");
    }
    // An HFA as a fixed argument of a variadic function, an HFA of floats after it; a struct
    // result in memory from one.
    h.push_str("int64_t vfix(S0 h, int32_t k, ...);\nS8 vret(int32_t k, ...);\n");
    // A 16-byte struct after six integers and the declared `int`: in x7 and the stack's first
    // slot on Windows on arm64 (split, as its `va_arg` reads it), on the stack whole on Apple's
    // and in registers elsewhere.
    h.push_str("int64_t vstraddle(int32_t k, ...);\n");
    c.push_str("int64_t vstraddle(int32_t k, ...) {\n  va_list ap;\n  va_start(ap, k);\n  int64_t s = 0;\n  for (int j = 0; j < 6; j++) s += va_arg(ap, int64_t);\n  S7 v = va_arg(ap, S7);\n  int64_t t = va_arg(ap, int64_t);\n  va_end(ap);\n  return s != 21 || t != 99 ? -100 : chk7(v, k);\n}\n");
    c.push_str("int64_t vfix(S0 h, int32_t k, ...) {\n  va_list ap;\n  va_start(ap, k);\n  S5 v = va_arg(ap, S5);\n  va_end(ap);\n  return chk0(h, k) != 1 ? -1 : chk5(v, k);\n}\n");
    c.push_str("int64_t cvfix(void) { return vfix(mk0(6), 6, mk5(6)); }\n");
    c.push_str("S8 vret(int32_t k, ...) {\n  va_list ap;\n  va_start(ap, k);\n  S7 v = va_arg(ap, S7);\n  va_end(ap);\n  S8 r = mk8(k);\n  if (chk7(v, k) != 1) r.f0 = -1;\n  return r;\n}\n");
    (h, c)
}

/// The Velt side: the C functions of library `lib`, their symbols `prefix` and their names;
/// `address`: how `ptrOf` makes an address of a number (wasm32's keeps its low 32 bits, as C's
/// cast to a 32-bit `uintptr_t` does).
fn velt_lib(shapes: &[Vec<&Field>], lib: &str, prefix: &str, address: &str) -> String {
    let mut v = format!("import {{ CVarArgs, Ptr }} from \"velt/ffi\";\n\nfunction ptrOf(a: i64): Ptr<void> | null {{\n  // SAFETY: never read through; an address made from a number.\n  return unsafe {{ Ptr.orNull<void>({address}) }};\n}}\n\n");
    let (mut all, mut ints) = (String::new(), String::new());
    for (i, fields) in shapes.iter().enumerate() {
        velt_shape(&mut v, i, fields, lib, prefix);
        for f in ["va", "vli", "vlf"] {
            let _ = writeln!(
                v,
                "declare c(\"{lib}\") function {prefix}{f}{i}(k: i32, ...args: CVarArgs): i64;"
            );
        }
        let _ = writeln!(v, "function varargs{i}(seed: i64): string {{\n  const s = make{i}(seed);\n  const k = seed as i32;\n  // SAFETY: C reads the arguments as passed: the struct, then an `int64_t`.\n  const alone = unsafe {{ {prefix}va{i}(k, s, 99 as i64) }};\n  // SAFETY: as above, after seven `int64_t`s.\n  const late = unsafe {{ {prefix}vli{i}(k, 1 as i64, 2 as i64, 3 as i64, 4 as i64, 5 as i64, 6 as i64, 7 as i64, s, 99 as i64) }};\n  return `V{i} ${{alone}} ${{late}}`;\n}}\n");
        let _ = writeln!(v, "function floats{i}(seed: i64): string {{\n  // SAFETY: C reads five `int64_t`s, seven doubles, the struct, an `int64_t` and a double.\n  const r = unsafe {{ {prefix}vlf{i}(seed as i32, 1 as i64, 2 as i64, 3 as i64, 4 as i64, 5 as i64, 1 as f64, 2 as f64, 3 as f64, 4 as f64, 5 as f64, 6 as f64, 7 as f64, make{i}(seed), 99 as i64, 0.5 as f64) }};\n  return `F{i} ${{r}}`;\n}}\n");
        let _ = writeln!(all, "  out.push(varargs{i}(3));\n  out.push(floats{i}(4));");
        if integer_only(fields) {
            let _ = writeln!(ints, "  out.push(varargs{i}(5));");
        }
    }
    let _ = write!(v, "declare c(\"{lib}\") function {prefix}vfix(h: S0, k: i32, ...args: CVarArgs): i64;\ndeclare c(\"{lib}\") function {prefix}vret(k: i32, ...args: CVarArgs): S8;\ndeclare c(\"{lib}\") function {prefix}vstraddle(k: i32, ...args: CVarArgs): i64;\n\nfunction straddle(): string {{\n  // SAFETY: C reads six `int64_t`s, a pair of them and one more.\n  return `straddle ${{unsafe {{ {prefix}vstraddle(8, 1 as i64, 2 as i64, 3 as i64, 4 as i64, 5 as i64, 6 as i64, make7(8), 99 as i64) }}}}`;\n}}\n\n");
    let _ = write!(v, "export function all(): string[] {{\n  const out: string[] = [];\n{all}  // SAFETY: C reads an HFA of four floats after the fixed arguments.\n  out.push(`vfix ${{unsafe {{ {prefix}vfix(make0(6), 6, make5(6)) }}}}`);\n  // SAFETY: C reads a pair of integers.\n  out.push(`vret ${{unsafe {{ {prefix}vret(7, make7(7)) }} === make8(7)}}`);\n  out.push(straddle());\n  return out;\n}}\n\nexport function ints(): string[] {{\n  const out: string[] = [];\n{ints}  out.push(straddle());\n  return out;\n}}\n");
    v
}

/// What `all()` prints when every call agrees with C.
fn expected_all(shapes: &[Vec<&Field>]) -> String {
    let mut out = String::new();
    for i in 0..shapes.len() {
        let _ = writeln!(out, "V{i} 1 1\nF{i} 1");
    }
    out + "vfix 1\nvret true\nstraddle 1\n"
}

/// What `ints()` prints.
fn expected_ints(shapes: &[Vec<&Field>]) -> String {
    let mut out = String::new();
    for (i, fields) in shapes.iter().enumerate() {
        if integer_only(fields) {
            let _ = writeln!(out, "V{i} 1 1");
        }
    }
    out + "straddle 1\n"
}

fn project(dir: &Path, main: &str) -> std::path::PathBuf {
    let shapes = shapes();
    let (h, c) = c_source(&shapes);
    package(
        dir,
        (&h, &c),
        &velt_lib(&shapes, "abi", "", "a as usize"),
        main,
    )
}

/// Is the target the program runs on x86-64 Linux or macOS, where Cranelift refuses a float
/// variadic argument?
fn sysv_x86() -> bool {
    match std::env::var("VELT_ABI_TARGET")
        .ok()
        .filter(|t| !t.is_empty())
    {
        Some(t) => t.starts_with("x86_64") && !t.contains("windows"),
        None => cfg!(all(target_arch = "x86_64", not(windows))),
    }
}

fn main_of(f: &str) -> String {
    format!("import {{ {f} }} from \"abi\";\n\nfunction main() {{\n  for (const line of {f}()) {{\n    console.log(line);\n  }}\n}}\n")
}

#[test]
fn structs_cross_in_variadic_calls_in_every_build() {
    let Some(_zig) = zig_env::zig("build C sources taking structs in `...`") else {
        return;
    };
    if !runs_here() {
        return;
    }
    reload_support::build_runtime();
    let shapes = shapes();
    for (f, expected) in [
        ("all", expected_all(&shapes)),
        ("ints", expected_ints(&shapes)),
    ] {
        let dir = test_dir::TestDir::new();
        let app = project(dir.path(), &main_of(f));
        let home = home(dir.path());
        for args in [&["run", "--release"][..], &["run"][..]] {
            let o = run(&app, &home, args);
            let out = format!(
                "{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            );
            if f == "all" && args.len() == 1 && sysv_x86() {
                assert!(!o.status.success(), "{f} {args:?}:\n{out}");
                assert!(
                    out.contains("is passed a float variadic argument"),
                    "{f} {args:?}:\n{out}"
                );
                continue;
            }
            assert!(o.status.success(), "{f} {args:?}:\n{out}");
            assert_eq!(
                String::from_utf8_lossy(&o.stdout),
                expected,
                "{f} {args:?}:\n{out}"
            );
        }
    }
}

/// The arguments of the call of `callee` in LLVM IR `ir` (the first call of it), each as the
/// registers it takes (`types`): `byval` for a struct copied to the stack.
fn call_args(ir: &str, callee: &str) -> Option<Vec<String>> {
    let args = split_top(call_text(ir, callee)?);
    Some(
        args.iter()
            .map(|a| match a.contains("byval") {
                true => "byval".to_string(),
                false => types(a).into_iter().next().unwrap_or_default().join(" "),
            })
            .collect(),
    )
}

/// The argument list of the first call of `callee` in `ir`.
fn call_text<'a>(ir: &'a str, callee: &str) -> Option<&'a str> {
    // Velt's IR quotes the name (`@"vfix"`), clang's doesn't.
    let (plain, quoted) = (format!("@{callee}("), format!("@\"{callee}\"("));
    let call = |l: &&str| l.contains("call ") && (l.contains(&plain) || l.contains(&quoted));
    let line = ir.lines().find(call)?;
    let (at, len) = match line.find(&plain) {
        Some(at) => (at, plain.len()),
        None => (line.find(&quoted)?, quoted.len()),
    };
    let rest = &line[at + len..];
    let mut depth = 1;
    let (end, _) = rest.char_indices().find(|&(_, ch)| {
        match ch {
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' | '>' => depth -= 1,
            _ => {}
        }
        depth == 0
    })?;
    Some(&rest[..end])
}

/// The registers of the declared parameters of the call of `callee` in `ir`: its function type's
/// before `...` (`call i64 (i32, ...) @va0(…)`), one entry per register as [`call_args`]'s, so
/// that where the declared parameters end is compared too (on Apple arm64 a declared one moved
/// past them would go on the stack). On arm64 a pointer is an integer register.
fn declared_regs(ir: &str, callee: &str, arm: bool) -> Option<Vec<String>> {
    let (plain, quoted) = (format!("@{callee}("), format!("@\"{callee}\"("));
    let call = |l: &&str| l.contains("call ") && (l.contains(&plain) || l.contains(&quoted));
    let line = ir.lines().find(call)?;
    let at = line.find(&plain).or_else(|| line.find(&quoted))?;
    let head = line[..at].trim_end().strip_suffix(')')?;
    // Back to the `(` that opens the function type.
    let mut depth = 0;
    let open = head.char_indices().rev().find(|&(_, ch)| {
        match ch {
            ')' | ']' | '}' | '>' => depth += 1,
            '(' | '[' | '{' | '<' if depth == 0 => return true,
            '(' | '[' | '{' | '<' => depth -= 1,
            _ => {}
        }
        false
    })?;
    let params = split_top(&head[open.0 + 1..]);
    Some(
        (params.iter())
            .filter(|p| p.trim() != "...")
            .flat_map(|p| types(p).into_iter().next().unwrap_or_default())
            .map(|r| {
                if arm && r == "ptr" {
                    "int".to_string()
                } else {
                    r
                }
            })
            .collect(),
    )
}

/// The bytes of LLVM IR argument `a` (its leading type: a scalar or an array of scalars).
fn arg_bytes(a: &str) -> u32 {
    let size = |t: &str| -> u32 {
        match t.trim() {
            "double" | "ptr" => 8,
            "float" => 4,
            t => (t.strip_prefix('i'))
                .and_then(|n| n.parse::<u32>().ok())
                .map_or(0, |b| b.div_ceil(8)),
        }
    };
    let a = a.trim();
    match a.strip_prefix('[') {
        Some(arr) => {
            let (n, t) = arr.split_once(" x ").unwrap_or(("1", arr));
            let t = t.split(']').next().unwrap_or_default();
            n.trim().parse::<u32>().unwrap_or(1) * size(t)
        }
        None => size(a.split_whitespace().next().unwrap_or_default()),
    }
}

/// The arguments of the call of `callee` in `ir` as registers and 8-byte stack slots: the first
/// `fixed` arguments as [`call_args`] has them, one entry per register, the further ones as the
/// slots they take (Apple arm64's variadic arguments, which clang passes as the struct's type and
/// Velt as its eightbytes, the same bytes). `words`: the first `fixed` entries are registers
/// already (Velt's IR, whose structs are their words); otherwise `fixed` counts arguments.
fn apple_args(ir: &str, callee: &str, fixed: usize, words: bool) -> Option<Vec<String>> {
    let named = call_args(ir, callee)?;
    let args = split_top(call_text(ir, callee)?);
    let mut out = vec![];
    let mut taken = 0;
    for (k, (a, r)) in args.iter().zip(&named).enumerate() {
        if (words && out.len() < fixed) || (!words && k < fixed) {
            out.extend(r.split(' ').map(String::from));
        } else {
            out.extend((0..arg_bytes(a).div_ceil(8)).map(|_| "slot".to_string()));
        }
        taken += 1;
    }
    (taken == args.len()).then_some(out)
}

/// The conventions this machine can't run: every variadic call's arguments in the LLVM IR of
/// a release build for the target, as clang (zig's) passes the same arguments from C. A struct
/// in registers is its words where clang has the struct's type or an array, the same registers;
/// on Apple arm64 a variadic argument is its bytes, in 8-byte stack slots. On arm64 Linux the
/// calls with a struct where the registers run out are left out, as c_struct_by_value.rs's
/// are: zeros fill the registers left, which only a run checks. On arm64 a pointer and an
/// integer take the same registers.
#[test]
fn variadic_calls_match_clangs_on_the_other_targets() {
    let Some(zig) = zig_env::zig("compare variadic calls with clang's") else {
        return;
    };
    let dir = test_dir::TestDir::new();
    let app = project(dir.path(), &main_of("all"));
    let home = home(dir.path());
    let c = dir.path().join("abi/native/abi.c");
    let n = shapes().len();
    for (target, zig_target) in [
        ("x86_64-pc-windows-msvc", "x86_64-windows-gnu"),
        ("aarch64-apple-darwin", "aarch64-macos"),
        ("aarch64-unknown-linux-gnu", "aarch64-linux-gnu"),
        ("aarch64-pc-windows-msvc", "aarch64-windows-gnu"),
    ] {
        let args = ["build", "--release", "--emit", "llvm", "--target", target];
        let o = velt(&app, &home, &args);
        let ours = String::from_utf8_lossy(&o.stdout).into_owned();
        let err = String::from_utf8_lossy(&o.stderr);
        assert!(o.status.success(), "{target}: {err}");
        let ll = dir.path().join(format!("{zig_target}.ll"));
        let o = no_window::command(&zig)
            .args(["cc", "-target", zig_target, "-ffreestanding", "-O1", "-S"])
            .args(["-emit-llvm", "-o"])
            .arg(&ll)
            .arg(&c)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let theirs = std::fs::read_to_string(&ll).unwrap();
        let mut callees: Vec<(String, usize)> = vec![("vfix".into(), 2)];
        for i in 0..n {
            callees.push((format!("va{i}"), 1));
            if !target.starts_with("aarch64-unknown-linux") {
                callees.push((format!("vli{i}"), 1));
                callees.push((format!("vlf{i}"), 1));
            }
        }
        for (callee, fixed) in &callees {
            let of = |ir: &str, who: &str| {
                let args = match (target.contains("apple"), who) {
                    // Velt's: as many registers before its variadic arguments as clang's.
                    (true, "Velt") => {
                        let named = apple_args(&theirs, callee, *fixed, false)
                            .map_or(0, |a| a.iter().take_while(|r| *r != "slot").count());
                        apple_args(ir, callee, named, true)
                    }
                    (true, _) => apple_args(ir, callee, *fixed, false),
                    // One entry per register: clang's arrays and Velt's words alike. On arm64 a
                    // pointer takes an integer register (clang passes a struct of one pointer as
                    // it, Velt its eightbyte).
                    (false, _) => call_args(ir, callee).map(|a| {
                        let arm = target.starts_with("aarch64");
                        (a.iter().flat_map(|r| r.split(' ')))
                            .map(|r| if arm && r == "ptr" { "int" } else { r })
                            .map(String::from)
                            .collect()
                    }),
                };
                args.unwrap_or_else(|| {
                    let near: Vec<&str> = ir
                        .lines()
                        .filter(|l| l.contains(callee.as_str()))
                        .take(4)
                        .collect();
                    panic!(
                        "{target}: no call of `{callee}` in {who}'s IR:\n{}",
                        near.join("\n")
                    )
                })
            };
            let (a, b) = (of(&ours, "Velt"), of(&theirs, "clang"));
            assert_eq!(a, b, "{target}: the call of `{callee}` (Velt's, clang's)");
            let arm = target.starts_with("aarch64");
            let (a, b) = (
                declared_regs(&ours, callee, arm),
                declared_regs(&theirs, callee, arm),
            );
            assert!(
                a.is_some(),
                "{target}: no function type in Velt's call of `{callee}`"
            );
            assert_eq!(
                a, b,
                "{target}: `{callee}`'s declared parameters (Velt's, clang's)"
            );
        }
    }
}

/// wasm32 (c_struct_shapes.rs `run_wasm`): every call of `all()`, debug and release (LLVM both),
/// under wasmtime and in the JS glue under node. A one-scalar struct crosses as its scalar, one
/// narrower than 32 bits widened to an `int`'s slot, a `float` as it is; any other struct as
/// the address of a copy, as wasm32's variadic convention passes a `byval` argument.
#[cfg(unix)]
#[test]
fn structs_cross_in_variadic_calls_on_wasm32() {
    let Some(zig) = zig_env::zig("build C for WebAssembly taking structs in `...`") else {
        return;
    };
    let shapes = shapes();
    let (h, c) = c_source(&shapes);
    let mut names: Vec<String> = (0..shapes.len())
        .flat_map(|i| ["mk", "chk", "echo", "va", "vli", "vlf"].map(|f| format!("{f}{i}")))
        .collect();
    names.extend(["vfix", "vret", "vstraddle"].map(String::from));
    let probe = velt_lib(&shapes, "c", "velt_rt_abi_", "(a as u32) as usize");
    let expected = expected_all(&shapes);
    run_wasm(
        "c-struct-varargs-wasm32",
        &zig,
        (&probe, "all"),
        (&h, &c),
        &names,
        &expected,
    );
}
