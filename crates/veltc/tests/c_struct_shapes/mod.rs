//! The C structs of the differential tests of structs by value (tests/c_struct_by_value.rs,
//! tests/c_struct_varargs.rs): the field types and struct shapes, each shape's C functions and
//! Velt declarations, and the package and app that build and run them.

use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::process::Output;

/// A field type: its C spelling, its Velt type, and how a value is made from `base` (an `i64`)
/// in C and in Velt.
pub struct Field {
    pub c: &'static str,
    pub velt: &'static str,
    pub c_value: &'static str,
    pub velt_value: &'static str,
}

const fn f(
    c: &'static str,
    velt: &'static str,
    c_value: &'static str,
    velt_value: &'static str,
) -> Field {
    Field {
        c,
        velt,
        c_value,
        velt_value,
    }
}

pub const I8: Field = f("int8_t", "i8", "(int8_t)(B % 100)", "(B % 100) as i8");
pub const U8: Field = f("uint8_t", "u8", "(uint8_t)(B % 200)", "(B % 200) as u8");
pub const I16: Field = f(
    "int16_t",
    "i16",
    "(int16_t)(B % 30000)",
    "(B % 30000) as i16",
);
pub const U16: Field = f(
    "uint16_t",
    "u16",
    "(uint16_t)(B % 60000)",
    "(B % 60000) as u16",
);
pub const I32: Field = f("int32_t", "i32", "(int32_t)(B * 7)", "(B * 7) as i32");
pub const U32: Field = f("uint32_t", "u32", "(uint32_t)(B * 9)", "(B * 9) as u32");
pub const I64: Field = f("int64_t", "i64", "(int64_t)(B * 12345)", "B * 12345");
pub const U64: Field = f("uint64_t", "u64", "(uint64_t)(B * 777)", "(B * 777) as u64");
pub const F32: Field = f(
    "float",
    "f32",
    "(float)(B % 1000) / 4.0f",
    "((B % 1000) as f32) / 4",
);
pub const F64: Field = f("double", "f64", "(double)B / 8.0", "(B as f64) / 8");
pub const BOOL: Field = f("_Bool", "bool", "(B % 2) == 1", "(B % 2) == 1");
pub const PTR: Field = f(
    "void *",
    "Ptr<void> | null",
    "(void *)(uintptr_t)(B * 16)",
    "ptrOf(B * 16)",
);

// `size_t` and `ptrdiff_t`, 4 bytes on wasm32 where Velt's are 8: values that fit 32 bits.
pub const USIZE: Field = f(
    "size_t",
    "usize",
    "(size_t)(B % 1000 + 1000)",
    "(B % 1000 + 1000) as usize",
);
pub const ISIZE: Field = f(
    "ptrdiff_t",
    "isize",
    "(ptrdiff_t)(B * 3)",
    "(B * 3) as isize",
);

/// The shapes: each struct's fields, in order (nested structs: c_source's `NW`).
pub fn shapes() -> Vec<Vec<&'static Field>> {
    vec![
        vec![&F64, &F64],                   // SSE, SSE
        vec![&I64, &F64],                   // INTEGER, SSE
        vec![&F64, &I64],                   // SSE, INTEGER
        vec![&F32, &F32],                   // one SSE eightbyte
        vec![&F32, &F32, &F32],             // SSE, SSE (12 bytes)
        vec![&F32, &F32, &F32, &F32],       // SSE, SSE
        vec![&U8, &I32],                    // one INTEGER eightbyte
        vec![&I8, &I16, &I32, &I64],        // INTEGER, INTEGER, padding inside
        vec![&I64, &I64, &I64],             // MEMORY (24 bytes)
        vec![&BOOL, &F32],                  // INTEGER: a bool shares it
        vec![&F64, &F64, &F64],             // MEMORY of floats
        vec![&U8],                          // one byte
        vec![&I32, &F32],                   // INTEGER: an integer shares it
        vec![&I16, &U16, &I16],             // six bytes
        vec![&PTR, &U64],                   // a pointer: INTEGER
        vec![&U32, &F64, &U8],              // INTEGER, SSE, INTEGER: 24 bytes, MEMORY
        vec![&I32, &I32, &I32, &I32, &I32], // MEMORY of 20 bytes: no whole eightbytes
        vec![&U8; 17],                      // MEMORY of 17 bytes
        vec![&F32],                         // four bytes, SSE
        vec![&I32],                         // four bytes, INTEGER
        vec![&U8, &U8, &U8],                // three bytes: by reference on Win64
        vec![&F64, &F64, &F64, &F64],       // an HFA of four on arm64, MEMORY on System V
        vec![&F32, &F64],                   // mixed floats: no HFA
        vec![&PTR, &U32],                   // 8 bytes on wasm32, 16 in Velt there
        vec![&U8, &USIZE, &I16, &ISIZE],    // words at other offsets on wasm32
        vec![&PTR],                         // one pointer: as it is on wasm32
        vec![&I64],                         // one scalar of each other kind: as it is on wasm32
        vec![&F64],
        vec![&BOOL],
        vec![&I16],
        vec![&USIZE],
        vec![&ISIZE],
    ]
}

