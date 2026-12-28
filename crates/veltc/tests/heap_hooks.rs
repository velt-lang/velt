//! The allocator of native builds (#2196): std's hooks over mimalloc (std/lang/hooks/heap.velt),
//! which `velt_opt`'s `heap_calls` calls in place of the runtime's allocator. The hooks are
//! std-only, so a golden can't call them: std is copied with a probe module added that exports
//! them, and `velt` uses it through `$VELT_STD` (as str_data_once.rs does).
//!
//! What the goldens can't reach is checked here: a size of 0, alignments past 8, growing and
//! shrinking with the contents kept, a reallocation past the array length limit and one larger
//! than memory, each stop with the runtime's message. And which builds call the hooks: native and
//! WebAssembly builds, debug and release, whatever variables they are built with. A debug
//! `velt`'s builds take the checking variant (heap_check.rs tests its checks and counts). The
//! probes never run with `VELT_DEBUG_ALLOC` or `VELT_RC_STATS` set.

use std::path::Path;
use std::process::Output;

mod no_window;
#[allow(dead_code)] // its in-process `release_ir` and `values`: the IR here comes from `velt`
mod optimized_ir;
mod rc_stats;
mod test_dir;
#[allow(dead_code)]
mod wasm_tools;

const PROBE: &str = r#"
import { addressLoad, addressStore } from "velt/lang/intrinsics";
import { heapAlloc, heapAllocZeroed, heapFree, heapRealloc } from "velt/lang/hooks/heap";
import { catchVeltPanic } from "velt/task/unwind";

/** `f` under `catchVeltPanic`: the panic's message, or null. */
export function caught(f: () => void): string | null {
  return catchVeltPanic(f);
}

/**
 * The last block `alloc` or `realloc` made, published: the hooks' calls carry `allockind`, so
 * LLVM deletes an allocation whose block nothing uses, out-of-memory check and all (as Rust's
 * `__rust_alloc`); a test of that check keeps the block.
 */
const LAST = new Atomic<u64>(0);

export function alloc(size: u64, align: u64): u64 {
  const p = heapAlloc(size, align);
  LAST.store(p, "relaxed");
  return p;
}

export function realloc(p: u64, old: u64, align: u64, size: u64): u64 {
  const q = heapRealloc(p, old, align, size);
  LAST.store(q, "relaxed");
  return q;
}

/** The last block `alloc` or `realloc` made. */
export function last(): u64 {
  return LAST.load("relaxed");
}

export function free(p: u64, size: u64, align: u64): void {
  heapFree(p, size, align);
}

export function allocZeroed(size: u64, align: u64): u64 {
  return heapAllocZeroed(size, align);
}

/** Whether the `n` words from `p` are 0. */
export function zeroed(p: u64, n: u64): boolean {
  for (let i: u64 = 0; i < n; i++) {
    // SAFETY: `p` holds at least `n` words.
    if (unsafe { addressLoad<u64>((p + i * 8) as usize) } != 0) {
      return false;
    }
  }
  return true;
}

/** Writes `n` words `i * 3 + 1` from `p`. */
export function fill(p: u64, n: u64): void {
  for (let i: u64 = 0; i < n; i++) {
    // SAFETY: `p` holds at least `n` words.
    unsafe {
      addressStore<u64>((p + i * 8) as usize, i * 3 + 1);
    }
  }
}

/** Whether the `n` words from `p` are what `fill` wrote. */
export function filled(p: u64, n: u64): boolean {
  for (let i: u64 = 0; i < n; i++) {
    // SAFETY: as in `fill`.
    if (unsafe { addressLoad<u64>((p + i * 8) as usize) } != i * 3 + 1) {
      return false;
    }
  }
  return true;
}
"#;

const MAIN: &str = r#"
import { alloc, fill, filled, free, realloc } from "velt/zz_probe";

