//! The goldens on WebAssembly: every `tests/golden/{m1,m2,m3,m4,lang}/*.velt` with a `.out`
//! file, except the ones using sockets or threads-only features (see [`UNSUPPORTED`]) and the
//! ones marked `// requires: unix` or `// requires: windows` (`golden_marks::needs_an_os`), built
//! with `--target wasm32-wasip1` (debug and `--release`) and run under wasmtime by
//! `velt run`, must print exactly that output and exit with its `.code` (default 0). The M1, M2
//! and M3 (async) goldens and the `lang` ones of [`BROWSER_LANG`] also run as browser modules
//! (`wasm32-unknown-unknown`) through the JS
//! glue under node, in the turns it drives.
//!
//! Needs the rustup targets (`rustup target add wasm32-wasip1 wasm32-unknown-unknown`), LLVM's
//! `opt`/`llc` (`rustup component add llvm-tools`), wasmtime and node; without them a test fails,
//! or is skipped if asked for (tests/missing_tool). Filter with `VELT_GOLDEN=<substring>`
//! (several separated by `,`). With `VELT_WASM_PREBUILT=1` (CI's shards,
//! which run this test from an archive of another job's build: crates/xtask/src/golden_archive.rs)
//! the runtime libraries are already built, and a missing tool always fails the test.
//!
//! The wasm32-wasip1 goldens are split into [`SHARDS`] test functions (every `SHARDS`-th file of
//! the sorted list), spread by the test runner over its threads with everything else; in each,
//! every other file links the executor's prebuilt object, which the shard fills first, and the
//! others compile it in (`executor_object`), so the shards take about as long as each other.

mod browser_lists;
mod executor_object;
mod golden_marks;
mod no_window;
mod wasm_fs;
mod wasm_tools;
mod work_dir;

/// The command-line arguments on both WebAssembly targets.
#[path = "wasm_goldens/args.rs"]
mod args;
/// A lock taken again by its holder stops the program on WebAssembly.
#[path = "wasm_goldens/deadlock.rs"]
mod deadlock;
/// The environment and working directory under a JS host, `process.memoryUsage()` on both.
#[path = "wasm_goldens/env.rs"]
mod env;
/// A panic's line on WebAssembly builds no string.
#[path = "wasm_goldens/panic_line.rs"]
mod panic_line;
/// Standard output under WASI: std's writer.
#[path = "wasm_goldens/stdout.rs"]
mod stdout;
/// The std goldens run on wasm32-wasip1.
#[path = "wasm_goldens/wasi_std.rs"]
mod wasi_std;
/// An installed toolchain builds WebAssembly without Rust (its one test runs on Unix hosts).
#[cfg(unix)]
#[path = "wasm_goldens/without_rust.rs"]
mod without_rust;

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use browser_lists::{BROWSER_LANG, NEEDS_FS};
use golden_marks::needs_an_os;
use wasi_std::{WASI_DIRS, WASI_STD, WASI_STD_NOT_ON_WINDOWS_HOSTS};
use wasm_tools::{build_runtime, copy_dir, for_node, missing_tools, root};

/// Goldens that cannot run on WebAssembly: the runtime has no sockets (nor `velt/http`), and the
/// WebAssembly stacks are smaller.
const UNSUPPORTED: &[&str] = &[
    "tcp_echo",
    "http_server",
    "console_std_handles",
    // Nests 2,000 generators, which a native debug build holds in its 8 MiB stack (#2048); the
    // WebAssembly stacks overflow.
    "deep_generator_frames",
    // Stops with a `RangeError` near the end of the stack, whose bounds WebAssembly doesn't give
    // (std/lang/hooks/stack.velt): the conversion overflows the stack there and traps (#2422).
    "any_deep_convert",
];

fn programs(root: &Path, dirs: &[&str], skip: &[&str], only: Option<&[&str]>) -> Vec<PathBuf> {
    // `VELT_GOLDEN` as in tests/golden.rs: substrings separated by `,`, any of them matches.
    let filter = std::env::var("VELT_GOLDEN").unwrap_or_default();
    let mut filters: Vec<&str> = filter
        .split(',')
        .map(str::trim)
        .filter(|f| !f.is_empty())
        .collect();
    if filters.is_empty() {
        filters.push("");
    }
    let mut files = vec![];
    for dir in dirs {
        let Ok(rd) = std::fs::read_dir(root.join("tests/golden").join(dir)) else {
            continue;
        };
        files.extend(rd.flatten().map(|e| e.path()).filter(|p| {
            let stem = p.file_stem().unwrap_or_default().to_string_lossy();
            p.extension().is_some_and(|e| e == "velt")
                && p.with_extension("out").exists()
                && !skip.contains(&stem.as_ref())
                && match only {
                    // Named one by one: known to run here, whatever OS it asks for natively.
                    Some(names) => names.contains(&stem.as_ref()),
                    None => !needs_an_os(p),
                }
                && {
                    // The path in the checkout, as in tests/golden.rs.
                    let rel = p.strip_prefix(root).unwrap_or(p);
                    let name = rel.to_string_lossy().replace('\\', "/");
                    filters.iter().any(|f| name.contains(f))
                }
        }));
    }
    files.sort();
    files
}

