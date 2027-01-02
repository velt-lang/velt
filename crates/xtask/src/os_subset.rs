//! What Windows and macOS check in a merge train (and the merge queue): the whole gate when the
//! change touches an OS layer ([`os_layer_reason`]), otherwise only the tests and goldens that can
//! behave differently there ([`Plan::os_subset`]). Linux always checks everything, and the
//! scheduled run checks everything on Windows and macOS once a day (ci.yml), so a break only those
//! OSes show in other code surfaces the next morning, with the commits since that OS last passed
//! (.github/actions/main-failure).
//!
//! The data:
//! - [`OS_LAYERS`]: paths whose change runs everything on Windows and macOS: code generation, the
//!   runtime crates, linking, the toolchain and zig, the build scripts and the build's
//!   configuration, CI and the scripts, the parts of std that talk to the OS, and every file
//!   with an OS in its name ([`OS_MARKERS`]) or a macOS branch ([`os::MACOS_PATHS`]), and the
//!   WebAssembly goldens' host tools ([`os::WASM_HOST_PATHS`]).
//! - [`OS_CRATES`]: the crates whose tests all run.
//! - [`VELTC_TESTS`]: the families of `veltc` integration tests that run (by file name prefix).
//! - [`GOLDEN_FAMILIES`], [`OS_MODULES`] and the `// requires:` lines: the goldens that run.
//!
//! The owner's decision of 2026-12-07 ("drastic changes to speed up PR merges"): a train waited
//! hours for the five macOS runners while checking on macOS what doesn't depend on the OS.

use crate::graph::Graph;
use crate::os;
use crate::plan::{Goldens, Plan, Veltc};
use std::collections::BTreeSet;
use std::path::Path;

/// Paths (prefixes) whose change makes Windows and macOS run everything.
pub(crate) const OS_LAYERS: &[&str] = &[
    // Code generation: object formats, calling conventions, unwinding, thread locals.
    "crates/velt_codegen_cl/",
    "crates/velt_codegen_llvm/",
    // The archive programs link (mimalloc built per OS natively, compiler-rt's helpers for
    // WebAssembly).
    "crates/velt_support/",
    // Linking and the toolchain (zig, clang, the SDKs).
    "crates/velt_link/",
    "crates/velt_toolchain/",
    // The build's configuration, the dependencies, CI and the scripts (xtask plans CI).
    "rust-toolchain.toml",
    ".cargo/",
    "Cargo.lock",
    ".github/",
    "scripts/",
    "crates/xtask/",
    // The parts of std that talk to the OS.
    "std/ffi/",
    "std/fs/",
    "std/host/",
    "std/native/",
    "std/net/",
    "std/os/",
    "std/process/",
    "std/prelude/timers.velt",
    "std/task/",
    "std/time/",
    "std/arch/arm/",
    // `velt`'s linking and driver layer: the runtime it links (static or shared), the executable
    // written and renamed, the prebuilt and JIT std objects, memory limits, native libraries.
    "crates/veltc/src/link.rs",
    "crates/veltc/src/commands/build.rs",
    "crates/veltc/src/driver/memory.rs",
    "crates/veltc/src/driver/std_cache/",
    "crates/veltc/src/native/",
    // A file path as a `file:` URL (`import.meta.url`).
    "crates/velt_loader/src/import_meta.rs",
];

/// Parts of a file name that say it is for one OS (`clock_darwin.velt`, `child_win32.rs`,
/// `fault_unix.rs`): such a file runs everything on Windows and macOS. Linux-only files don't
/// count: Linux checks them.
pub(crate) const OS_MARKERS: &[&str] = &["win32", "windows", "darwin", "macos", "unix", "posix"];

/// The keys of std/imports.velt whose files only some OSes load: Windows (`win32`), macOS
/// (`darwin`), arm64, which of CI's runners only macOS runs, and the native unwinder macOS uses.
const IMPORT_KEYS: &[&str] = &["win32", "darwin", "arm64", "native"];

