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
    // The runtime crates (velt_rt, velt_rt_host, velt_rt_shared, velt_rt_wasm).
    "crates/velt_rt",
    // Linking, the toolchain (zig, clang, the SDKs) and the launcher.
    "crates/velt_link/",
    "crates/velt_toolchain/",
    "crates/velt_launcher/",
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
];

/// Parts of a file name that say it is for one OS (`clock_darwin.velt`, `child_win32.rs`,
/// `fault_unix.rs`): such a file runs everything on Windows and macOS. Linux-only files don't
/// count: Linux checks them.
pub(crate) const OS_MARKERS: &[&str] = &["win32", "windows", "darwin", "macos", "unix", "posix"];

/// Why Windows and macOS check everything, or `None` when the OS-sensitive subset is enough.
/// Documentation never counts.
pub fn os_layer_reason(paths: &[String]) -> Option<String> {
    let code = paths.iter().filter(|p| !p.ends_with(".md"));
    for path in code {
        if let Some(layer) = OS_LAYERS.iter().find(|l| path.starts_with(*l)) {
            return Some(format!("{path} is an OS layer ({layer})"));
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
    "velt_launcher",
    "velt_link",
    "velt_rt",
    "velt_rt_host",
    "velt_rt_shared",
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
    "cli_package",
    "clock_origin",
    "connect_refused_fast",
    "cpu_levels",
    "debug_info",
    "debugger",
    "dev_handover",
    "epoch_fences",
    "example_apps",
    "fetch_idle_exit",
    "fs_",
    "git_dependencies",
    "heap_hooks",
    "install_layout",
    "llvm_goldens",
    "local_time_zones",
    "mapped_",
    "module_state_races",
    "native_boundary",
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
    "unwinding",
    "workers",
    "zig_clang",
];

/// Goldens that run in the subset, by path prefix: files, sockets and HTTP, processes, the OS
/// and the host, standard output, timers and clocks, threads, tasks and atomics, panics and
/// uncaught errors (unwinding), SIMD (arm64 on macOS), C declarations, and the example apps
/// (native packages).
pub(crate) const GOLDEN_FAMILIES: &[&str] = &[
    "examples/",
    "tests/golden/async_dispatch/",
    "tests/golden/bugs/",
    "tests/golden/lang/declare_c",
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
    "db", "dev", "ffi", "fs", "host", "io", "native", "net", "os", "process", "simd", "sync",
    "task", "test", "time",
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
            l.starts_with("declare c") || l.starts_with("// requires:")
        })
}

/// The goldens of the subset: [`GOLDEN_FAMILIES`], and each golden outside them whose source is
/// OS-sensitive (`files`: every golden, relative to the root, with its source).
pub fn goldens<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> BTreeSet<String> {
    let mut set: BTreeSet<String> = GOLDEN_FAMILIES.iter().map(|f| f.to_string()).collect();
    for (path, src) in files {
        let family = GOLDEN_FAMILIES.iter().any(|f| path.starts_with(f));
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
/// gate's): about a sixth of the goldens. macOS gets one: its runners are the scarce ones.
pub const SUBSET_GOLDEN_SHARDS: &[(&str, usize)] = &[
    ("ubuntu-latest", 1),
    ("windows-latest", 2),
    ("macos-latest", 1),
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

/// The `$GITHUB_OUTPUT` lines: `os_scope` (`full` or `subset`: what Windows and macOS check) and
/// why.
pub fn github_lines(plan: &Plan) -> String {
    match &plan.os_layers {
        Some(why) => format!("os_scope=full\nos_scope_reason={why}\n"),
        None => "os_scope=subset\nos_scope_reason=no OS layer changed\n".into(),
    }
}

/// `VELT_OS_SCOPE=subset` (set by ci.yml on Windows and macOS when the train's change touches no
/// OS layer): `--full` checks [`Plan::os_subset`] instead of everything.
pub fn subset_requested() -> bool {
    std::env::var("VELT_OS_SCOPE").as_deref() == Ok("subset")
}

/// The plan of `--full`: everything, or [`Plan::os_subset`] with `VELT_OS_SCOPE=subset`. With
/// `base` (a train's run: `--full --base <its base>`), what Windows and macOS check follows the
/// changes since `base` ([`os_layer_reason`]); without, they check everything.
pub fn full_plan(root: &Path, base: Option<&str>) -> Result<Plan, String> {
    let mut plan = match subset_requested() {
        true => Plan::os_subset(root, &Graph::load(root)?)?,
        false => Plan::everything("--full"),
    };
    if let Some(base) = base {
        plan.os_layers = match crate::changes::changes(root, base) {
            Ok(c) => {
                let code: Vec<String> = (c.paths.into_iter())
                    .filter(|p| !c.comment_only.contains(p))
                    .collect();
                os_layer_reason(&code)
            }
            Err(e) => Some(e),
        };
    }
    Ok(plan)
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
    /// or formatting of std: they don't depend on the OS.
    pub fn os_subset(root: &Path, graph: &Graph) -> Result<Plan, String> {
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