/// Run one golden, with the variables `env` set; `Err` describes the mismatch.
fn check(
    file: &Path,
    target: &str,
    mode: Option<&str>,
    work: &Path,
    env: &[(&str, &str)],
) -> Result<(), String> {
    let want = std::fs::read_to_string(file.with_extension("out"))
        .expect(".out")
        .replace("\r\n", "\n");
    let want_code: i32 = std::fs::read_to_string(file.with_extension("code"))
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0);
    let o = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["run", "--target", target])
        .args(mode)
        .arg(file)
        .current_dir(work)
        .envs(env.iter().copied())
        .output()
        .expect("run velt");
    let got = String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n");
    let code = o.status.code().unwrap_or(-1);
    if got == want && code == want_code {
        return Ok(());
    }
    Err(format!(
        "{} [{target} {}]: exit {code} (want {want_code})\n--- want ---\n{want}--- got ---\n{got}--- stderr ---\n{}",
        file.display(),
        mode.unwrap_or("debug"),
        String::from_utf8_lossy(&o.stderr)
    ))
}

/// Run every (file, mode) pair on `threads` threads, the `i`-th file with the variables `env(i)`
/// set. Each pair builds in a directory of its own,
/// removed afterwards: a build never overwrites a module that has just run (on Windows a file
/// that was just in use can stay locked for a moment), whether it is the other mode of the same
/// program or a program with the same name from another directory.
fn run_all(
    files: &[PathBuf],
    target: &str,
    modes: &[Option<&str>],
    work: &Path,
    threads: usize,
    env: fn(usize) -> &'static [(&'static str, &'static str)],
) -> Vec<String> {
    let jobs: Vec<(&PathBuf, Option<&str>, usize)> = (files.iter().enumerate())
        .flat_map(|(k, f)| modes.iter().map(move |m| (f, *m, k)))
        .collect();
    let next = Mutex::new(jobs.into_iter().enumerate());
    let failures = Mutex::new(vec![]);
    std::thread::scope(|s| {
        for _ in 0..threads {
            let (next, failures) = (&next, &failures);
            s.spawn(move || loop {
                let Some((i, (file, mode, k))) = next.lock().unwrap().next() else {
                    break;
                };
                let dir = work.join(format!("j{i}"));
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).expect("work dir");
                let result = check(file, target, mode, &dir, env(k));
                let _ = std::fs::remove_dir_all(&dir);
                if let Err(e) = result {
                    failures.lock().unwrap().push(e);
                }
            });
        }
    });
    failures.into_inner().unwrap()
}

/// How many test functions share the wasm32-wasip1 goldens: each runs [`SHARD_BUDGET`] files or
/// fewer ([`wasmtime_shards_cover_every_golden_once`]). With 8 shards of about 505 files each
/// (2026-12-18), the shards that compiled the executor into every program took 2270 to 2700 s in
/// the nightly's Linux test job, beside the other long tests, and one reached that profile's
/// 2700 s limit (.config/nextest.toml); the shards that linked its object took about 1070 s. With 16
/// they reached 318 files each (2026-12-24). A multiple of the CI jobs that share them (8 on Linux
/// and Windows, `WASM_SHARDS` in crates/xtask/src/os.rs), so each job gets as many.
const SHARDS: usize = 24;

/// The files one shard may run (each twice, debug and `--release`): at the 12-18 nightly's rate,
/// about 3.2 s a file with half of them compiling the executor in, about 1000 s, well under the
/// nightly's 2700 s limit with room for the goldens to get slower to build.
const SHARD_BUDGET: usize = 320;

/// The files of shard `shard`: every `SHARDS`-th one of the sorted list, so each shard gets a
/// mix of directories and about the same number of files.
fn shard_of(files: &[PathBuf], shard: usize) -> Vec<PathBuf> {
    files
        .iter()
        .enumerate()
        .filter(|(i, _)| i % SHARDS == shard)
        .map(|(_, f)| f.clone())
        .collect()
}

/// Every wasm32-wasip1 golden of this host, sorted: the language goldens and the std ones known
/// to run there.
fn wasi_files(root: &Path) -> Vec<PathBuf> {
    let mut files = programs(root, WASI_DIRS, UNSUPPORTED, None);
    let host_skip: &[&str] = if cfg!(windows) {
        WASI_STD_NOT_ON_WINDOWS_HOSTS
    } else {
        &[]
    };
    files.extend(programs(root, &["std"], host_skip, Some(WASI_STD)));
    files.sort();
    files
}