function main() {
  // A size of 0 takes no memory: its alignment comes back, and its free does nothing.
  console.log(alloc(0, 8), alloc(0, 1), alloc(0, 64));
  free(8, 0, 8);
  // Not even a live block's: it stays, with its contents, and the next allocation is another.
  const kept = alloc(24, 8);
  fill(kept, 3);
  free(kept, 0, 8);
  const next = alloc(24, 8);
  console.log(next != kept, filled(kept, 3));
  // `kept` stays (freeing it here would free it twice if the free of size 0 had taken it).
  free(next, 24, 8);
  // Distinct blocks, aligned as asked.
  const aligns: u64[] = [1, 8, 16, 64, 4096];
  for (const align of aligns) {
    const a = alloc(24, align);
    const b = alloc(24, align);
    fill(a, 3);
    fill(b, 3);
    console.log(align, a != b, a % align, b % align, filled(a, 3) && filled(b, 3));
    free(a, 24, align);
    free(b, 24, align);
  }
  // Growing and shrinking keep the contents.
  const big: u64[] = [8, 64];
  for (const align of big) {
    let p = alloc(16, align);
    fill(p, 2);
    p = realloc(p, 16, align, 1048576);
    const grown = filled(p, 2) && p % align == 0;
    fill(p, 131072);
    p = realloc(p, 1048576, align, 32);
    console.log(align, grown, filled(p, 4), p % align);
    free(p, 32, align);
  }
  // An over-aligned block keeps its alignment through every growth, moved or not (a small
  // block allocated after each one keeps it from growing in place every time).
  let misaligned = 0;
  let r = alloc(24, 64);
  let size: u64 = 24;
  const blockers: u64[] = [];
  for (let i: u64 = 0; i < 40; i++) {
    const next = size + 40 + i * 24;
    r = realloc(r, size, 64, next);
    if (r % 64 != 0) {
      misaligned++;
    }
    size = next;
    blockers.push(alloc(24, 8));
  }
  free(r, size, 64);
  for (const b of blockers) {
    free(b, 24, 8);
  }
  console.log("misaligned", misaligned);
  // An empty block is allocated, and a size of 0 frees.
  const q = realloc(8, 0, 8, 40);
  fill(q, 5);
  console.log(q != 8, filled(q, 5), realloc(q, 40, 8, 0), realloc(16, 0, 16, 0));
}
"#;

const EXPECTED: &str = "\
8 1 64
true true
1 true 0 0 true
8 true 0 0 true
16 true 0 0 true
64 true 0 0 true
4096 true 0 0 true
8 true true 0
64 true true 0
misaligned 0
true true 8 16
";

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_tree(&path, &to.join(entry.file_name()));
        } else {
            std::fs::copy(&path, to.join(entry.file_name())).unwrap();
        }
    }
}

/// std with the probe, in `dir`.
/// The repository's std, or `$VELT_STD` when set (a mutated copy, to see these tests fail), copied
/// into `dir` with the probe module added.
fn probe_std(dir: &test_dir::TestDir) {
    let std = dir.path().join("std");
    let from = std::env::var_os("VELT_STD").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
        std::path::PathBuf::from,
    );
    copy_tree(&from, &std);
    std::fs::create_dir_all(std.join("zz_probe")).unwrap();
    std::fs::write(std.join("zz_probe/index.velt"), PROBE).unwrap();
}

/// `velt <args>` over `main` (written as `name`.velt) with the probe std, without the variables
/// that keep the runtime's allocator in a release build, and with the hooks on whichever runtime
/// is linked.
fn velt(dir: &test_dir::TestDir, name: &str, main: &str, args: &[&str]) -> Output {
    let file = format!("{name}.velt");
    std::fs::write(dir.path().join(&file), main).unwrap();
    no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .arg(&file)
        .env("VELT_STD", dir.path().join("std"))
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_RC_STATS")
        .env_remove("VELT_DEBUG_ALLOC")
        .current_dir(dir.path())
        .output()
        .unwrap()
}

fn text(what: &str, o: &Output) -> String {
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "{what}: {out}\n{err}");
    out
}

#[test]
fn the_hooks_allocate_grow_and_free() {
    let dir = test_dir::TestDir::new();
    probe_std(&dir);
    let out = velt(&dir, "main", MAIN, &["run", "--release"]);
    assert_eq!(text("run", &out), EXPECTED);
}

/// `main` built for release stops with exit code 101 and `message` on stderr.
/// `body` between two lines of output stops the program with `message`. The line after it prints
/// the last block the probe made, so the block is used. Only a direct `heapRealloc` needs that: a
/// `realloc` whose result nothing uses is deleted with its out-of-memory check, while an `alloc`
/// of more than 1 MiB is out of line and stays (std/lang/hooks/heap.velt `allocLarge`). Generated
/// code grows arrays through the realloc wrapper, which returns the block.
fn stops(dir: &test_dir::TestDir, name: &str, body: &str, message: &str) {
    stops_with(dir, name, &["run", "--release"], body, message);
}

