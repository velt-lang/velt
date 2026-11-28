//! The goldens on WebAssembly: every `tests/golden/{m1,m2,m3,m4,lang}/*.velt` with a `.out`
//! file, except the ones using sockets or threads-only features (see [`UNSUPPORTED`]) and the
//! ones marked `// requires: unix` or `// requires: windows` ([`needs_an_os`]), built
//! with `--target wasm32-wasip1` (debug and `--release`) and run under wasmtime by
//! `velt run`, must print exactly that output and exit with its `.code` (default 0). The M1, M2
//! and M3 (async) goldens, and lang's views_table and views_table_async, also run as browser
//! modules (`wasm32-unknown-unknown`) through the JS glue under node, in the turns it drives.
//!
//! Needs the rustup targets (`rustup target add wasm32-wasip1 wasm32-unknown-unknown`), LLVM's
//! `opt`/`llc` (`rustup component add llvm-tools`), wasmtime and node; each part is skipped with
//! a note when its tools are missing. Filter with `VELT_GOLDEN=<substring>` (several separated
//! by `,`). With `VELT_RT_WASM_PREBUILT=1` (CI's shards, which run this test from an archive of
//! another job's build: crates/xtask/src/golden_archive.rs) the runtime libraries are already
//! built, and a missing tool fails the test instead of skipping it.
//!
//! The wasm32-wasip1 goldens are split into [`SHARDS`] test functions (every `SHARDS`-th file
//! of the sorted list), so the test runner spreads them over its threads with everything else
//! instead of one test running them all at the end.

mod no_window;
mod wasm_tools;
mod work_dir;

/// The command-line arguments on both WebAssembly targets.
#[path = "wasm_goldens/args.rs"]
mod args;

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use wasm_tools::{build_runtime, copy_dir, for_node, missing_tools, root};

/// Goldens that cannot run on WebAssembly: the runtime has no sockets (nor `velt/http`), and a
/// shared promise settling resumes its waiters at the executor's next step instead of queueing
/// them as microtasks, so `.then` callbacks and `queueMicrotask` jobs around a `resolve` called
/// later do not keep Node's order (https://veltlang.com/docs/reference/async/).
const UNSUPPORTED: &[&str] = &[
    // wasm's race is still the runtime's, which orders its losers' steps differently from Node
    // (#3077).
    "promise_race_array_mixed",
    // Known to fail on every target (#3079; this runner doesn't read golden_known_failing.txt);
    // on wasm the race is still the runtime's (#3077).
    "promise_race_running_call",
    "tcp_echo",
    "http_server",
    "console_std_handles",
    "await_order_resolve",
    "promise_shared_inflight",
    "promise_shared_orphan",
    "promise_shared_orphan_task",
    "promise_shared_sync_main",
    "promise_shared_sync_main_module",
    // A shared promise settling resumes its waiters at the executor's next step (the order of
    // the log), and a converted promise's rejection is reported as its own (no views, #1682).
    "promise_identity_bounded",
    "promise_identity_converted_rejects",
    "promise_identity_defer",
    "promise_identity_defer_rejects",
    "promise_identity_defer_twice",
    "promise_identity_rejection",
    "promise_widen_compare",
    // The combinators of the executor in Velt settle in the microtask Node runs for their
    // deciding input, and a promise `resolve` settled resumes its one waiter in the microtask
    // `resolve` queued; wasm's executor is still the runtime's, which keeps the steps it had.
    "promise_all_settled_resolver_ticks",
    "promise_combinator_ticks_pending",
    "promise_combinator_ticks_settled",
    "promise_combinator_ticks_stored",
    "promise_shared_resolve_ticks",
    // wasm's race is still the runtime's (#3077).
    "promise_race_inline_children_order",
    // A combinator handles the later rejections of shared and converted inputs in the executor
    // in Velt (#4158); wasm's executor is still the runtime's, which reports them.
    "promise_all_shared_later_rejection",
    "promise_all_shared_spawned_rejection",
    "promise_all_converted_later_rejection",
    // The executor in Velt gives up a promise nobody can settle and nobody holds; wasm's is
    // still the runtime's, which keeps it parked (#3247).
    "promise_abandoned_freed",
    // The same for a spawned task parked on such a promise (#3126).
    "task_parked_freed",
    // wasm's executor is still the runtime's, whose `yieldNow()` wakes at once instead of taking
    // its turn after the microtasks queued before it, as the executor in Velt does (#3307).
    "yield_now_order",
    "yield_now_immediates",
    "yield_now_due_sleep",
    "yield_now_turn_passed",
    // Nests 2,000 generators, which a native debug build holds in its 8 MiB stack (#2048); the
    // WebAssembly stacks overflow.
    "deep_generator_frames",
];
/// Goldens that need a file system (not available to browser modules).
const NEEDS_FS: &[&str] = &["fs"];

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