/// The std files that are OS layers by what they hold, with why ([`crate::graph::Graph`] reads
/// them once): std/imports.velt, which picks each OS's files; every file it names under an
/// [`IMPORT_KEYS`] key, whatever its name; and every std file that declares C functions.
pub fn std_os_files(root: &Path) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    let imports = std::fs::read_to_string(root.join("std/imports.velt")).unwrap_or_default();
    out.insert(
        "std/imports.velt".to_string(),
        "it picks each OS's files".to_string(),
    );
    for line in imports.lines().map(str::trim) {
        for (key, file) in picked(line) {
            out.insert(file, format!("std/imports.velt loads it for {key}"));
        }
    }
    let mut files = vec![];
    collect_files(root, &root.join("std"), "velt", &mut files);
    for rel in files {
        let src = std::fs::read_to_string(root.join(&rel)).unwrap_or_default();
        if src.lines().any(declares_c) {
            out.entry(rel)
                .or_insert_with(|| "it declares C functions".to_string());
        }
    }
    out
}

/// The files a line of std/imports.velt picks by an [`IMPORT_KEYS`] key: one (`win32: "./a.velt",`), or
/// those of an entry written on one line (`"#a": { win32: "./a.velt", default: "./b.velt" },`).
fn picked(line: &str) -> Vec<(&'static str, String)> {
    let inside = line.split_once('{').map_or(line, |(_, inside)| inside);
    let parts = inside.split(',').filter_map(|part| {
        let (key, file) = part.trim().split_once(':')?;
        let key = IMPORT_KEYS.iter().find(|k| **k == key)?;
        let file = file.split('"').nth(1)?;
        Some((*key, format!("std/{}", file.trim_start_matches("./"))))
    });
    parts.collect()
}

/// Why Windows and macOS check everything, or `None` when the OS-sensitive subset is enough.
/// Documentation never counts.
pub fn os_layer_reason(graph: &Graph, paths: &[String]) -> Option<String> {
    let code = paths.iter().filter(|p| !p.ends_with(".md"));
    for path in code {
        if let Some(layer) = OS_LAYERS.iter().find(|l| path.starts_with(*l)) {
            return Some(format!("{path} is an OS layer ({layer})"));
        }
        if let Some(why) = graph.std_os_files.get(path.as_str()) {
            return Some(format!("{path} is an OS layer: {why}"));
        }
        if path == "build.rs" || path.ends_with("/build.rs") {
            return Some(format!("{path} is a build script"));
        }
        if os::MACOS_PATHS.iter().any(|m| path.starts_with(m)) {
            return Some(format!("{path} has a macOS branch"));
        }
        // The WebAssembly goldens' host tools: the queue runs those goldens on Windows and macOS
        // then, from a build of every golden.
        if os::WASM_HOST_PATHS.iter().any(|w| path.starts_with(w)) {
            return Some(format!("{path} runs WebAssembly's host tools"));
        }
        let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
        if let Some(m) = OS_MARKERS.iter().find(|m| name.contains(*m)) {
            return Some(format!("{path} is for one OS ({m})"));
        }
    }
    None
}

/// The crates whose tests all run in the subset: the ones whose code differs by OS.
pub(crate) const OS_CRATES: &[&str] = &[
    "velt_build_cache",
    "velt_codegen_cl",
    "velt_codegen_llvm",
    "velt_link",
    "velt_toolchain",
    "vpm",
    "xtask",
];

/// `veltc` integration tests (crates/veltc/tests/<name>.rs) that run in the subset, by prefix of
/// their name: the scheduler and threads, the standard library's tests, files, processes,
/// standard input and output, sockets, C and the toolchain, linking and the prebuilt objects,
/// unwinding and panics, the CPU's instructions, time zones and clocks, the packages, the
/// example apps and the `velt` commands that start processes or watch files. `veltc`'s unit
/// tests run too.
pub(crate) const VELTC_TESTS: &[&str] = &[
    "allocator_memory",
    "arch_instructions",
    "c_",
    "child_",
    "clang_choice",
    "clock_origin",
    "connect_refused_fast",
    "cpu_levels",
    "debug_info",
    "debugger",
    "dev_handover",
    "dev_listeners",
    "epoch_fences",
    "example_apps",
    "fetch_idle_exit",
    "fs_",
    "heap_hooks",
    "install_layout",
    "llvm_goldens",
    "local_time_zones",
    "mapped_",
    "module_state_races",
    "native_boundary",
    "package_builds",
    "packages",
    "panic_locations",
    "prebuilt_",
    "process_argv",
    "reload",
    "simd_",
    "start_up_baseline",
    "static_atomics",
    "std_afd_lost_poll",
    "std_mutex_parked",
    "std_scheduler",
    "std_simd_import",
    "std_tests",
    "stdin_",
    "stdout_",
    "test_runner",
    "thread_local_ids",
    // The warm-up an installer starts in the background leaves std's unit.
    "units_build_auto",
    "unwinding",
    "workers",
    "zig_clang",
];