/// Runs one shard of the wasm32-wasip1 goldens, debug and `--release`.
fn wasi_shard(shard: usize) {
    if let Some(missing) = missing_tools("wasm32-wasip1", "wasmtime") {
        eprintln!("note: {missing} not available; skipping the wasm32-wasip1 goldens");
        return;
    }
    let root = root();
    executor_object::ready(&root, "wasm32-wasip1");
    let files = shard_of(&wasi_files(&root), shard);
    // This process's own: shards run at once, and a crashed run's path is never reused.
    let work = work_dir::work_dir(&root, "golden-work-wasi")
        .join(format!("shard{shard}-{}", std::process::id()));
    let failures = run_all(
        &files,
        "wasm32-wasip1",
        &[None, Some("--release")],
        &work,
        2,
        executor_object::env,
    );
    let _ = std::fs::remove_dir_all(&work);
    println!(
        "wasm32-wasip1 goldens, shard {shard} of {SHARDS}: {} files, {} failures",
        files.len(),
        failures.len()
    );
    assert!(failures.is_empty(), "\n{}", failures.join("\n\n"));
}

macro_rules! wasi_shards {
    ($($name:ident = $shard:literal),* $(,)?) => {
        $(
            #[test]
            fn $name() {
                wasi_shard($shard);
            }
        )*
        /// Every shard has a test function.
        const SHARD_TESTS: &[usize] = &[$($shard),*];
    };
}

wasi_shards! {
    goldens_under_wasmtime_shard_0 = 0,
    goldens_under_wasmtime_shard_1 = 1,
    goldens_under_wasmtime_shard_2 = 2,
    goldens_under_wasmtime_shard_3 = 3,
    goldens_under_wasmtime_shard_4 = 4,
    goldens_under_wasmtime_shard_5 = 5,
    goldens_under_wasmtime_shard_6 = 6,
    goldens_under_wasmtime_shard_7 = 7,
    goldens_under_wasmtime_shard_8 = 8,
    goldens_under_wasmtime_shard_9 = 9,
    goldens_under_wasmtime_shard_10 = 10,
    goldens_under_wasmtime_shard_11 = 11,
    goldens_under_wasmtime_shard_12 = 12,
    goldens_under_wasmtime_shard_13 = 13,
    goldens_under_wasmtime_shard_14 = 14,
    goldens_under_wasmtime_shard_15 = 15,
    goldens_under_wasmtime_shard_16 = 16,
    goldens_under_wasmtime_shard_17 = 17,
    goldens_under_wasmtime_shard_18 = 18,
    goldens_under_wasmtime_shard_19 = 19,
    goldens_under_wasmtime_shard_20 = 20,
    goldens_under_wasmtime_shard_21 = 21,
    goldens_under_wasmtime_shard_22 = 22,
    goldens_under_wasmtime_shard_23 = 23,
}

/// The shards together run every wasm32-wasip1 golden exactly once, and none runs more than
/// [`SHARD_BUDGET`] files: the goldens grow, and a shard past it fails here, in the gate, before
/// the nightly's shards time out.
#[test]
fn wasmtime_shards_cover_every_golden_once() {
    assert_eq!(SHARD_TESTS, (0..SHARDS).collect::<Vec<_>>());
    let root = root();
    let files = wasi_files(&root);
    let shards: Vec<Vec<PathBuf>> = (0..SHARDS).map(|s| shard_of(&files, s)).collect();
    let mut sharded: Vec<PathBuf> = shards.concat();
    assert_eq!(sharded.len(), files.len(), "a golden is in two shards");
    sharded.sort();
    assert_eq!(sharded, files, "the shards miss a golden");
    if std::env::var_os("VELT_GOLDEN").is_none() {
        assert!(
            files.len() > SHARDS * 10,
            "found only {} wasm32-wasip1 goldens",
            files.len()
        );
    }
    let sizes: Vec<usize> = shards.iter().map(Vec::len).collect();
    let largest = sizes.iter().copied().max().unwrap_or(0);
    assert!(
        largest <= SHARD_BUDGET,
        "a wasm32-wasip1 shard runs {largest} goldens, over SHARD_BUDGET ({SHARD_BUDGET}): raise \
         SHARDS and add its tests to `wasi_shards!` (shards: {sizes:?})"
    );
}

#[test]
fn goldens_in_the_browser_glue() {
    if let Some(missing) = missing_tools("wasm32-unknown-unknown", "node") {
        eprintln!("note: {missing} not available; skipping the wasm32-unknown-unknown goldens");
        return;
    }
    let root = root();
    executor_object::ready(&root, "wasm32-unknown-unknown");
    let skip: Vec<&str> = (UNSUPPORTED.iter().chain(NEEDS_FS)).copied().collect();
    let mut files = programs(&root, &["m1", "m2", "m3"], &skip, None);
    files.extend(programs(&root, &["lang"], &skip, Some(BROWSER_LANG)));
    let work = work_dir::work_dir(&root, "golden-work-web");
    // Every other file links the executor's object (filled above), the others compile the
    // executor in, as in the wasm32-wasip1 shards (`executor_object::env`).
    let failures = run_all(
        &files,
        "wasm32-unknown-unknown",
        &[None],
        &work,
        4,
        executor_object::env,
    );
    let _ = std::fs::remove_dir_all(&work);
    println!(
        "browser goldens: {} files, {} failures",
        files.len(),
        failures.len()
    );
    assert!(failures.is_empty(), "\n{}", failures.join("\n\n"));
}