/// [`stops`], built with `velt <args>`.
fn stops_with(dir: &test_dir::TestDir, name: &str, args: &[&str], body: &str, message: &str) {
    let main = format!(
        "import {{ alloc, caught, free, last, realloc }} from \"velt/zz_probe\";\n\
         function main() {{\n  console.log(\"before\");\n  {body}\n  console.log(\"after\", last());\n}}\n"
    );
    let out = velt(dir, name, &main, args);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(101), "{name}: {stdout}\n{stderr}");
    assert_eq!(stdout, "before\n", "{name}: {stderr}");
    // Both stop as the runtime's allocator does: the message alone on its line, no location (a
    // panic would add ` at <file>:<line>:<col>`).
    let line = format!("panic: {message}\n");
    assert!(
        stderr.replace("\r\n", "\n").contains(&line),
        "{name}: {stderr}"
    );
}

#[test]
fn past_the_limit_or_memory_the_program_stops_with_the_runtimes_messages() {
    let dir = test_dir::TestDir::new();
    probe_std(&dir);
    let limit = "RangeError: Invalid array length: an array holds at most 2^52 - 1 elements, and \
                 its elements at most 2^52 - 1 bytes";
    // Past the length limit: a block that grows, and an empty one.
    let body = "const p = alloc(16, 8);\n  realloc(p, 16, 8, 4503599627370496);\n  free(p, 16, 8);";
    stops(&dir, "grow_past_limit", body, limit);
    let body = "realloc(8, 0, 8, 9223372036854775808);";
    stops(&dir, "empty_past_limit", body, limit);
    // Not a panic: a `catchVeltPanic` running doesn't catch either stop.
    let body = "caught(() => {\n    realloc(8, 0, 8, 4503599627370496);\n  });";
    stops(&dir, "caught_past_limit", body, limit);
    let body = "caught(() => {\n    alloc(4503599627370495, 8);\n  });";
    stops(
        &dir,
        "caught_past_memory",
        body,
        "memory allocation of 4503599627370495 bytes failed",
    );
    // Within the limit, larger than memory, plain and aligned.
    let body = "const p = alloc(16, 8);\n  realloc(p, 16, 8, 4503599627370495);\n  free(p, 16, 8);";
    stops(
        &dir,
        "grow_past_memory",
        body,
        "memory allocation of 4503599627370495 bytes failed",
    );
    let body =
        "const p = alloc(64, 64);\n  realloc(p, 64, 64, 4503599627370432);\n  free(p, 64, 64);";
    stops(
        &dir,
        "grow_aligned_past_memory",
        body,
        "memory allocation of 4503599627370432 bytes failed",
    );
    let body = "free(alloc(1152921504606846976, 64), 1152921504606846976, 64);";
    stops(
        &dir,
        "aligned_past_memory",
        body,
        "memory allocation of 1152921504606846976 bytes failed",
    );
}

/// Whether wasm32-wasip1 programs can be built and run here; builds its runtime if so.
fn wasi_ready() -> bool {
    if let Some(missing) = wasm_tools::missing_tools("wasm32-wasip1", "wasmtime") {
        eprintln!("skipped: {missing} is not available");
        return false;
    }
    wasm_tools::build_runtime(&wasm_tools::root(), "wasm32-wasip1");
    true
}

/// Under WASI the hooks call wasi-libc's `malloc` (std/lang/hooks/heap_wasm.velt), in debug
/// builds too: the same blocks, alignments and contents as mimalloc's. An alignment past 8 takes
/// `aligned_alloc`, and its growth moves the bytes itself (`realloc` keeps only 8).
#[test]
fn the_hooks_allocate_grow_and_free_under_wasi() {
    if !wasi_ready() {
        return;
    }
    let dir = test_dir::TestDir::new();
    probe_std(&dir);
    for release in [false, true] {
        let mut args = vec!["run", "--target", "wasm32-wasip1"];
        if release {
            args.push("--release");
        }
        let out = velt(&dir, "main", MAIN, &args);
        assert_eq!(text("run", &out), EXPECTED, "release: {release}");
    }
}

/// On a JS host (under Node) the hooks call the same `malloc`, which the module links from
/// wasi-libc, and a size past wasm32's blocks stops the program as under WASI.
#[test]
fn the_hooks_allocate_grow_and_free_on_a_js_host() {
    let target = "wasm32-unknown-unknown";
    if let Some(missing) = wasm_tools::missing_tools(target, "node") {
        eprintln!("skipped: {missing} is not available");
        return;
    }
    wasm_tools::build_runtime(&wasm_tools::root(), target);
    let dir = test_dir::TestDir::new();
    probe_std(&dir);
    for mode in [&[][..], &["--release"][..]] {
        let args = [&["run", "--target", target][..], mode].concat();
        let out = velt(&dir, "main", MAIN, &args);
        assert_eq!(text("run", &out), EXPECTED, "{mode:?}");
        let body = "caught(() => {\n    alloc(4294967304, 8);\n  });";
        let message = "memory allocation of 4294967304 bytes failed";
        stops_with(&dir, "js_alloc", &args, body, message);
    }
}