/// Goldens that run in the subset, by a part of their path (`VELT_GOLDEN`'s matching): files, sockets and HTTP, processes, the OS
/// and the host, standard output, timers and clocks, threads, tasks and atomics, panics and
/// uncaught errors (unwinding), SIMD (arm64 on macOS), C declarations, allocations past the
/// memory there is (`_past_memory`), file URLs (`import_meta`), the C library's collation
/// (`locale_compare`), and the example apps (native packages).
pub(crate) const GOLDEN_FAMILIES: &[&str] = &[
    "examples/",
    "tests/golden/async_dispatch/",
    "tests/golden/bugs/",
    "_past_memory",
    "tests/golden/lang/declare_c",
    "tests/golden/lang/import_meta",
    "tests/golden/lang/locale_compare",
    "tests/golden/lang/mutex_",
    "tests/golden/lang/panic_",
    "tests/golden/lang/print_",
    "tests/golden/lang/process_",
    "tests/golden/lang/rwlock_",
    "tests/golden/lang/simd_",
    "tests/golden/lang/spawn_",
    "tests/golden/lang/timer_",
    "tests/golden/lang/uncaught_",
    "tests/golden/m4/",
    "tests/golden/std/abort_signal_timeout_",
    "tests/golden/std/atomic_",
    "tests/golden/std/catch_panic_",
    "tests/golden/std/child_",
    "tests/golden/std/clock_",
    "tests/golden/std/concurrent_",
    "tests/golden/std/console_",
    "tests/golden/std/env_",
    "tests/golden/std/epoch_",
    "tests/golden/std/fetch_",
    "tests/golden/std/fs_",
    "tests/golden/std/heap_",
    "tests/golden/std/host_",
    "tests/golden/std/http_server/",
    "tests/golden/std/native_",
    "tests/golden/std/net_",
    "tests/golden/std/os_",
    "tests/golden/std/performance_",
    "tests/golden/std/process_",
    "tests/golden/std/random_",
    "tests/golden/std/rwlock_",
    "tests/golden/std/simd_",
    "tests/golden/std/sleeps_",
    "tests/golden/std/spawn_",
    "tests/golden/std/stdout_",
    "tests/golden/std/sync_",
    "tests/golden/std/task_",
    "tests/golden/std/thread_",
    "tests/golden/std/ticker_",
    "tests/golden/std/timer_",
    "tests/golden/std/timers_",
    "tests/golden/std/udp_",
    "tests/golden/std/uncaught_",
];

/// A golden outside [`GOLDEN_FAMILIES`] runs in the subset too when it imports one of these std
/// modules (`from "velt/fs"`), or when it declares C functions (`declare c`) or has a
/// `// requires:` line (an OS, symbolic links).
pub(crate) const OS_MODULES: &[&str] = &[
    "dev", "ffi", "fs", "host", "io", "native", "net", "os", "process", "simd", "sync", "task",
    "test", "time",
];

/// Whether a golden's source makes it OS-sensitive ([`OS_MODULES`], `declare c`, `// requires:`).
pub fn golden_source_is_os_sensitive(src: &str) -> bool {
    let imports = OS_MODULES.iter().any(|m| {
        src.contains(&format!("from \"velt/{m}\""))
            || src.contains(&format!("from \"velt/{m}/"))
            || src.contains(&format!("from 'velt/{m}'"))
    });
    imports
        || src.lines().any(|l| {
            let l = l.trim_start();
            declares_c(l) || l.starts_with("// requires:")
        })
}