/// Struct shape `i` of `fields` in C: its typedef and, in `h` and `c`, `mk{i}` (a value made
/// from a seed), `chk{i}` (1 if a value is the seed's, else minus the first field that differs)
/// and `echo{i}` (the value it is given).
pub fn c_shape(h: &mut String, c: &mut String, i: usize, fields: &[&Field]) {
    let _ = write!(h, "typedef struct S{i} {{");
    for (j, fd) in fields.iter().enumerate() {
        let _ = write!(h, " {} f{j};", fd.c);
    }
    let _ = writeln!(h, " }} S{i};");
    let _ = writeln!(
        h,
        "S{i} mk{i}(int64_t seed);\nint64_t chk{i}(S{i} v, int64_t seed);\nS{i} echo{i}(S{i} v);"
    );
    let _ = writeln!(c, "S{i} mk{i}(int64_t seed) {{\n  S{i} v;");
    for (j, fd) in fields.iter().enumerate() {
        let value = fd
            .c_value
            .replace('B', &format!("(seed * 1000 + {j} * 10 + {i})"));
        let _ = writeln!(c, "  v.f{j} = {value};");
    }
    let _ = writeln!(
        c,
        "  return v;\n}}\nint64_t chk{i}(S{i} v, int64_t seed) {{\n  S{i} w = mk{i}(seed);"
    );
    for j in 0..fields.len() {
        let _ = writeln!(c, "  if (v.f{j} != w.f{j}) return -{};", j + 1);
    }
    let _ = writeln!(c, "  return 1;\n}}\nS{i} echo{i}(S{i} v) {{ return v; }}\n");
}

/// Struct shape `i` of `fields` in Velt, appended to `v`: the `declare c struct S{i}`, the C
/// functions of [`c_shape`] (of library `lib`, their symbols `prefix` and their names), `make{i}`
/// (the seed's value) and `shape{i}` (Velt to C, C to Velt and both, as a line).
pub fn velt_shape(v: &mut String, i: usize, fields: &[&Field], lib: &str, prefix: &str) {
    let _ = write!(v, "export declare c struct S{i} {{");
    for (j, fd) in fields.iter().enumerate() {
        let _ = write!(v, " f{j}: {};", fd.velt);
    }
    let _ = writeln!(v, " }}");
    let _ = writeln!(v, "declare c(\"{lib}\") function {prefix}mk{i}(seed: i64): S{i};\ndeclare c(\"{lib}\") function {prefix}chk{i}(v: S{i}, seed: i64): i64;\ndeclare c(\"{lib}\") function {prefix}echo{i}(v: S{i}): S{i};");
    let _ = writeln!(v, "function make{i}(seed: i64): S{i} {{\n  return {{");
    for (j, fd) in fields.iter().enumerate() {
        let value = fd
            .velt_value
            .replace('B', &format!("(seed * 1000 + {j} * 10 + {i})"));
        let _ = writeln!(v, "    f{j}: {value},");
    }
    let _ = writeln!(v, "  }};\n}}");
    // Velt to C (`chk`), C to Velt (`mk`), and both (`echo`).
    let _ = writeln!(v, "function shape{i}(seed: i64): string {{\n  const want = make{i}(seed);\n  // SAFETY: the C functions take and return the struct by value, nothing else.\n  const [sent, got, back] = unsafe {{ [{prefix}chk{i}(want, seed), {prefix}mk{i}(seed), {prefix}echo{i}(want)] }};\n  return `S{i}: sent ${{sent}}, received ${{got === want}}, echoed ${{back === want}}`;\n}}\n");
}