/// wasm32's blocks hold at most 2^31 - 1 bytes: a 64-bit size past that stops the program as
/// the runtime's allocator does, instead of asking `malloc` for its low 32 bits (2^32 + 8 bytes
/// would be an 8-byte block).
#[test]
fn past_wasm32_s_blocks_the_program_stops_with_the_runtimes_message_under_wasi() {
    if !wasi_ready() {
        return;
    }
    let dir = test_dir::TestDir::new();
    probe_std(&dir);
    let args = ["run", "--release", "--target", "wasm32-wasip1"];
    let failed = |n: &str| format!("memory allocation of {n} bytes failed");
    let body = "caught(() => {\n    alloc(4294967304, 8);\n  });";
    stops_with(&dir, "wasi_alloc", &args, body, &failed("4294967304"));
    let body = "free(alloc(4294967360, 64), 4294967360, 64);";
    stops_with(&dir, "wasi_aligned", &args, body, &failed("4294967360"));
    let body = "const p = alloc(16, 8);\n  realloc(p, 16, 8, 4294967312);\n  free(p, 16, 8);";
    stops_with(&dir, "wasi_grow", &args, body, &failed("4294967312"));
    let body = "const p = alloc(64, 64);\n  realloc(p, 64, 64, 4294967360);\n  free(p, 64, 64);";
    stops_with(
        &dir,
        "wasi_grow_aligned",
        &args,
        body,
        &failed("4294967360"),
    );
    let limit = "RangeError: Invalid array length: an array holds at most 2^52 - 1 elements, and \
                 its elements at most 2^52 - 1 bytes";
    let body = "realloc(8, 0, 8, 9223372036854775808);";
    stops_with(&dir, "wasi_past_limit", &args, body, limit);
}

/// The linear memory a wasm32-wasip1 program gets in [`frees_under_wasi`]: 256 MiB, so a block
/// left unfreed on every turn runs out of it within a few turns, quickly and on a small machine.
const WASI_MEMORY: &str = "max-memory-size=268435456";

/// `main` (as `name`.velt) built for wasm32-wasip1 with the probe std, debug or `--release`, and
/// run under wasmtime with [`WASI_MEMORY`].
fn run_wasi_limited(dir: &test_dir::TestDir, name: &str, main: &str, release: bool) -> Output {
    let file = format!("{name}.velt");
    let module = format!("{name}-{release}.wasm");
    std::fs::write(dir.path().join(&file), main).unwrap();
    let mut build = no_window::command(env!("CARGO_BIN_EXE_velt"));
    build.args(["build", "--target", "wasm32-wasip1", "-o", &module]);
    if release {
        build.arg("--release");
    }
    let built = build
        .arg(&file)
        .env("VELT_STD", dir.path().join("std"))
        .env("VELT_BUILD_CACHE", "off")
        .current_dir(dir.path())
        .output()
        .unwrap();
    text("build", &built);
    no_window::command("wasmtime")
        .args(["run", "-W", WASI_MEMORY])
        .arg(dir.path().join(&module))
        .current_dir(dir.path())
        .output()
        .unwrap()
}

/// Arrays grown and dropped: 100 of 8 MiB each, far more than the program's memory.
const ARRAYS: &str = "function main() {\n  let total = 0;\n  for (let i = 0; i < 100; i++) {\n    \
    const a: number[] = [];\n    for (let j = 0; j < 1000000; j++) {\n      a.push(j);\n    }\n    \
    total += a.length;\n  }\n  console.log(total);\n}\n";

/// A 64-aligned block grown from 64 bytes to 16 MiB and freed, 40 times (the old block of each
/// growth is freed by the hook itself, past `realloc`'s alignment), and zeroed 64-aligned blocks
/// in the place of filled ones just freed.
const ALIGNED: &str = r#"
import { alloc, allocZeroed, fill, filled, free, realloc, zeroed } from "velt/zz_probe";

function main() {
  let grown = true;
  for (let i = 0; i < 40; i++) {
    let size: u64 = 64;
    let p = alloc(size, 64);
    fill(p, 8);
    while (size < 16777216) {
      p = realloc(p, size, 64, size * 2);
      size = size * 2;
    }
    grown = grown && filled(p, 8) && p % 64 == 0;
    free(p, size, 64);
  }
  let clean = true;
  const sizes: u64[] = [4096, 65536, 1048576, 2097152];
  for (const size of sizes) {
    const p = alloc(size, 64);
    fill(p, size / 8);
    free(p, size, 64);
    const q = allocZeroed(size, 64);
    clean = clean && zeroed(q, size / 8) && q % 64 == 0;
    free(q, size, 64);
  }
  console.log(grown, clean);
}
"#;