/// The goldens of the subset: [`GOLDEN_FAMILIES`], and each golden outside them whose source is
/// OS-sensitive (`files`: every golden, relative to the root, with its source).
pub fn goldens<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> BTreeSet<String> {
    let mut set: BTreeSet<String> = GOLDEN_FAMILIES.iter().map(|f| f.to_string()).collect();
    for (path, src) in files {
        let family = GOLDEN_FAMILIES.iter().any(|f| path.contains(f));
        if !family && golden_source_is_os_sensitive(src) {
            set.insert(path.to_string());
        }
    }
    set
}

/// `veltc` integration tests that run in the subset by the end of their name: the checks of the
/// VIR and LLVM IR a program lowers to, which follow the target's C calling convention and
/// layout (`push_header_vir` failed on Windows and macOS only, 2026-12-02). About 95 s in all.
pub(crate) const VELTC_TEST_SUFFIXES: &[&str] = &["_vir", "_ir", "_ir_size"];

/// The `veltc` integration tests of the subset among `binaries` (the names of
/// crates/veltc/tests/*.rs).
pub fn veltc_tests(binaries: &[String]) -> BTreeSet<String> {
    (binaries.iter())
        .filter(|b| {
            VELTC_TESTS.iter().any(|p| b.starts_with(p))
                || VELTC_TEST_SUFFIXES.iter().any(|s| b.ends_with(s))
        })
        .cloned()
        .collect()
}

/// How many jobs check the subset's goldens on each OS (`GOLDEN_SHARDS` in os.rs has the whole
/// gate's): about a sixth of the goldens. macOS has 2 because in one job they took 62 minutes, where
/// Windows' 2 took 34 and 37 (the train of 2026-12-28 19:20).
pub const SUBSET_GOLDEN_SHARDS: &[(&str, usize)] = &[
    ("ubuntu-latest", 1),
    ("windows-latest", 2),
    ("macos-latest", 2),
];

/// The golden shards of `oses` as `os::golden_shards_json` gives them, with the subset's counts
/// for every OS but Linux when `subset`.
pub fn golden_shards_json(oses: &[&str], subset: bool) -> String {
    if !subset {
        return os::golden_shards_json(oses);
    }
    let shards = |os: &str, n: usize| {
        let list: Vec<String> = (1..=n).map(|i| format!("\"{i}/{n}\"")).collect();
        format!("\"{os}\":[{}]", list.join(","))
    };
    let full = os::GOLDEN_SHARDS;
    let entries: Vec<String> = (oses.iter())
        .filter_map(|os| {
            let table = if *os == "ubuntu-latest" {
                full
            } else {
                SUBSET_GOLDEN_SHARDS
            };
            let (_, n) = table.iter().find(|(name, _)| name == os)?;
            Some(shards(os, *n))
        })
        .collect();
    format!("{{{}}}", entries.join(","))
}

/// The `$GITHUB_OUTPUT` lines: `os_scope` (`full` or `subset`: what Windows and macOS check), why,
/// and `os_extra`: the goldens and tests the change adds or edits, which the subset runs too.
pub fn github_lines(plan: &Plan) -> String {
    let extra = plan.os_extra.iter().cloned().collect::<Vec<_>>().join(",");
    match &plan.os_layers {
        Some(why) => format!("os_scope=full\nos_scope_reason={why}\nos_extra=\n"),
        None => format!("os_scope=subset\nos_scope_reason=no OS layer changed\nos_extra={extra}\n"),
    }
}

/// The environment variable that asks `--full` for the subset (`subset`), as ci.yml sets it.
pub const SCOPE_VAR: &str = "VELT_OS_SCOPE";
/// The environment variable that carries the plan's `os_extra` to the subset's jobs.
pub const EXTRA_VAR: &str = "VELT_OS_EXTRA";

/// Whether `line` declares C functions or types (`declare c`, `export declare c`).
fn declares_c(line: &str) -> bool {
    let line = line.trim_start();
    let line = line.strip_prefix("export ").unwrap_or(line).trim_start();
    line.starts_with("declare c")
}

/// What `--full` checks on Windows and macOS, as ci.yml asks through the environment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OsScope {
    /// `VELT_OS_SCOPE=subset` (set by ci.yml on Windows and macOS when the train's change touches
    /// no OS layer): [`Plan::os_subset`] instead of everything.
    pub subset: bool,
    /// `VELT_OS_EXTRA`: the goldens and tests the subset runs besides its own (`os_extra`).
    pub extra: Option<String>,
}