/// Conditional imports pick the target's variant: tests/golden/lang/conditional_imports prints
/// `native` natively (its `.out`, a golden), `wasi` under wasmtime and `js` in the browser glue.
/// The package is copied into a work directory and runs there: a package's build goes to its
/// `target/velt`, which must not be in the source tree.
#[test]
fn conditional_imports_pick_the_target_variant() {
    let root = root();
    let fixture = root.join("tests/golden/lang/conditional_imports");
    for (target, runner, variant) in [
        ("wasm32-wasip1", "wasmtime", "wasi"),
        ("wasm32-unknown-unknown", "node", "js"),
    ] {
        if let Some(missing) = missing_tools(target, runner) {
            eprintln!("note: {missing} not available; skipping conditional imports on {target}");
            continue;
        }
        build_runtime(&root, target);
        let work = work_dir::work_dir(&root, "golden-work-conditional")
            .join(format!("{target}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&work);
        copy_dir(&fixture, &work);
        let o = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["run", "--target", target])
            .arg(work.join("src/main.velt"))
            .current_dir(&work)
            .output()
            .expect("run velt");
        let _ = std::fs::remove_dir_all(&work);
        let got = String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n");
        assert_eq!(
            got,
            format!("hello, running on {variant}\n"),
            "{target}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
    }
}

/// A C pointer has 32 bits on wasm32 and an address 64 (`usize`): tests/golden/lang/c_pointers/
/// wide.velt stops at an address past 32 bits there, after printing one that fits, instead of
/// cutting it to another address or to a NULL behind a `Ptr<T>` (#3094). The package's goldens
/// are not among [`WASI_DIRS`]' top-level files; it is copied into a work directory, whose
/// build goes to its own `target/velt`.
#[test]
fn a_c_pointer_past_32_bits_stops_on_wasm32() {
    if let Some(missing) = missing_tools("wasm32-wasip1", "wasmtime") {
        eprintln!("note: {missing} not available; skipping C pointers on wasm32-wasip1");
        return;
    }
    let root = root();
    build_runtime(&root, "wasm32-wasip1");
    let fixture = root.join("tests/golden/lang/c_pointers");
    for mode in [None, Some("--release")] {
        let work = work_dir::work_dir(&root, "golden-work-wide").join(format!(
            "{}-{}",
            mode.is_some(),
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&work);
        copy_dir(&fixture, &work);
        let o = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["run", "--target", "wasm32-wasip1"])
            .args(mode)
            .arg(work.join("wide.velt"))
            .current_dir(&work)
            .output()
            .expect("run velt");
        let _ = std::fs::remove_dir_all(&work);
        let (out, err) = (
            String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n"),
            String::from_utf8_lossy(&o.stderr),
        );
        let stopped = !o.status.success() && err.contains("does not fit a pointer");
        assert!(
            out == "Ptr(0xfffffff0)\n" && stopped,
            "{mode:?}: exit {:?}\n--- stdout ---\n{out}--- stderr ---\n{err}",
            o.status
        );
    }
}

/// On wasm32 C's pointers are 4 bytes and Velt's `Ptr<T>` 8, so a C struct holding one isn't C's
/// layout there: struct_fields.velt's `Ptr.read` and `Ptr.write` of its `Node` (nine calls) and of
/// a pointer are compile errors naming the target, while those of a `bool` and a `u8` aren't
/// (#3094). A check needs no runtime or runner.
#[test]
fn ptr_read_of_a_pointer_field_struct_is_refused_on_wasm32() {
    let root = root();
    let fixture = root.join("tests/golden/lang/c_pointers");
    let work = work_dir::work_dir(&root, "golden-work-fields").join(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&work);
    copy_dir(&fixture, &work);
    let o = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["check", "--target", "wasm32-wasip1"])
        .arg(work.join("struct_fields.velt"))
        .current_dir(&work)
        .output()
        .expect("run velt");
    let _ = std::fs::remove_dir_all(&work);
    let err = String::from_utf8_lossy(&o.stderr);
    let refused = err
        .matches("of a `Node` aren't available on wasm32")
        .count();
    let others = err.matches("aren't available on wasm32").count() - refused;
    assert!(
        !o.status.success() && refused == 9 && others == 2 && err.contains("of a `Ptr<u8>`"),
        "exit {:?}, {refused} refusals\n{err}",
        o.status
    );
}

/// `Math.random()`'s seed on WebAssembly: WASI's `random_get` through wasi-libc, and the JS
/// host's `crypto.getRandomValues` (`velt:random`). Two runs of tests/wasm_random/main.velt print
/// different numbers on each target, which a constant seed (a `fill` that does nothing, a
/// `fillRandomAt` in os_wasi.velt doing nothing) fails.
#[test]
fn math_random_seeds_each_run_on_webassembly() {
    let root = root();
    let main = root.join("crates/veltc/tests/wasm_random/main.velt");
    for (target, runner) in [
        ("wasm32-wasip1", "wasmtime"),
        ("wasm32-unknown-unknown", "node"),
    ] {
        if let Some(missing) = missing_tools(target, runner) {
            eprintln!("note: {missing} not available; skipping Math.random's seed on {target}");
            continue;
        }
        build_runtime(&root, target);
        let work = own_build_dir(&root, "golden-work-random", target);
        let run = || {
            let o = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
                .args(["run", "--target", target])
                .arg(&main)
                .current_dir(&work)
                .output()
                .expect("run velt");
            let out = String::from_utf8_lossy(&o.stdout).into_owned();
            assert!(
                o.status.success() && !out.trim().is_empty(),
                "{target}: exit {:?}\n{out}{}",
                o.status,
                String::from_utf8_lossy(&o.stderr)
            );
            out
        };
        let (one, two) = (run(), run());
        let _ = std::fs::remove_dir_all(&work);
        assert_ne!(one, two, "{target}: two runs printed the same numbers");
    }
}

/// velt/crypto's `randomBytes` on WebAssembly, past the JS host's limit of 65,536 bytes a
/// `crypto.getRandomValues` call (velt_web.mjs `randomHost`, which chunks) and WASI's 256 bytes a
/// `getentropy` call (std/lang/random/os_wasi.velt): tests/wasm_random/large.velt draws 16 to
/// 200,000 bytes and checks the length and every 64 KiB part's zero count, on both targets.
#[test]
fn crypto_random_bytes_fill_large_draws_on_webassembly() {
    let root = root();
    let main = root.join("crates/veltc/tests/wasm_random/large.velt");
    for (target, runner) in [
        ("wasm32-wasip1", "wasmtime"),
        ("wasm32-unknown-unknown", "node"),
    ] {
        if let Some(missing) = missing_tools(target, runner) {
            eprintln!("note: {missing} not available; skipping large random draws on {target}");
            continue;
        }
        build_runtime(&root, target);
        let work = own_build_dir(&root, "golden-work-random-large", target);
        let o = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["run", "--target", target])
            .arg(&main)
            .current_dir(&work)
            .output()
            .expect("run velt");
        let _ = std::fs::remove_dir_all(&work);
        assert!(
            o.status.success(),
            "{target}: exit {:?}\n{}",
            o.status,
            String::from_utf8_lossy(&o.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n"),
            "16: ok\n256: ok\n257: ok\n65536: ok\n65537: ok\n200000: ok\n",
            "{target}"
        );
    }
}

/// `velt/os` on WebAssembly, which has no OS to ask: what the target is (`platform()` "wasi",
/// `arch()` "wasm32", neither a Node name) and the documented answers for "unknown" (1 CPU, no
/// host name, "/tmp"), on both targets (std/os/sys_wasm.velt, arch_wasm.velt).
#[test]
fn velt_os_answers_on_webassembly() {
    let root = root();
    let main = root.join("crates/veltc/tests/wasm_os/main.velt");
    for (target, runner) in [
        ("wasm32-wasip1", "wasmtime"),
        ("wasm32-unknown-unknown", "node"),
    ] {
        if let Some(missing) = missing_tools(target, runner) {
            eprintln!("note: {missing} not available; skipping velt/os on {target}");
            continue;
        }
        build_runtime(&root, target);
        let work = own_build_dir(&root, "golden-work-os", target);
        let o = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["run", "--target", target])
            .arg(&main)
            .current_dir(&work)
            .output()
            .expect("run velt");
        let _ = std::fs::remove_dir_all(&work);
        assert!(
            o.status.success(),
            "{target}: exit {:?}\n{}",
            o.status,
            String::from_utf8_lossy(&o.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n"),
            "[\"wasi\",\"wasm32\",1,\"\",\"/tmp\",\"\\n\"]\n",
            "{target}"
        );
    }
}

/// A directory of `name`'s own for a test's `velt run` of a file outside a package: such a build
/// leaves `target/velt/<stem>.o` and `<stem>.wasm` below the current directory, which is
/// crates/veltc for every test, so two tests building a `main.velt` at once (for different
/// targets, or one of them linking while the other writes its object) would link each other's
/// half-written files (rust-lld: "undefined symbol: velt_main", "invalid section type").
fn own_build_dir(root: &Path, name: &str, target: &str) -> PathBuf {
    let dir = work_dir::work_dir(root, name).join(format!("{target}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("work dir");
    dir
}

/// std's own C calls on wasm32-wasip1 (`Math.random()`'s `getentropy`) with a std root spelled
/// with `..`, as a compiler built into a target dir outside the checkout finds it
/// (`crates/velt_loader/../../std`): lowering must still see that std's files are std's, or it
/// refuses the call as a package's (`C function `getentropy` is not available`).
#[test]
fn std_c_calls_with_a_std_root_spelled_with_dots() {
    if let Some(missing) = missing_tools("wasm32-wasip1", "wasmtime") {
        eprintln!("note: {missing} not available; skipping std's C calls under a dotted std root");
        return;
    }
    let root = root();
    build_runtime(&root, "wasm32-wasip1");
    let work = own_build_dir(&root, "golden-work-dotted-std", "wasm32-wasip1");
    let o = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["run", "--target", "wasm32-wasip1"])
        .arg(root.join("crates/veltc/tests/wasm_random/main.velt"))
        .env("VELT_STD", root.join("crates/veltc/../../std"))
        .current_dir(&work)
        .output()
        .expect("run velt");
    let _ = std::fs::remove_dir_all(&work);
    assert!(
        o.status.success() && !o.stdout.is_empty(),
        "exit {:?}\n{}{}",
        o.status,
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
}

/// A `random_get` that fails stops the program with a panic (exit 101) rather than seeding
/// `Math.random()` with zeros: tests/wasm_random/seed_fails.mjs runs the wasm32-wasip1 module
/// under node:wasi with a `random_get` that returns EIO.
#[test]
fn a_failed_wasi_seed_panics() {
    if let Some(missing) = missing_tools("wasm32-wasip1", "node") {
        eprintln!("note: {missing} not available; skipping the failed WASI seed");
        return;
    }
    let root = root();
    build_runtime(&root, "wasm32-wasip1");
    let dir = root.join("crates/veltc/tests/wasm_random");
    let work =
        work_dir::work_dir(&root, "golden-work-seed").join(format!("{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).expect("work dir");
    let module = work.join("main.wasm");
    let o = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--target", "wasm32-wasip1"])
        .arg(dir.join("main.velt"))
        .arg("-o")
        .arg(&module)
        .output()
        .expect("run velt");
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let o = crate::no_window::command("node")
        .arg("--no-warnings")
        .arg(for_node(&dir.join("seed_fails.mjs")))
        .arg(for_node(&module))
        .output()
        .expect("run node");
    let _ = std::fs::remove_dir_all(&work);
    let (out, err) = (
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr),
    );
    assert!(
        out.contains("exit 101") && err.contains("panic: WASI random_get failed"),
        "--- stdout ---\n{out}--- stderr ---\n{err}"
    );
}

/// Host functions (https://veltlang.com/docs/reference/host-functions/) under node: tests/wasm_host/main.velt, built
/// for wasm32-unknown-unknown in debug and release mode, calls the host functions host.mjs
/// passes with every type that crosses, holds and drops `HostRef`s (host.mjs checks the glue's
/// table is empty at the end), and fails to start without the functions.
#[test]
fn host_functions_under_node() {
    if let Some(missing) = missing_tools("wasm32-unknown-unknown", "node") {
        eprintln!("note: {missing} not available; skipping the host functions test");
        return;
    }
    let root = root();
    build_runtime(&root, "wasm32-unknown-unknown");
    let dir = root.join("crates/veltc/tests/wasm_host");
    let want = std::fs::read_to_string(dir.join("main.out"))
        .expect("main.out")
        .replace("\r\n", "\n");
    let work = work_dir::work_dir(&root, "golden-work-host");
    for mode in [None, Some("--release")] {
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).expect("work dir");
        let module = work.join("main.wasm");
        let o = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["build", "--target", "wasm32-unknown-unknown"])
            .args(mode)
            .arg(dir.join("main.velt"))
            .arg("-o")
            .arg(&module)
            .output()
            .expect("run velt");
        assert!(
            o.status.success(),
            "velt build {mode:?}:\n{}",
            String::from_utf8_lossy(&o.stderr)
        );
        let o = crate::no_window::command("node")
            .arg(for_node(&dir.join("host.mjs")))
            .arg(for_node(&work.join("velt_web.mjs")))
            .arg(for_node(&module))
            .output()
            .expect("run node");
        let got = String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n");
        assert!(
            o.status.success() && got == want,
            "{mode:?}: exit {:?}\n--- want ---\n{want}--- got ---\n{got}--- stderr ---\n{}",
            o.status.code(),
            String::from_utf8_lossy(&o.stderr)
        );
    }
    let _ = std::fs::remove_dir_all(&work);
}

/// velt/crypto's curves (tests/golden/std/crypto_curves.velt: X25519, P-256, P-384, Ed25519) give
/// their known answers on both targets: the compiler's field helpers (velt_codegen_llvm
/// `field.rs`) that return a bool had another type than their calls, which WebAssembly traps on.
#[test]
fn curves_of_velt_crypto_on_webassembly() {
    let root = root();
    let work = work_dir::work_dir(&root, "golden-work-curves");
    for (target, runner) in [
        ("wasm32-wasip1", "wasmtime"),
        ("wasm32-unknown-unknown", "node"),
    ] {
        if let Some(missing) = missing_tools(target, runner) {
            eprintln!("note: {missing} not available; skipping the curves on {target}");
            continue;
        }
        build_runtime(&root, target);
        let file = root.join("tests/golden/std/crypto_curves.velt");
        for mode in [None, Some("--release")] {
            let _ = std::fs::remove_dir_all(&work);
            std::fs::create_dir_all(&work).expect("work dir");
            if let Err(e) = check(&file, target, mode, &work, &[]) {
                panic!("{e}");
            }
        }
    }
    let _ = std::fs::remove_dir_all(&work);
}

/// velt/db's `readRows<T, S>` of a `RowSource` written in Velt into a struct of plain fields (the
/// by-column reader std/db/generate/columns.velt writes) links and runs in a browser module
/// (wasm32-unknown-unknown, under node): the reader needs nothing of the runtime, its
/// exact-integer test being std's (#2121), so tests/golden/std/db_rows_exact_int.velt prints its
/// `.out` there, in debug and release mode.
#[test]
fn rows_of_a_row_source_in_a_browser_module() {
    if let Some(missing) = missing_tools("wasm32-unknown-unknown", "node") {
        eprintln!("note: {missing} not available; skipping the row source test");
        return;
    }
    let root = root();
    build_runtime(&root, "wasm32-unknown-unknown");
    let file = root.join("tests/golden/std/db_rows_exact_int.velt");
    let work = work_dir::work_dir(&root, "golden-work-rows");
    for mode in [None, Some("--release")] {
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).expect("work dir");
        if let Err(e) = check(&file, "wasm32-unknown-unknown", mode, &work, &[]) {
            panic!("{e}");
        }
    }
    let _ = std::fs::remove_dir_all(&work);
}

/// Async host functions and the turns the host drives (rt_abi_async.md §1.4, §2.5) under node:
/// tests/wasm_host_async/main.velt awaits host promises of every result type, a rejection as an
/// `IoError`, promises settled out of order and interleaved with timers, drops a disposable and
/// a `HostRef` held across awaits, and sleeps while the host's event loop runs (host.mjs counts
/// its ticks); boxed.velt's `u8[]` result is a box (the program has a `Uint8Array`); uncaught.velt
/// ends with a rejection nothing catches after it waited; reject.velt, whose host functions pass
/// only numbers, catches a rejection; ends.velt,
/// stuck.velt and sync_main.velt end in later turns with `main`'s code, `process.exit`, exit code
/// 13, a spawned task waiting for a host promise after `main`, and an uncaught error reported at
/// once while a host promise is pending;
/// many.velt runs thousands of turns, after which the wasm stack
/// pointer and the memory are as they were (many.mjs); order.velt's promises, microtasks and
/// timers print what the native build prints. Debug and release mode.
#[test]
fn async_host_functions_under_node() {
    if let Some(missing) = missing_tools("wasm32-unknown-unknown", "node") {
        eprintln!("note: {missing} not available; skipping the async host functions test");
        return;
    }
    let root = root();
    build_runtime(&root, "wasm32-unknown-unknown");
    let dir = root.join("crates/veltc/tests/wasm_host_async");
    let read = |name: &str| {
        std::fs::read_to_string(dir.join(name))
            .expect("expected output")
            .replace("\r\n", "\n")
    };
    let work = work_dir::work_dir(&root, "golden-work-host-async");
    let velt = || crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
    // Built in the work directory: a build leaves its files next to the program.
    std::fs::create_dir_all(&work).expect("work dir");
    std::fs::copy(dir.join("order.velt"), work.join("order.velt")).expect("copy order.velt");
    let native = velt()
        .arg("run")
        .arg(work.join("order.velt"))
        .current_dir(&work)
        .output()
        .expect("run velt");
    let order = String::from_utf8_lossy(&native.stdout).replace("\r\n", "\n");
    assert_eq!(
        order,
        read("order.out"),
        "the native build's order; stderr:\n{}",
        String::from_utf8_lossy(&native.stderr)
    );
    for mode in [None, Some("--release")] {
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).expect("work dir");
        let host = || Some(dir.join("host.mjs"));
        // ends.velt, by what `how()` returns: the end and the exit code.
        let ends = [
            ("return", "exit 7"),
            ("exit", "exit 3"),
            ("stuck", "exit 0"),
            ("spawn", "background got 42\nexit 0"),
            ("uncaught", "Uncaught Error: bad at ends.velt:18:3\nexit 1"),
        ]
        .map(|(how, end)| {
            let want = format!("ending by {how}\n{end}, 0 values held\n");
            ("ends", host(), Some(how), want)
        });
        for (program, runner, how, want) in ends.into_iter().chain([
            ("main", host(), None, read("main.out")),
            ("boxed", host(), None, read("boxed.out")),
            ("reject", host(), None, read("reject.out")),
            ("uncaught", host(), None, read("uncaught.out")),
            ("sync_main", host(), None, read("sync_main.out")),
            ("stuck", host(), None, read("stuck.out")),
            ("many", Some(dir.join("many.mjs")), None, read("many.out")),
            ("order", None, None, order.clone()),
            ("spawn_yield", None, None, read("spawn_yield.out")),
        ]) {
            let module = work.join(format!("{program}.wasm"));
            // Built where it was copied, so messages name it by its file name.
            let source = format!("{program}.velt");
            std::fs::copy(dir.join(&source), work.join(&source)).expect("copy the program");
            let o = velt()
                .current_dir(&work)
                .args(["build", "--target", "wasm32-unknown-unknown"])
                .args(mode)
                .arg(&source)
                .arg("-o")
                .arg(&module)
                .output()
                .expect("run velt");
            assert!(
                o.status.success(),
                "velt build {program} {mode:?}:\n{}",
                String::from_utf8_lossy(&o.stderr)
            );
            let o = crate::no_window::command("node")
                .args(runner.as_deref().map(for_node))
                .arg(for_node(&work.join("velt_web.mjs")))
                .arg(for_node(&module))
                .args(how)
                .output()
                .expect("run node");
            let got = String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n");
            assert!(
                o.status.success() && got == want,
                "{program} {how:?} {mode:?}: exit {:?}\n--- want ---\n{want}--- got ---\n{got}--- stderr ---\n{}",
                o.status.code(),
                String::from_utf8_lossy(&o.stderr)
            );
        }
    }
    let _ = std::fs::remove_dir_all(&work);
}