/// Under WASI every block freed goes back to wasi-libc: a program that drops far more than its
/// memory holds runs to its end, debug and `--release`, through generated code's frees and array
/// growth and through an over-aligned block's growth, which frees the old block itself. A
/// zeroed over-aligned block is zero where a filled block was just freed.
#[test]
fn frees_under_wasi() {
    if !wasi_ready() {
        return;
    }
    let dir = test_dir::TestDir::new();
    probe_std(&dir);
    for release in [false, true] {
        let out = run_wasi_limited(&dir, "arrays", ARRAYS, release);
        assert_eq!(text("arrays", &out), "100000000\n", "release: {release}");
        let out = run_wasi_limited(&dir, "aligned", ALIGNED, release);
        assert_eq!(text("aligned", &out), "true true\n", "release: {release}");
    }
}

/// What the VIR of `points.velt` calls: the runtime's allocator, or std's hooks in its place.
#[derive(Debug, PartialEq)]
struct Calls {
    /// `velt_heap_alloc` and `velt_heap_realloc`, each.
    runtime: (bool, bool),
    /// std's `heapAlloc`.
    hooks: bool,
    /// velt_opt's wrappers of the hooks, for the run-time size and the growth, each.
    wrappers: (bool, bool),
}

/// std's hooks throughout: the constant sizes directly, the rest through the wrappers.
const HOOKS: Calls = Calls {
    runtime: (false, false),
    hooks: true,
    wrappers: (true, true),
};

/// A program that allocates a constant size (`Point`), a run-time size (`xs`) and grows an
/// array (`push`).
const POINTS: &str = "class Point {\n  constructor(public x: number, public y: number) {}\n}\n\
    function main() {\n  const ps: Point[] = [];\n  for (let i = 0; i < 3; i++) {\n    \
    ps.push(new Point(i, i));\n  }\n  const xs = new Array<number>(ps.length + 5).fill(1);\n  \
    console.log(ps.length, xs.length);\n}\n";

/// `velt build --emit <emit>` of `points.velt` with `args` (and `env` set).
fn emit(dir: &test_dir::TestDir, emit: &str, args: &[&str], env: &[(&str, &str)]) -> String {
    std::fs::write(dir.path().join("points.velt"), POINTS).unwrap();
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["build", "--emit", emit])
        .args(args)
        .arg("points.velt")
        .env("VELT_STD", dir.path().join("std"))
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_RC_STATS")
        .env_remove("VELT_DEBUG_ALLOC")
        .current_dir(dir.path());
    for (k, v) in env {
        cmd.env(k, v);
    }
    text(emit, &cmd.output().unwrap())
}

/// What the VIR of `points.velt` built with `args` (and `env` set) calls.
fn calls(dir: &test_dir::TestDir, args: &[&str], env: &[(&str, &str)]) -> Calls {
    let vir = emit(dir, "vir", args, env);
    let called = |name: &str| vir.lines().any(|l| l.contains("call") && l.contains(name));
    Calls {
        runtime: (called("velt_heap_alloc"), called("velt_heap_realloc")),
        hooks: vir.contains("P4heapN9heapAlloc"),
        wrappers: (called("velt.heap.alloc"), called("velt.heap.realloc")),
    }
}

#[test]
fn builds_call_the_hooks_debug_and_release() {
    let dir = test_dir::TestDir::new();
    probe_std(&dir);
    assert_eq!(calls(&dir, &["--release"], &[]), HOOKS);
    // A debug build too: a debug `velt`'s takes std's checking variant, which checks and counts
    // every block when the program asks (heap_check.rs).
    assert_eq!(calls(&dir, &[], &[]), HOOKS);
    // Every WebAssembly build calls the hooks, over wasi-libc's `malloc`: it has no other
    // allocator.
    for target in ["wasm32-wasip1", "wasm32-unknown-unknown"] {
        let debug = ["--target", target];
        assert_eq!(calls(&dir, &debug, &[]), HOOKS, "{target}");
        let release = ["--release", "--target", target];
        assert_eq!(calls(&dir, &release, &[]), HOOKS, "{target}");
    }
    // The variables are the program's when it runs, not the build's.
    for var in ["VELT_RC_STATS", "VELT_DEBUG_ALLOC"] {
        assert_eq!(calls(&dir, &["--release"], &[(var, "1")]), HOOKS, "{var}");
        assert_eq!(calls(&dir, &[], &[(var, "1")]), HOOKS, "{var}");
    }
}