/// The package `abi` in `dir` with C sources `h` and `c` and the Velt module `lib`, and the app
/// depending on it whose main module is `main`: the app's directory.
pub fn package(dir: &Path, (h, c): (&str, &str), lib: &str, main: &str) -> PathBuf {
    let pkg = dir.join("abi");
    std::fs::create_dir_all(pkg.join("src")).unwrap();
    std::fs::create_dir_all(pkg.join("native")).unwrap();
    std::fs::write(
        pkg.join("package.velt"),
        "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = { name: \"abi\", version: \"0.1.0\", native: { c: { abi: { sources: [\"native/abi.c\"], headers: [\"native/abi.h\"] } } } };\n",
    )
    .unwrap();
    std::fs::write(pkg.join("native/abi.h"), h).unwrap();
    std::fs::write(pkg.join("native/abi.c"), c).unwrap();
    std::fs::write(pkg.join("src/lib.velt"), lib).unwrap();
    let app = dir.join("app");
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::write(
        app.join("package.velt"),
        "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = {\n  name: \"app\",\n  version: \"0.1.0\",\n  allowNative: [\"abi\"],\n  dependencies: { abi: { path: \"../abi\" } },\n};\n",
    )
    .unwrap();
    std::fs::write(app.join("src/main.velt"), main).unwrap();
    app
}

pub fn velt(dir: &Path, home: &Path, args: &[&str]) -> Output {
    crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .current_dir(dir)
        .env("NO_COLOR", "1")
        .env("VELT_HOME", home)
        .env("VELT_REGISTRY", home.join("registry"))
        .output()
        .unwrap()
}

/// `velt run` with `args`, or with `VELT_ABI_TARGET` set, the same program built for that target
/// and run with `VELT_ABI_RUNNER`.
// Not every test sharing this module runs programs on every host (c_struct_export.rs on Unix).
#[allow(dead_code)]
pub fn run(app: &Path, home: &Path, args: &[&str]) -> Output {
    let Some(target) = std::env::var("VELT_ABI_TARGET")
        .ok()
        .filter(|t| !t.is_empty())
    else {
        return velt(app, home, args);
    };
    let exe = app.join(match target.contains("windows") {
        true => "abi-test.exe",
        false => "abi-test",
    });
    let mut build = vec!["build", "--target", &target, "-o"];
    let out = exe.to_string_lossy().into_owned();
    build.push(&out);
    build.extend(args.iter().filter(|&&a| a == "--release"));
    let o = velt(app, home, &build);
    if !o.status.success() {
        return o;
    }
    let runner = std::env::var("VELT_ABI_RUNNER").unwrap_or_default();
    let mut words = runner.split_whitespace();
    let mut cmd = match words.next() {
        Some(r) => {
            let mut c = crate::no_window::command(r);
            c.args(words).arg(&exe);
            c
        }
        None => crate::no_window::command(&exe),
    };
    cmd.current_dir(app).env("NO_COLOR", "1").output().unwrap()
}

/// Can this host run what `velt run` builds and the test compares: is its C convention for
/// structs by value lowered, or is another target's named?
// Not every test sharing this module runs programs on every host (c_struct_export.rs on Unix).
#[allow(dead_code)]
pub fn runs_here() -> bool {
    let native = cfg!(any(
        all(target_arch = "x86_64", any(unix, windows)),
        all(
            target_arch = "aarch64",
            any(target_os = "linux", target_os = "macos", windows)
        )
    ));
    native || std::env::var("VELT_ABI_TARGET").is_ok_and(|t| !t.is_empty())
}

pub fn home(dir: &Path) -> PathBuf {
    let home = dir.join("home");
    let shared = std::env::temp_dir().join("velt-test-c-sources-zig-cache");
    std::fs::create_dir_all(&shared).unwrap();
    let cache = home.join("cache").join("zig");
    std::fs::create_dir_all(&cache).unwrap();
    #[cfg(unix)]
    let _ = std::os::unix::fs::symlink(&shared, cache.join("build-cache"));
    #[cfg(not(unix))]
    let _ = shared;
    home
}