impl OsScope {
    /// The scope the environment asks for. Only `xtask check --full` reads it, once; the plans
    /// take it as a parameter, so a test's plan doesn't depend on the job that runs it.
    pub fn from_env() -> OsScope {
        OsScope {
            subset: std::env::var(SCOPE_VAR).as_deref() == Ok("subset"),
            extra: std::env::var(EXTRA_VAR).ok(),
        }
    }
}

/// The plan of `--full`: everything, or [`Plan::os_subset`] with `scope.subset`. With `base` (a
/// train's run: `--full --base <its base>`), what Windows and macOS check follows the changes
/// since `base` ([`os_layer_reason`]); without, they check everything.
pub fn full_plan(root: &Path, base: Option<&str>, scope: &OsScope) -> Result<Plan, String> {
    let graph = Graph::load(root)?;
    let mut plan = match scope.subset {
        true => Plan::os_subset(root, &graph, scope.extra.as_deref())?,
        false => Plan::everything("--full"),
    };
    if let Some(base) = base {
        match crate::changes::changes(root, base) {
            Ok(c) => {
                let code: Vec<String> = (c.paths.iter())
                    .filter(|p| !c.comment_only.contains(*p))
                    .cloned()
                    .collect();
                plan.os_layers = os_layer_reason(&graph, &code);
                add_changed_tests(&mut plan, root, base, &graph, &c.paths);
            }
            Err(e) => plan.os_layers = Some(e),
        }
    }
    Ok(plan)
}

/// At most this many goldens and tests a change adds or edits run in the subset besides its own;
/// a change with more checks everything on Windows and macOS (the list travels in an environment
/// variable, `VELT_OS_EXTRA`).
pub const MAX_CHANGED_TESTS: usize = 150;

/// The goldens and tests `paths` add or edit, which the subset runs too (`os_extra`): a golden
/// (any of its files: `.velt`, `.out`, `.err`, `.code`, `.stderr`) by its `.velt` path, a test
/// of `veltc` as `veltc:<binary>` (its file, or a directory of the same name), any other crate's
/// tests as `package:<name>`, std's `velt test` files as `veltc:std_tests`, and the goldens on the
/// lines `known_failing_diff` (the diff of crates/veltc/tests/golden_known_failing.txt) adds or
/// removes: fixing an OS's known failure must run it on that OS.
pub fn changed_tests(
    graph: &Graph,
    paths: &[String],
    known_failing_diff: &str,
) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for path in paths {
        let golden = path.starts_with("tests/golden/") || path.starts_with("examples/");
        let file = path.rsplit('/').next().unwrap_or(path);
        if golden && (file.starts_with('_') || path.contains("/_")) {
            // A helper module: the goldens that import it ([`resolve_changed`]).
            out.insert(format!("helper:{path}"));
        } else if golden {
            let ext = path.rsplit_once('.').map(|(_, e)| e);
            if let Some((stem, e)) = path.rsplit_once('.') {
                if ["velt", "out", "err", "code", "stderr"].contains(&e) && file != "package.velt" {
                    out.insert(format!("{stem}.velt"));
                }
            }
            // Any other file of a golden in a directory of its own (a package's manifest, a
            // module, data): every golden of that directory.
            let nested = path.matches('/').count() > 3 || path.starts_with("examples/apps/");
            if nested
                && (file == "package.velt"
                    || !matches!(ext, Some("out" | "err" | "code" | "stderr")))
            {
                if let Some((dir, _)) = path.rsplit_once('/') {
                    out.insert(format!("{dir}/"));
                }
            }
        } else if let Some(rest) = path.strip_prefix("crates/veltc/tests/") {
            let name = rest.split('/').next().unwrap_or(rest);
            // A test file, or a directory of its fixtures or modules; not a data file of its own.
            if rest.ends_with(".rs") || rest.contains('/') {
                let name = name.strip_suffix(".rs").unwrap_or(name);
                out.insert(format!("veltc:{name}"));
            }
        } else if path.starts_with("tests/std/") || path.ends_with(".test.velt") {
            out.insert("veltc:std_tests".to_string());
        } else if let Some((dir, rest)) =
            (path.strip_prefix("crates/")).and_then(|r| r.split_once('/'))
        {
            if rest.starts_with("tests/") {
                if let Some(name) = graph.dirs.get(dir) {
                    out.insert(format!("package:{name}"));
                }
            }
        }
    }
    for line in known_failing_diff.lines() {
        let changed = (line.starts_with('+') && !line.starts_with("+++"))
            || (line.starts_with('-') && !line.starts_with("---"));
        let path = line
            .get(1..)
            .unwrap_or("")
            .split_whitespace()
            .next()
            .unwrap_or("");
        if changed && path.ends_with(".velt") {
            out.insert(path.to_string());
        }
    }
    out
}