/// The wrappers stay out of line and carry the runtime allocator's memory effects (rt_abi.md
/// "Memory"), so a loop that grows an array sees the same call as with the runtime's:
/// `velt_heap_realloc`'s attributes on the realloc wrapper; on the alloc wrapper the `noalias`
/// result, `allocsize` and the memory effects, but no `allockind` nor family, so its call stays
/// when nothing frees the block (velt_codegen_llvm `Allocator`).
#[test]
fn the_wrappers_carry_the_runtime_allocators_attributes() {
    let dir = test_dir::TestDir::new();
    probe_std(&dir);
    let ir = emit(&dir, "llvm", &["--release"], &[]);
    let define = |name: &str| {
        let at = format!("@\"{name}\"(");
        let line = ir
            .lines()
            .find(|l| l.starts_with("define") && l.contains(&at));
        line.unwrap_or_else(|| panic!("no definition of {name}:\n{ir}"))
    };
    let group = |n: &str| {
        let line = ir
            .lines()
            .find(|l| l.starts_with(&format!("attributes {n} =")));
        line.unwrap_or_else(|| panic!("no attribute group {n}"))
    };
    let alloc = define("velt.heap.alloc");
    assert!(alloc.contains(" noalias noundef ptr "), "{alloc}");
    assert!(!alloc.contains("allocalign"), "{alloc}");
    let realloc = define("velt.heap.realloc");
    assert!(realloc.contains(" noalias noundef ptr "), "{realloc}");
    assert!(realloc.contains("ptr noundef allocptr"), "{realloc}");
    // A debug compiler can keep the old block in the checking allocator's
    // quarantine. Its calls into mimalloc still free the block outright.
    assert_eq!(
        realloc.contains("allocptr nocapture"),
        !cfg!(debug_assertions),
        "{realloc}"
    );
    for symbol in ["mi_free", "mi_realloc", "mi_realloc_aligned"] {
        let name = format!("@\"{symbol}\"(");
        let decl = ir
            .lines()
            .find(|l| l.starts_with("declare") && l.contains(&name))
            .unwrap_or_else(|| panic!("no declaration of {symbol}"));
        assert!(decl.contains("ptr allocptr nocapture"), "{decl}");
    }
    // Its attributes and its groups'.
    let attrs = |line: &str| {
        let groups = (line.split_whitespace())
            .filter(|w| w.starts_with('#'))
            .map(|w| group(w).to_string());
        groups.fold(line.to_string(), |all, g| all + "\n" + &g)
    };
    let alloc_groups = attrs(alloc);
    assert!(alloc_groups.contains("noinline"), "{alloc_groups}");
    assert!(!alloc_groups.contains("allockind"), "{alloc_groups}");
    assert!(alloc_groups.contains("allocsize(0)"), "{alloc_groups}");
    assert!(alloc_groups.contains("memory(inaccessiblemem: readwrite)"));
    assert!(!alloc_groups.contains("alloc-family"), "{alloc_groups}");
    let realloc_groups = attrs(realloc);
    assert!(realloc_groups.contains("noinline"), "{realloc_groups}");
    assert!(realloc_groups.contains("allockind(\"realloc,aligned\")"));
    assert!(realloc_groups.contains("allocsize(3)"));
    assert!(realloc_groups.contains("\"alloc-family\"=\"velt_heap_alloc\""));
}

/// Objects made in a loop and called through an interface and a base class (bench/typical/
/// dispatch.velt): once the calls are inlined, none escapes.
const NO_ESCAPE: &str = "interface Shape {\n  area(): number;\n}\n\n\
    class Sq implements Shape {\n  s: number;\n  constructor(s: number) {\n    this.s = s;\n  }\n  \
    area(): number {\n    return this.s * this.s;\n  }\n}\n\n\
    class Item {\n  weight(): number {\n    return 1;\n  }\n}\n\n\
    class Heavy extends Item {\n  k: number;\n  constructor(k: number) {\n    super();\n    \
    this.k = k;\n  }\n  override weight(): number {\n    return this.k * 2 + 1;\n  }\n}\n\n\
    function run(n: number): number {\n  let t = 0.0;\n  for (let i = 0; i < n; i++) {\n    \
    const s: Shape = new Sq(i % 100);\n    t += s.area();\n    const it: Item = new Heavy(i % 7);\n    \
    t += it.weight();\n  }\n  return t;\n}\n\n\
    function main() {\n  console.log(run(1000));\n}\n";