/// The types in `s` (attributes and names skipped), each as the registers it takes: an array or
/// a `{ … }` of words expanded, an integer of any width `int`.
pub fn types(s: &str) -> Vec<Vec<String>> {
    let one = |t: &str| match t {
        t if t.starts_with('i') && t[1..].parse::<u32>().is_ok() => "int".to_string(),
        t => t.to_string(),
    };
    let mut out = vec![];
    let mut rest = s.trim();
    while !rest.is_empty() {
        let (tok, tail) = match rest.as_bytes()[0] {
            b'[' | b'{' | b'(' => {
                // To the matching close, past nested ones (`[2 x [4 x i8]]`).
                let mut depth = 0;
                let end = (rest.char_indices())
                    .find(|&(_, ch)| {
                        match ch {
                            '[' | '{' | '(' => depth += 1,
                            ']' | '}' | ')' => depth -= 1,
                            _ => {}
                        }
                        depth == 0
                    })
                    .map_or(rest.len(), |(e, _)| e + 1);
                (&rest[..end], &rest[end..])
            }
            _ => {
                let end = rest.find([' ', '(']).unwrap_or(rest.len());
                let end = end.max(1);
                (&rest[..end], &rest[end..])
            }
        };
        rest = tail.trim_start();
        if let Some(inner) = tok.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
            let (n, t) = inner.split_once(" x ").unwrap_or(("1", inner));
            out.push(vec![one(t.trim()); n.trim().parse().unwrap_or(1)]);
        } else if let Some(inner) = tok.strip_prefix('{').and_then(|t| t.strip_suffix('}')) {
            out.push(inner.split(',').map(|t| one(t.trim())).collect());
        } else if tok.starts_with('(') || tok.starts_with('%') && !tok.starts_with("%struct.") {
            // An attribute's arguments, or a parameter's name.
        } else if ["ptr", "float", "double", "void"].contains(&tok)
            || tok.starts_with("%struct.")
            || one(tok) == "int"
        {
            out.push(vec![one(tok)]);
        }
    }
    out
}

/// `s` split at its top-level commas.
pub fn split_top(s: &str) -> Vec<String> {
    let (mut out, mut depth, mut cur) = (vec![], 0, String::new());
    for ch in s.chars() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                out.push(std::mem::take(&mut cur));
                continue;
            }
            _ => {}
        }
        cur.push(ch);
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out
}

/// On wasm32 (`wasm32-wasip1` under wasmtime, `wasm32-unknown-unknown` in the JS glue under
/// node, debug and release builds), what `probe`'s function `f` prints, compared with
/// `expected`: `probe` is the module `velt/probe` of a copy of std (on WebAssembly only std
/// calls C), whose C functions are named as the runtime's (`velt_rt_abi_*`, which the JS host
/// links from std); `h` and `c` are the C side, compiled for the target by zig's clang with
/// each of `names` renamed so, and linked into the module through `VELT_LINKER`, a script
/// running the Rust toolchain's lld with it. Without wasmtime or node a flavor is skipped, but
/// with `VELT_ABI_WASM=1` (ci.yml's c-headers job) that fails. `name`: the work directory.
#[cfg(unix)]
// Not every test sharing this module runs on wasm32.
#[allow(dead_code)]
pub fn run_wasm(
    name: &str,
    zig: &Path,
    (probe, f): (&str, &str),
    (h, c): (&str, &str),
    names: &[String],
    expected: &str,
) {
    if std::env::var("VELT_ABI_TARGET").is_ok_and(|t| !t.is_empty()) {
        return;
    }
    let root = crate::wasm_tools::root();
    let on = std::env::var("VELT_ABI_WASM").is_ok_and(|v| v == "1");
    let work = crate::work_dir::work_dir(&root, name).join(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&work);
    let std = crate::std_copy::with_probe(&work, probe);
    let renames: String = (names.iter())
        .map(|n| format!("#define {n} velt_rt_abi_{n}\n"))
        .collect();
    std::fs::write(work.join("abi.h"), format!("{renames}{h}")).unwrap();
    std::fs::write(work.join("abi.c"), c).unwrap();
    let app = work.join("app");
    std::fs::create_dir_all(app.join("src")).unwrap();
    let main = format!("import {{ {f} }} from \"velt/probe\";\n\nfunction main() {{\n  for (const line of {f}()) {{\n    console.log(line);\n  }}\n}}\n");
    std::fs::write(app.join("src/main.velt"), main).unwrap();
    let lld = rust_lld(&root);
    for (target, runner, zig_target) in [
        ("wasm32-wasip1", "wasmtime", "wasm32-wasi"),
        ("wasm32-unknown-unknown", "node", "wasm32-freestanding"),
    ] {
        if let Some(missing) = crate::wasm_tools::missing_tools(target, runner) {
            assert!(!on, "VELT_ABI_WASM=1, but {missing} is not available");
            eprintln!("skipped {target}: {missing} is not available");
            continue;
        }
        crate::wasm_tools::build_runtime(&root, target);
        let obj = work.join(format!("abi-{zig_target}.o"));
        let o = crate::no_window::command(zig)
            .args(["cc", "-target", zig_target, "-O1", "-c", "-o"])
            .arg(&obj)
            .arg(work.join("abi.c"))
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let linker = work.join(format!("link-{zig_target}.sh"));
        let script = format!(
            "#!/bin/sh\nexec '{}' -flavor wasm '{}' \"$@\"\n",
            lld.display(),
            obj.display()
        );
        std::fs::write(&linker, script).unwrap();
        let mut perms = std::fs::metadata(&linker).unwrap().permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut perms, 0o755);
        std::fs::set_permissions(&linker, perms).unwrap();
        for release in [false, true] {
            let mut cmd = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
            cmd.args(["run", "--target", target]);
            if release {
                cmd.arg("--release");
            }
            let o = cmd
                .arg("src/main.velt")
                .current_dir(&app)
                .env("NO_COLOR", "1")
                .env("VELT_STD", &std)
                .env("VELT_LINKER", &linker)
                .output()
                .unwrap();
            let out = String::from_utf8_lossy(&o.stdout);
            let err = String::from_utf8_lossy(&o.stderr);
            assert!(
                o.status.success(),
                "{target} release={release}:\n{out}{err}"
            );
            assert_eq!(out, expected, "{target} release={release}:\n{err}");
        }
    }
    let _ = std::fs::remove_dir_all(&work);
}