/// Adds what the change since `base` adds or edits to the subset ([`changed_tests`]), or makes
/// Windows and macOS check everything when there is too much of it.
pub fn add_changed_tests(
    plan: &mut Plan,
    root: &Path,
    base: &str,
    graph: &Graph,
    paths: &[String],
) {
    let known = "crates/veltc/tests/golden_known_failing.txt";
    let diff = match paths.iter().any(|p| p == known) {
        true => crate::changes::git(root, &["diff", "--no-color", "-U0", base, "--", known])
            .unwrap_or_default(),
        false => String::new(),
    };
    plan.os_extra = resolve_changed(root, changed_tests(graph, paths, &diff));
    plan.changed_first = crate::changed_first::entries(root, graph, paths, &plan.os_extra);
    if plan.os_extra.len() > MAX_CHANGED_TESTS && plan.os_layers.is_none() {
        plan.os_layers = Some(format!(
            "{} changed goldens and tests: more than the subset takes ({MAX_CHANGED_TESTS})",
            plan.os_extra.len()
        ));
    }
}

/// Replaces the entries [`changed_tests`] can't run by themselves with what uses them: a golden
/// helper (`helper:<path>`) by the goldens of its directory tree that name it, and a support
/// module of `veltc`'s tests (`veltc:<dir>` without a `<dir>.rs`) by the tests that declare
/// `mod <dir>;`.
pub fn resolve_changed(root: &Path, changed: BTreeSet<String>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for entry in changed {
        if let Some(helper) = entry.strip_prefix("helper:") {
            // `tests/golden/lang/_jsx_attrs/x.velt` → `_jsx_attrs`, in `tests/golden/lang`.
            let parts: Vec<&str> = helper.split('/').collect();
            let Some(i) = parts.iter().position(|p| p.starts_with('_')) else {
                continue;
            };
            let name = parts[i].trim_end_matches(".velt");
            let dir = parts[..i].join("/");
            let mut files = vec![];
            collect_goldens(root, &root.join(&dir), &mut files).unwrap_or_default();
            for f in files {
                let src = std::fs::read_to_string(root.join(&f)).unwrap_or_default();
                if src.contains(name) {
                    out.insert(f);
                }
            }
        } else if let Some(bin) = entry.strip_prefix("veltc:") {
            let tests = root.join("crates/veltc/tests");
            if tests.join(format!("{bin}.rs")).is_file() {
                out.insert(entry);
                continue;
            }
            for user in list(&tests, "rs").unwrap_or_default() {
                let src =
                    std::fs::read_to_string(tests.join(format!("{user}.rs"))).unwrap_or_default();
                if src.lines().any(|l| l.trim() == format!("mod {bin};")) {
                    out.insert(format!("veltc:{user}"));
                }
            }
        } else {
            out.insert(entry);
        }
    }
    out
}

/// Adds `VELT_OS_EXTRA`'s goldens and tests (`os_extra` of the plan, comma-separated) to the
/// subset `plan`.
fn add_extra(plan: &mut Plan, graph: &Graph, extra: &str) {
    for entry in extra.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        if let Some(bin) = entry.strip_prefix("veltc:") {
            if let Veltc::Some(set) = &mut plan.veltc {
                set.insert(bin.to_string());
            }
        } else if let Some(name) = entry.strip_prefix("package:") {
            if graph.deps.contains_key(name) {
                plan.packages.insert(name.to_string());
            }
        } else if let Goldens::Matching(set) = &mut plan.goldens {
            set.insert(entry.to_string());
        }
    }
}