/// Whether the golden's first lines say `// requires: unix` or `// requires: windows`, which
/// tests/golden.rs skips on the other OS: WebAssembly is neither (no unwinding, so no
/// `catchPanic`; no POSIX or Win32 functions).
fn needs_an_os(file: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(file) else {
        return false;
    };
    text.lines()
        .take(20)
        .filter_map(|l| l.trim().strip_prefix("// requires:"))
        .flat_map(str::split_whitespace)
        .any(|w| w == "unix" || w == "windows")
}

#[test]
fn a_golden_that_needs_an_os_is_skipped() {
    let dir = std::env::temp_dir().join(format!("velt-wasm-requires-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let cases = [
        ("unix.velt", "// requires: unix\nconsole.log(1);\n", true),
        (
            "windows.velt",
            "// requires: windows\nconsole.log(1);\n",
            true,
        ),
        (
            "crlf.velt",
            "// requires: unix\r\nconsole.log(1);\r\n",
            true,
        ),
        (
            "symlinks.velt",
            "// requires: symlinks\nconsole.log(1);\n",
            false,
        ),
        ("plain.velt", "console.log(1);\n", false),
    ];
    for (name, text, skipped) in cases {
        let p = dir.join(name);
        std::fs::write(&p, text).unwrap();
        assert_eq!(needs_an_os(&p), skipped, "{name}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Run one golden; `Err` describes the mismatch.
fn check(file: &Path, target: &str, mode: Option<&str>, work: &Path) -> Result<(), String> {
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

/// Run every (file, mode) pair on `threads` threads. Each pair builds in a directory of its own,
/// removed afterwards: a build never overwrites a module that has just run (on Windows a file
/// that was just in use can stay locked for a moment), whether it is the other mode of the same
/// program or a program with the same name from another directory.
fn run_all(
    files: &[PathBuf],
    target: &str,
    modes: &[Option<&str>],
    work: &Path,
    threads: usize,
) -> Vec<String> {
    let jobs: Vec<(&PathBuf, Option<&str>)> = files
        .iter()
        .flat_map(|f| modes.iter().map(move |m| (f, *m)))
        .collect();
    let next = Mutex::new(jobs.into_iter().enumerate());
    let failures = Mutex::new(vec![]);
    std::thread::scope(|s| {
        for _ in 0..threads {
            let (next, failures) = (&next, &failures);
            s.spawn(move || loop {
                let Some((i, (file, mode))) = next.lock().unwrap().next() else {
                    break;
                };
                let dir = work.join(format!("j{i}"));
                let _ = std::fs::remove_dir_all(&dir);
                std::fs::create_dir_all(&dir).expect("work dir");
                let result = check(file, target, mode, &dir);
                let _ = std::fs::remove_dir_all(&dir);
                if let Err(e) = result {
                    failures.lock().unwrap().push(e);
                }
            });
        }
    });
    failures.into_inner().unwrap()
}

/// How many test functions share the wasm32-wasip1 goldens.
const SHARDS: usize = 8;

/// The wasm32-wasip1 goldens: every file with an `.out` in these directories,
const WASI_DIRS: &[&str] = &["m1", "m2", "m3", "m4", "lang"];
/// and these of `std/`: the SIMD programs, whose vectors are WebAssembly `v128` values there,
/// the std code written with them, `random` (its seed is WASI's, through wasi-libc),
/// `crypto`, `crypto_random_int` and `uuid` (the OS's random bytes are WASI's too,
/// std/lang/random/os_wasi.velt), `clock_reads` (the clocks are WASI's too),
/// `fs_mapped_file_portable`, `fs_mapped_counted_portable` and `fs_mapped_copy_targets` (a
/// `MappedFile` is memory of its own there), `fs_rename_copy`, `fs_links_errors`, `fs_symlinks`
/// and `fs_copy_mode` (renaming, copying with Node's modes, and links are wasi-libc's calls,
/// std/fs/paths/wasi.velt, with Node's errors from WASI's errno numbers; the links not on
/// Windows hosts, [`WASI_STD_NOT_ON_WINDOWS_HOSTS`]), and two ephemeron caches, whose trials call between std's weak core and the
/// compiler's glue.
const WASI_STD: &[&str] = &[
    "bytes_search",
    "clock_reads",
    "crypto",
    "crypto_random_int",
    "fs_copy_mode",
    "fs_links_errors",
    "fs_mapped_copy_targets",
    "fs_mapped_counted_portable",
    "fs_mapped_file_getters",
    "fs_mapped_file_portable",
    "fs_rename_copy",
    "fs_symlinks",
    "half_dot",
    "half_dot_bf16_lengths",
    "half_dot_bf16_lengths_short",
    "half_dot_lengths",
    "half_dot_lengths_short",
    "random",
    "simd_aes",
    "simd_any",
    "simd_dot",
    "simd_dot_i8_lengths",
    "simd_dot_i8_lengths_short",
    "simd_floats",
    "simd_generic",
    "simd_half_arith",
    "simd_half_convert",
    "simd_half_dot",
    "simd_half_fits_pair",
    "simd_half_index_range",
    "simd_half_lane_range",
    "simd_half_load_range",
    "simd_half_narrow_nan",
    "simd_half_sweep",
    "simd_half_fma",
    "simd_half_types",
    "simd_ints",
    "simd_lane_range",
    "simd_load_range",
    "simd_mul_add",
    "simd_names",
    "simd_positions",
    "simd_sha",
    "simd_shuffle",
    "simd_store_range",
    "simd_values",
    "typed_arrays_basic",
    "typed_arrays_edges",
    "utf8_valid",
    "uuid",
    // The weak core in std calls trace glue, which calls the core's `visit` back: an indirect
    // call whose signature must match on wasm32 (#3145).
    "weakmap_ephemeron",
    "weakmap_nested",
];

/// The ones of [`WASI_STD`] left out where the host is Windows: wasmtime's `path_symlink` there
/// picks a file or a directory link by reading the target's metadata relative to the preopened
/// directory instead of the link's directory, so a relative target next to the link
/// (`symlink("a.txt", "dir/link")`) and a dangling one are `ENOENT`, and a target that happens
/// to exist at the preopen's root is linked as given. std passes the target as it is; Windows'
/// native goldens run both.
const WASI_STD_NOT_ON_WINDOWS_HOSTS: &[&str] = &["fs_links_errors", "fs_symlinks"];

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

/// Runs one shard of the wasm32-wasip1 goldens, debug and `--release`.
fn wasi_shard(shard: usize) {
    if let Some(missing) = missing_tools("wasm32-wasip1", "wasmtime") {
        eprintln!("note: {missing} not available; skipping the wasm32-wasip1 goldens");
        return;
    }
    let root = root();
    build_runtime(&root, "wasm32-wasip1");
    let mut files = programs(&root, WASI_DIRS, UNSUPPORTED, None);
    let host_skip: &[&str] = if cfg!(windows) {
        WASI_STD_NOT_ON_WINDOWS_HOSTS
    } else {
        &[]
    };
    files.extend(programs(&root, &["std"], host_skip, Some(WASI_STD)));
    files.sort();
    let files = shard_of(&files, shard);
    // A directory of this process's own: shards run at the same time, and a path that a
    // crashed earlier run may still hold is never reused.
    let work = work_dir::work_dir(&root, "golden-work-wasi")
        .join(format!("shard{shard}-{}", std::process::id()));
    let failures = run_all(
        &files,
        "wasm32-wasip1",
        &[None, Some("--release")],
        &work,
        2,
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
}

/// The shards together run every wasm32-wasip1 golden exactly once.
#[test]
fn wasmtime_shards_cover_every_golden_once() {
    assert_eq!(SHARD_TESTS, (0..SHARDS).collect::<Vec<_>>());
    let root = root();
    let files = programs(&root, WASI_DIRS, UNSUPPORTED, None);
    let mut sharded: Vec<PathBuf> = (0..SHARDS).flat_map(|s| shard_of(&files, s)).collect();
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
}

#[test]
fn goldens_in_the_browser_glue() {
    if let Some(missing) = missing_tools("wasm32-unknown-unknown", "node") {
        eprintln!("note: {missing} not available; skipping the wasm32-unknown-unknown goldens");
        return;
    }
    let root = root();
    build_runtime(&root, "wasm32-unknown-unknown");
    let skip: Vec<&str> = UNSUPPORTED.iter().chain(NEEDS_FS).copied().collect();
    let mut files = programs(&root, &["m1", "m2", "m3"], &skip, None);
    // A program with views: the lock of std's table of views calls no C function here.
    files.extend(programs(
        &root,
        &["lang"],
        &[],
        Some(&["views_table", "views_table_async"]),
    ));
    let work = work_dir::work_dir(&root, "golden-work-web");
    let failures = run_all(&files, "wasm32-unknown-unknown", &[None], &work, 4);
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
        if let Err(e) = check(&file, "wasm32-unknown-unknown", mode, &work) {
            panic!("{e}");
        }
    }
    let _ = std::fs::remove_dir_all(&work);
}

/// Async host functions and the turns the host drives (rt_abi_async.md §1.4, §2.5) under node:
/// tests/wasm_host_async/main.velt awaits host promises of every result type, a rejection as an
/// `IoError`, promises settled out of order and interleaved with timers, drops a disposable and
/// a `HostRef` held across awaits, and sleeps while the host's event loop runs (host.mjs counts
/// its ticks); uncaught.velt ends with a rejection nothing catches after it waited; ends.velt,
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