/// The lld of the Rust toolchain `root` builds with, which links wasm (velt_link's choice when
/// there is no bundled one).
#[cfg(unix)]
fn rust_lld(root: &Path) -> PathBuf {
    let rustc = |arg: &str| {
        let o = crate::no_window::command("rustc")
            .arg(arg)
            .current_dir(root)
            .output()
            .unwrap();
        String::from_utf8_lossy(&o.stdout).into_owned()
    };
    let vv = rustc("-vV");
    let host = vv.lines().find_map(|l| l.strip_prefix("host: ")).unwrap();
    let sysroot = rustc("--print=sysroot");
    Path::new(sysroot.trim()).join(format!("lib/rustlib/{}/bin/rust-lld", host.trim()))
}

/// The C functions of the test's library (named with a prefix of `lib`) in LLVM IR `ir` (lines
/// starting with `kw`), each with
/// its result's and parameters' registers: `int`, `float`, `double`, `ptr`, `sret`, or `hfa` for a
/// result of floats only.
// Not every test sharing this module compares signatures.
#[allow(dead_code)]
pub fn signatures(
    ir: &str,
    kw: &str,
    lib: &[&str],
) -> std::collections::BTreeMap<String, (Vec<String>, Vec<String>)> {
    (grouped_signatures(ir, kw, lib).into_iter())
        .map(|(name, (ret, ps))| (name, (ret, ps.concat())))
        .collect()
}

/// As [`signatures`], with each parameter's registers apart.
// Not every test sharing this module compares signatures.
#[allow(dead_code)]
pub fn grouped_signatures(
    ir: &str,
    kw: &str,
    lib: &[&str],
) -> std::collections::BTreeMap<String, (Vec<String>, Vec<Vec<String>>)> {
    let mut out = std::collections::BTreeMap::new();
    for line in ir.lines().filter(|l| l.starts_with(kw)) {
        let Some(at) = line.find('@') else { continue };
        let rest = &line[at + 1..];
        let Some(open) = rest.find('(') else { continue };
        let name = rest[..open].trim_matches('"').to_string();
        if !lib.iter().any(|p| name.starts_with(p)) {
            continue;
        }
        let params = &rest[open + 1..rest.rfind(')').unwrap_or(rest.len())];
        let ret = types(&line[kw.len()..at]).pop().unwrap_or_default();
        let ret = match ret.as_slice() {
            w if !w.is_empty() && w.iter().all(|t| t == "float" || t == "double") => {
                vec!["hfa".to_string()]
            }
            [s] if s.starts_with("%struct.") => vec!["hfa".to_string()],
            _ => ret,
        };
        let ps = split_top(params)
            .into_iter()
            .map(|p| match (p.contains("sret"), p.contains("byval")) {
                (true, _) => vec!["sret".to_string()],
                (_, true) => vec!["byval".to_string()],
                _ => types(&p).into_iter().next().unwrap_or_default(),
            })
            .collect();
        out.insert(name, (ret, ps));
    }
    out
}