/// Where a golden filter too long for an environment variable goes (Windows allows 32,767
/// characters for all of them): a file the golden test reads (`VELT_GOLDEN_FILE`).
const FILTER_FILE_OVER: usize = 4000;

/// The variable and value that select `filter`'s goldens: `VELT_GOLDEN=<filter>`, or, for a long
/// one, `VELT_GOLDEN_FILE=<file>` with one substring per line, written under `target/`.
pub fn golden_filter(root: &Path, filter: &str) -> Result<(&'static str, String), String> {
    if filter.len() <= FILTER_FILE_OVER {
        return Ok(("VELT_GOLDEN", filter.to_string()));
    }
    let file = crate::check::target_dir(root).join("golden-filter.txt");
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    std::fs::write(&file, filter.replace(',', "\n"))
        .map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(("VELT_GOLDEN_FILE", file.display().to_string()))
}

impl Plan {
    /// The subset Windows and macOS check when no OS layer changed: lint as everywhere (clippy
    /// sees `cfg(windows)` and `cfg(target_os = "macos")` code only there), the tests of
    /// [`OS_CRATES`], `veltc`'s unit tests and [`VELTC_TESTS`], the goldens [`goldens`] picks in
    /// debug and release mode, and the smoke test. No WebAssembly goldens, VIR identity, sweeps
    /// or formatting of std: they don't depend on the OS. `extra` is `VELT_OS_EXTRA`'s list
    /// ([`add_extra`]).
    pub fn os_subset(root: &Path, graph: &Graph, extra: Option<&str>) -> Result<Plan, String> {
        let mut plan = Plan::nothing();
        plan.reasons.push(
            "VELT_OS_SCOPE=subset: the OS-sensitive tests and goldens (crates/xtask/src/os_subset.rs)"
                .into(),
        );
        plan.rust = true;
        plan.os_subset = true;
        let why = "the OS-sensitive subset".to_string();
        (plan.other_os, plan.macos, plan.after_merge) =
            (Some(why.clone()), Some(why.clone()), None);
        plan.os_layers = None;
        let members: BTreeSet<&String> = graph.deps.keys().collect();
        for name in OS_CRATES {
            if !members.contains(&name.to_string()) {
                return Err(format!("os_subset.rs: {name} is not a workspace crate"));
            }
            plan.packages.insert(name.to_string());
        }
        plan.veltc = Veltc::Some(veltc_tests(&list(&root.join("crates/veltc/tests"), "rs")?));
        let mut files = vec![];
        for dir in ["tests/golden", "examples"] {
            collect_goldens(root, &root.join(dir), &mut files)?;
        }
        let sources: Vec<(String, String)> = (files.into_iter())
            .map(|rel| {
                let src = std::fs::read_to_string(root.join(&rel)).unwrap_or_default();
                (rel, src)
            })
            .collect();
        let selected = goldens(sources.iter().map(|(p, s)| (p.as_str(), s.as_str())));
        plan.goldens = Goldens::Matching(selected);
        if let Some(extra) = extra {
            add_extra(&mut plan, graph, extra);
        }
        Ok(plan)
    }
}

/// The names (without the extension) of the `ext` files in `dir`.
fn list(dir: &Path, ext: &str) -> Result<Vec<String>, String> {
    let rd = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut names: Vec<String> = (rd.flatten())
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == ext))
        .filter_map(|p| Some(p.file_stem()?.to_string_lossy().into_owned()))
        .collect();
    names.sort();
    Ok(names)
}

/// The `ext` files under `dir` (relative to `root`, `/`-separated).
fn collect_files(root: &Path, dir: &Path, ext: &str, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect_files(root, &p, ext, out);
        } else if p.extension().is_some_and(|x| x == ext) {
            if let Ok(rel) = p.strip_prefix(root) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
}

/// The goldens under `dir` (relative to `root`, `/`-separated), as the golden test finds them:
/// `.velt` files, not under or named `_…`.
fn collect_goldens(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), String> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Ok(());
    };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('_') || name == "package.velt" {
            continue;
        }
        if p.is_dir() {
            collect_goldens(root, &p, out)?;
        } else if p.extension().is_some_and(|x| x == "velt") {
            let rel = p.strip_prefix(root).map_err(|e| e.to_string())?;
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "os_subset_tests.rs"]
mod tests;