/// `velt build --release --emit <emit> shapes.velt` of [`NO_ESCAPE`] with the probe std, the build
/// cache off and the heap hooks on: its stdout, after checking that it built.
fn no_escape_build(dir: &test_dir::TestDir, emit: &str, out: Option<&Path>) -> Vec<u8> {
    let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
    cmd.args(["build", "--release", "--emit", emit, "shapes.velt"]);
    if let Some(out) = out {
        cmd.arg("-o").arg(out);
    }
    cmd.env("VELT_STD", dir.path().join("std"))
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_RC_STATS")
        .env_remove("VELT_DEBUG_ALLOC")
        .current_dir(dir.path());
    let built = cmd.output().unwrap();
    assert!(built.status.success(), "{}", text("build", &built));
    built.stdout
}

/// The allocators a function of the program could call: mimalloc's, the heap hooks' (velt_opt
/// `heap_calls`) and the runtime's.
const ALLOCATORS: [&str; 4] = [
    "mi_malloc",
    "velt.heap.alloc",
    "allocLarge",
    "velt_heap_alloc",
];

/// mimalloc's functions carry the runtime's `allockind` and `alloc-family` (#4104): LLVM deletes
/// the allocation and free of an object that doesn't escape, as it did with the runtime's
/// functions, so after clang's optimizer (as a release build runs it) the program's own code of
/// [`NO_ESCAPE`], `run` and the `main` it is inlined into, calls no allocator. The object as a
/// whole may: without the build cache std's string core is compiled into it, whose buffers come
/// from mimalloc (#2196: `strDrop` frees with `mi_free`; `strConcat`, which the messages of an
/// index out of bounds and of a failed allocation are built with, allocates with `mi_malloc`).
/// The runtime's allocator it never names.
///
/// A build that links a debug runtime (this profile's under `cargo test`) keeps every allocation:
/// its checking allocator (std/lang/hooks/heap_check.velt) checks or counts each block when the
/// program asks, so behind its mode's test an allocation is a call that stays. Its start, which
/// makes the checks' state, stays out of `velt_main`'s code.
#[test]
fn an_object_that_does_not_escape_is_not_allocated() {
    let dir = test_dir::TestDir::new();
    probe_std(&dir);
    std::fs::write(dir.path().join("shapes.velt"), NO_ESCAPE).unwrap();
    let obj = dir.path().join("shapes.o");
    no_escape_build(&dir, "obj", Some(&obj));
    let bytes = std::fs::read(&obj).unwrap();
    let names = |s: &[u8]| bytes.windows(s.len()).any(|w| w == s);
    for name in [&b"velt_heap_alloc"[..], b"velt_heap_free"] {
        let shown = String::from_utf8_lossy(name);
        assert!(!names(name), "the object still calls {shown}");
    }
    let Some(clang) = velt_codegen_llvm::find_clang() else {
        eprintln!("note: clang not available; skipping the optimized IR");
        return;
    };
    let ir = String::from_utf8(no_escape_build(&dir, "llvm", None)).unwrap();
    let host = velt_codegen_llvm::host_triple();
    let ir = optimized_ir::optimized(&clang, ir, &host).expect("clang has the host target");
    // Names as clang prints them, quoted or not.
    let ours = ["@_V3run(", "@_V4main(", "@velt_main("];
    let mut seen = 0;
    for function in ir.split("\ndefine ").skip(1) {
        let head = function.lines().next().unwrap_or_default().replace('"', "");
        if !ours.iter().any(|n| head.contains(n)) {
            continue;
        }
        seen += 1;
        if cfg!(debug_assertions) {
            let start = function
                .lines()
                .any(|l| l.contains("call ") && l.contains("mi_zalloc"));
            assert!(!start, "{head} makes the checks' state itself:\n{function}");
            continue;
        }
        for a in ALLOCATORS {
            let calls = function
                .lines()
                .any(|l| l.contains("call ") && l.contains(a));
            assert!(!calls, "{head} still calls {a}:\n{function}");
        }
    }
    assert!(seen > 0, "none of {ours:?} in the optimized IR");
}

const COUNTED: &str = r#"
class Point {
  constructor(public x: number, public y: number) {}
}

function main() {
  let sum = 0;
  const seen = new Map<string, number>();
  for (let i = 0; i < 1000; i++) {
    const p = new Point(i, i + 1);
    const parts = ("a" + i + ",b,c,d").split(",");
    const add = (n: number) => n + p.x + p.y;
    seen.set(parts[0], add(parts.length));
    const bytes = new TextEncoder().encode(parts[0]);
    const parsed = JSON.parse("[" + i + ", 2]") as number[];
    sum += bytes.length + parsed[0];
  }
  console.log(seen.size, sum);
}
"#;