/// `fetch` on JS hosts (std/net/http/fetch/client/transport/js.velt, the host's own `fetch`)
/// under node: tests/wasm_fetch/src/main.velt fetches from drive.mjs's local server (text, JSON,
/// a 404, a large body, redirects followed, manual and refused, headers and text and bytes
/// bodies both ways, a body whose first piece arrives before the server sends the rest, an abort
/// before the response and between two pieces of the body, a timeout, a refused connection) and
/// prints what it gets. Its native build prints main.out against the same server, and so must
/// its wasm32-unknown-unknown build in debug and release mode, holding no `HostRef` at the end.
#[test]
fn fetch_on_js_hosts() {
    if let Some(missing) = missing_tools("wasm32-unknown-unknown", "node") {
        eprintln!("note: {missing} not available; skipping fetch on JS hosts");
        return;
    }
    let root = root();
    build_runtime(&root, "wasm32-unknown-unknown");
    let fixture = root.join("crates/veltc/tests/wasm_fetch");
    let want = std::fs::read_to_string(fixture.join("main.out"))
        .expect("main.out")
        .replace("\r\n", "\n");
    // A package builds into its own `target/`: built in a copy, never in the source tree.
    let work = work_dir::work_dir(&root, "golden-work-fetch").join(std::process::id().to_string());
    let _ = std::fs::remove_dir_all(&work);
    copy_dir(&fixture, &work);
    let native = work.join(format!("main_native{}", std::env::consts::EXE_SUFFIX));
    let wasm = work.join("main.wasm");
    let builds: [(&[&str], &Path, &str); 3] = [
        (&[], &native, "native"),
        (&["--target", "wasm32-unknown-unknown"], &wasm, "wasm debug"),
        (
            &["--target", "wasm32-unknown-unknown", "--release"],
            &wasm,
            "wasm release",
        ),
    ];
    for (args, module, what) in builds {
        let o = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
            .current_dir(&work)
            .arg("build")
            .args(args)
            .arg("src/main.velt")
            .arg("-o")
            .arg(module)
            .output()
            .expect("run velt");
        assert!(
            o.status.success(),
            "velt build ({what}):\n{}",
            String::from_utf8_lossy(&o.stderr)
        );
        let glue = if what == "native" {
            PathBuf::from("-")
        } else {
            for_node(&work.join("velt_web.mjs"))
        };
        let o = crate::no_window::command("node")
            .arg(for_node(&work.join("drive.mjs")))
            .arg(glue)
            .arg(for_node(module))
            .output()
            .expect("run node");
        let got = String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n");
        assert!(
            o.status.success() && got == want,
            "{what}: exit {:?}\n--- want ---\n{want}--- got ---\n{got}--- stderr ---\n{}",
            o.status.code(),
            String::from_utf8_lossy(&o.stderr)
        );
    }
    let _ = std::fs::remove_dir_all(&work);
}