/// A release program built as usual, then run with the debug runtime's checks and counts asked
/// for (`bench/rc_stats.ps1`, `bench/structs/run.sh`): with a debug runtime linked, it runs and
/// counts every object, as before the hooks; with a release one, whose allocator neither checks
/// nor counts, it runs.
#[test]
fn a_release_build_on_a_debug_runtime_runs_with_its_checks_and_counts() {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("counted.velt"), COUNTED).unwrap();
    let std = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let exe = dir
        .path()
        .join(format!("counted{}", std::env::consts::EXE_SUFFIX));
    let built = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--release", "counted.velt", "-o"])
        .arg(&exe)
        .env("VELT_STD", &std)
        .env("VELT_BUILD_CACHE", "off")
        .env_remove("VELT_RC_STATS")
        .env_remove("VELT_DEBUG_ALLOC")
        .current_dir(dir.path())
        .output()
        .unwrap();
    text("build", &built);
    let ran = no_window::command(&exe)
        .env("VELT_RC_STATS", "1")
        .env("VELT_DEBUG_ALLOC", "1")
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert_eq!(text("run", &ran), "1000 503390\n");
    if !cfg!(debug_assertions) {
        return;
    }
    let stderr = String::from_utf8_lossy(&ran.stderr);
    assert!(!stderr.contains("debug-alloc"), "{stderr}");
    let report = rc_stats::last_report(&stderr);
    let blocks = report
        .and_then(|l| l.split_whitespace().find_map(|w| w.strip_prefix("blocks=")))
        .and_then(|b| b.split_once('/'))
        .and_then(|(a, _)| a.parse::<u64>().ok());
    let (Some(allocated), Some((made, freed))) = (blocks, report.and_then(rc_stats::balance))
    else {
        panic!("no `rc stats` blocks report: {stderr}");
    };
    // At least one block per Point, closure and array made in the loop, each freed (with the
    // heap strings, `rc_stats::balance`).
    assert!(allocated >= 3000, "{stderr}");
    assert_eq!(made, freed, "{stderr}");
}

/// `Buffer.alloc` (std's `arrayZeroed`) takes mimalloc's zeroed allocation in a build with the
/// hooks, whose fresh pages are already zero and stay untouched until written: in a debug build
/// through the checking variant, which zeroes a checked block itself. The bytes read as 0.
#[test]
fn zeroed_arrays_come_from_the_zeroed_allocation_with_the_hooks() {
    let dir = test_dir::TestDir::new();
    probe_std(&dir);
    let main = "function main() {\n  const n = Math.min(Date.now(), 0) + 3 * 1048576 + 5;\n  \
                const b = Buffer.alloc(n);\n  b[7] = 1;\n  let sum = 0;\n  \
                for (let i = 0; i < b.length; i++) {\n    sum += b[i];\n  }\n  \
                console.log(b.length, sum);\n}\n";
    std::fs::write(dir.path().join("zeroed.velt"), main).unwrap();
    let vir = |args: &[&str]| {
        let mut cmd = no_window::command(env!("CARGO_BIN_EXE_velt"));
        cmd.args(["build", "--emit", "vir"])
            .args(args)
            .arg("zeroed.velt")
            .env("VELT_STD", dir.path().join("std"))
            .env("VELT_BUILD_CACHE", "off")
            .env_remove("VELT_RC_STATS")
            .env_remove("VELT_DEBUG_ALLOC")
            .current_dir(dir.path());
        text("vir", &cmd.output().unwrap())
    };
    // The release VIR calls the hook, kept out of line (`@noInline` on `heapAllocZeroed`), and
    // the hook's body calls `mi_zalloc`.
    let zalloc = |v: &str| {
        v.lines()
            .any(|l| l.contains("call") && l.contains("mi_zalloc"))
    };
    let release = vir(&["--release"]);
    assert!(zalloc(&release), "no zeroed allocation");
    assert!(
        release
            .lines()
            .any(|l| l.contains("= call fn#") && l.contains("heapAllocZeroed(")),
        "the hook is not called"
    );
    assert!(
        zalloc(&vir(&[])),
        "a debug build's checking variant calls mimalloc's too"
    );
    for args in [&["run", "--release"][..], &["run"][..]] {
        let out = velt(&dir, "zeroed", main, args);
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert_eq!(stdout, "3145733 1\n", "{args:?}: {}", text("run", &out));
    }
}
