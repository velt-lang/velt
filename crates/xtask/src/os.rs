//! Whether a change needs the merge queue to check Windows or macOS too, or Linux is enough.
//!
//! The OS-specific code is in the runtime, the native crates, code generation and linking, the
//! `velt` command line and packages, and the parts of the standard library that talk to the OS; a
//! change there (or to the build, CI or scripts, which select everything) runs Windows in the
//! queue ([`other_os_reason`]). The front end, the tooling, the rest of the standard library, the
//! goldens, the examples and the packages behave the same everywhere nearly always: Linux checks
//! them, and the full gate on Windows and macOS once a day (`ci.yml`'s scheduled run) and before a
//! release (`release.yml`) catches the exception. Runners are the limit (15 at once, 5 of them
//! macOS), and a queue entry on every OS takes four times the machine time of one on Linux. A
//! push to `main` runs those OSes only for the build cache ([`after_merge_reason`]).
//!
//! macOS has a much narrower rule of its own ([`macos_reason`]): GitHub often can't supply a macOS
//! runner, and a job no runner picks up fails its queue entry after 40-50 minutes with no test
//! failing. So macOS blocks a merge only when the change touches code that really can differ
//! there. What that gives up: a break only macOS shows in any other code (`velt_loader`, most of
//! `veltc`, a dependency update, CI itself) appears in the scheduled run, after the merge, not in
//! the queue.

use crate::graph::Graph;

/// Crates without OS-specific code. A crate not listed here (a new one too) counts as
/// OS-specific.
pub(crate) const PORTABLE_CRATES: &[&str] = &[
    "velt_common",
    "velt_syntax",
    "velt_sema",
    "velt_vir",
    "velt_opt",
    "velt_fmt",
    "velt_lsp",
    "velt_doc",
    "velt_tscompat",
    "velt_lint",
    "velt_gpu_check",
];

/// Paths outside `crates/` whose behavior differs by OS: the parts of the standard library that
/// talk to the OS, and the standard library's `velt test` suites, which run servers, sockets and
/// files (#1892).
const OS_SPECIFIC_PATHS: &[&str] = &[
    "std/fs/",
    "std/host/",
    "std/native/",
    "std/net/",
    "std/os/",
    "std/process/",
    "std/prelude/timers.velt",
    "std/task/",
    "std/test/",
    "std/time/",
    "tests/std/",
    // `velt`, its package manager and the launcher: processes, file locks, the terminal, paths.
    "packages/velt-cli/",
    "packages/velt-launcher/",
    "packages/vpm/",
];

/// Why Windows must be checked too, or `None` when Linux is enough. `full` is whether the paths
/// select everything (build, CI and script changes). macOS has its own rule, [`macos_reason`].
pub fn other_os_reason(graph: &Graph, paths: &[String], full: bool) -> Option<String> {
    if full {
        return Some("the change selects every check".into());
    }
    for path in paths {
        if let Some(rest) = path.strip_prefix("crates/") {
            let dir = rest.split('/').next().unwrap_or(rest);
            match graph.dirs.get(dir) {
                Some(name) if PORTABLE_CRATES.contains(&name.as_str()) => {}
                Some(name) => return Some(format!("{name} has OS-specific code")),
                None => return Some(format!("{path}: unknown crate")),
            }
        } else if OS_SPECIFIC_PATHS.iter().any(|p| path.starts_with(p)) {
            return Some(format!("{path} can behave differently by OS"));
        }
    }
    None
}

/// Paths that can really behave differently on macOS: the code with a macOS branch, or whose Unix
/// code meets a different kernel, C library or file system there, and the arm64 code, which of the
/// queue's runners only macOS runs. Code under `cfg(unix)` that does the same on both needs no
/// entry: Linux checks it. A new file with a macOS branch needs one.
pub(crate) const MACOS_PATHS: &[&str] = &[
    // The archive native programs link: mimalloc built for each OS, the compiler helpers.
    "crates/velt_support/",
    // Linking and the toolchain: ld64, the SDK kit, the archives' target names.
    "crates/velt_link/",
    "crates/velt_toolchain/",
    // Code generation: Mach-O objects, symbol names, thread locals, unwinding, the arm64 ABI.
    "crates/velt_codegen_cl/",
    "crates/velt_codegen_llvm/",
    // Where each OS's C library keeps `errno`, C calls' arm64 lowering, and arm64's vector code.
    "crates/velt_vir/src/c_abi.rs",
    "crates/velt_vir/src/lower/c_call.rs",
    "crates/velt_vir/src/simd/",
    "std/simd/",
    // Native libraries are linked with Apple's flags and named `.dylib`.
    "crates/vpm/src/native/",
    // The files of the portable crates and of `veltc` that have a macOS branch.
    "crates/velt_fmt/src/print/thread_cpu.rs",
    "crates/velt_sema/tests/common/process_work.rs",
    "crates/veltc/src/commands/doctor.rs",
    "crates/veltc/src/dev/fault_unix.rs",
    "crates/veltc/src/dev/handover/unix.rs",
    "crates/veltc/src/dev/supervisor.rs",
    "crates/veltc/src/generate/process.rs",
    "crates/veltc/tests/debugger.rs",
    "crates/veltc/tests/install_layout.rs",
    // The standard library where it talks to the OS, and its suites of servers, sockets and files.
    "std/fs/",
    "std/host/",
    "std/native/",
    "std/net/",
    "std/os/",
    "std/process/",
    "std/prelude/timers.velt",
    "std/task/",
    "std/time/",
    "tests/std/",
    // Packages with a macOS branch, or tests of file paths: `/tmp` and `/var` are symbolic links
    // on macOS, so `realpath` answers differently from Linux there.
    "packages/http-server/src/files/",
    "packages/http-server/tests/files.test.velt",
    "packages/http-server/tests/connections.test.velt",
    // `velt`, its package manager and the launcher: processes, file modes, links, the terminal.
    "packages/velt-cli/",
    "packages/velt-launcher/",
    "packages/vpm/",
];

/// Why macOS must be checked too, or `None` when it can wait for the scheduled run. Unlike
/// [`other_os_reason`] this asks only about the paths, not whether they select everything: the
/// build, CI, the scripts and the lockfile alone don't start a macOS job, and that includes the
/// macOS steps of `.github/actions/setup`. Documentation never does.
pub fn macos_reason(paths: &[String]) -> Option<String> {
    paths
        .iter()
        .filter(|p| !p.ends_with(".md"))
        .find(|p| MACOS_PATHS.iter().any(|m| p.starts_with(m)))
        .map(|p| format!("{p} can behave differently on macOS"))
}

/// Files that key or fill the build cache (Swatinem/rust-cache in `.github/actions/setup`): the
/// toolchain and the dependencies. Only the pushes to `main` save the cache. A dependency change
/// reaches `Cargo.lock`. Once #1135 C5 keys the cache by `rust-toolchain.toml` and `Cargo.lock`'s
/// external packages only, an edit to a `Cargo.toml` alone changes nothing the cache holds; until
/// then such an edit changes the key without refreshing the Windows and macOS caches.
const CACHE_INPUTS: &[&str] = &[
    "Cargo.lock",
    "rust-toolchain.toml",
    ".cargo/",
    ".github/actions/setup/",
];

/// Why the whole gate runs on Windows and macOS right after a change lands on `main`, or `None`
/// when it can wait for `ci.yml`'s scheduled run. On the push, `cargo xtask affected --base
/// HEAD^1` plans the same change the queue planned (the queue tests each entry on its `base_sha`,
/// which becomes `HEAD^1` on `main`). The gate runs when the change touches the toolchain or the
/// dependencies: the run refreshes the Windows and macOS build caches, which only runs on `main`
/// save.
pub fn after_merge_reason(paths: &[String]) -> Option<String> {
    paths
        .iter()
        .find(|p| CACHE_INPUTS.iter().any(|c| p.starts_with(c)))
        .map(|p| format!("{p} changed: refresh the build cache"))
}

/// The host side of the WebAssembly goldens: what finds and runs the tools that turn a program
/// into a `.wasm` module and run it. The module is the same on every OS (the guest: the
/// archive of velt_support, the WebAssembly code generation, std, the goldens); what differs by
/// OS is only the host's tooling: the paths and `.exe` names of LLVM's `opt`/`llc` and of
/// `rust-lld` (`VELT_LLVM_BIN` on Windows, Homebrew's LLVM on macOS), the wasi-libc in the
/// toolchain, how wasmtime and node are started, and the test that drives them all. The pinned
/// toolchain (and its configuration) ships those tools per host. A change here runs the
/// WebAssembly goldens on Windows and macOS too, when the queue checks that OS
/// ([`other_os_reason`], [`macos_reason`]); any other WebAssembly change runs them on Linux only,
/// and the nightly's `wasm-goldens` runs them on every OS.
pub(crate) const WASM_HOST_PATHS: &[&str] = &[
    "rust-toolchain.toml",
    ".cargo/",
    "crates/velt_link/src/wasm.rs",
    "crates/velt_codegen_llvm/src/llc.rs",
    "crates/veltc/src/commands/wasm.rs",
    "crates/veltc/tests/wasm_goldens.rs",
    "crates/veltc/tests/wasm_tools/",
    // WebAssembly's archive, made with the host's `llvm-ar` (its paths and command-line limit).
    "crates/velt_support/build.rs",
];

/// Why the merge queue runs the WebAssembly goldens on the other OSes it checks, or `None` when
/// Linux is enough ([`WASM_HOST_PATHS`]). Documentation never counts.
pub fn wasm_host_reason(paths: &[String]) -> Option<String> {
    paths
        .iter()
        .filter(|p| !p.ends_with(".md"))
        .find(|p| WASM_HOST_PATHS.iter().any(|w| p.starts_with(w)))
        .map(|p| format!("{p} runs WebAssembly's host tools"))
}

/// The runners the merge queue checks on: Linux always (first), the others when a change needs
/// them ([`other_os_reason`], [`macos_reason`]).
pub const QUEUE_OSES: &[&str] = &["ubuntu-latest", "windows-latest", "macos-latest"];

/// How many jobs check the goldens in parallel on each OS in the merge queue
/// (.github/workflows/queue-goldens.yml), after one job built them. macOS gets two: in one job its
/// goldens grew to the job's 30-minute limit (2026-10). With 5 macOS runners for everything, more
/// shards would let queue entries starve each other: when its two shards reached 63 minutes
/// (2026-11-30), their time limit went up instead (queue-goldens.yml), as the train's `check`
/// jobs end later anyway. Linux gets six: with two, a shard's goldens (about 38 minutes) and its
/// half of the VIR identity (about 18) outgrew the job's limit on a ten-PR train (2026-11-20);
/// with three, a shard's goldens took 65 to 78 minutes and its third of the VIR identity about 5,
/// and two shards reached the job's 80-minute limit with every golden passed (2026-12-17): six
/// give each about 45 minutes. Windows gets four: with three, a shard's goldens reached 31 to 33
/// minutes and, with the whole VIR identity's share, the job's 55-minute limit (2026-11-23).
/// Neither Linux nor Windows runners are the scarce ones.
/// Every runner in [`QUEUE_OSES`] needs an entry: the workflow fails when an OS has no shards.
pub const GOLDEN_SHARDS: &[(&str, usize)] = &[
    ("ubuntu-latest", 6),
    ("windows-latest", 4),
    ("macos-latest", 2),
];

/// How many jobs check the WebAssembly goldens (crates/veltc/tests/wasm_goldens.rs) in parallel
/// on each OS, in the merge queue when a change touches WebAssembly code (on Windows and macOS
/// only for its host side, [`WASM_HOST_PATHS`]) and in the nightly, from
/// the build of the goldens' job (.github/workflows/queue-goldens.yml). They take about as long
/// as all the other tests together. The test splits them into 16 functions, which the shards
/// share. macOS had two shards until their test runs reached 25 minutes and the slower job its
/// 40-minute limit (2026-11-22); so had Linux, until its slower job took 37 of the 40 minutes on
/// main and a change that made each golden's build about 5% slower went over (2026-11-29).
/// Windows has eight: with four, its jobs' test runs took 42 to 53 minutes of the 60 (the
/// nightly of 2026-12-19), and its runners are not the scarce ones. Every runner in
/// [`QUEUE_OSES`] needs an entry, as for [`GOLDEN_SHARDS`].
pub const WASM_SHARDS: &[(&str, usize)] = &[
    ("ubuntu-latest", 4),
    ("windows-latest", 8),
    ("macos-latest", 4),
];

/// How many jobs run the unit and integration tests in parallel on each OS in the after-merge
/// gate (.github/workflows/main-gate.yml, `VELT_TEST_SHARD`; the queue's are
/// `queue_checks::TEST_SHARDS`): each builds and runs every n-th
/// test (nextest's `--partition slice:<i>/<n>`), and the first also lints and
/// runs the steps that aren't nextest tests (doctests, `velt fmt`, std-lint, the VS Code
/// extension, the smoke test). On one 4-vCPU Windows runner the tests took 48 to 63 minutes
/// (2026-11-23), after a build of 13 to 22. macOS gets two: its runners are the scarce ones, and
/// with its golden build and two golden shards that is all five of them.
pub const TEST_SHARDS: &[(&str, usize)] = &[
    ("ubuntu-latest", 2),
    ("windows-latest", 3),
    ("macos-latest", 2),
];

/// The after-merge gate's test shards (`VELT_TEST_SHARD` values) on each of the runners `oses`,
/// as [`golden_shards_json`] gives the goldens'.
pub fn test_shards_json(oses: &[&str]) -> String {
    shards_json(TEST_SHARDS, oses)
}

/// The queue's golden shards (`VELT_GOLDEN_SHARD` values) on each of the runners `oses`, as a
/// JSON object: `{"ubuntu-latest":["1/6",…,"6/6"],…}`. A runner without a [`GOLDEN_SHARDS`] entry
/// gets none, which fails the queue (never a silent skip of its goldens).
pub fn golden_shards_json(oses: &[&str]) -> String {
    shards_json(GOLDEN_SHARDS, oses)
}

/// The WebAssembly goldens' shards (`VELT_WASM_SHARD` values) on each of the runners `oses`, as
/// [`golden_shards_json`] gives the goldens'.
pub fn wasm_shards_json(oses: &[&str]) -> String {
    shards_json(WASM_SHARDS, oses)
}

fn shards_json(table: &[(&str, usize)], oses: &[&str]) -> String {
    let mut entries = vec![];
    for os in oses {
        let Some(&(_, n)) = table.iter().find(|(name, _)| name == os) else {
            continue;
        };
        let shards: Vec<String> = (1..=n).map(|i| format!("\"{i}/{n}\"")).collect();
        entries.push(format!("\"{os}\":[{}]", shards.join(",")));
    }
    format!("{{{}}}", entries.join(","))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_os_gets_its_shards() {
        assert_eq!(
            golden_shards_json(&["ubuntu-latest"]),
            r#"{"ubuntu-latest":["1/6","2/6","3/6","4/6","5/6","6/6"]}"#
        );
        let all = golden_shards_json(QUEUE_OSES);
        let total: usize = GOLDEN_SHARDS.iter().map(|(_, n)| n).sum();
        assert_eq!(all.matches('/').count(), total);
        assert!(
            all.contains(r#""windows-latest":["1/4","2/4","3/4","4/4"]"#),
            "{all}"
        );
        assert!(all.contains(r#""macos-latest":["1/2","2/2"]"#), "{all}");
        assert_eq!(golden_shards_json(&["other"]), "{}");
        assert_eq!(golden_shards_json(&[]), "{}");
    }

    #[test]
    fn every_queue_os_has_at_least_one_golden_shard() {
        for table in [GOLDEN_SHARDS, WASM_SHARDS, TEST_SHARDS] {
            for os in QUEUE_OSES {
                let n = table.iter().find(|(name, _)| name == os).map(|e| e.1);
                assert!(n.is_some_and(|n| n >= 1), "{os} has no shards");
            }
        }
    }

    #[test]
    fn the_webassembly_goldens_get_shards_of_their_own() {
        let all = wasm_shards_json(QUEUE_OSES);
        assert!(
            all.contains(r#""windows-latest":["1/8","2/8","3/8","4/8","5/8","6/8","7/8","8/8"]"#),
            "{all}"
        );
        assert!(
            all.contains(r#""macos-latest":["1/4","2/4","3/4","4/4"]"#),
            "{all}"
        );
        assert_eq!(
            wasm_shards_json(&["ubuntu-latest"]),
            r#"{"ubuntu-latest":["1/4","2/4","3/4","4/4"]}"#
        );
        assert_eq!(wasm_shards_json(&["other"]), "{}");
    }

    #[test]
    fn the_after_merge_tests_get_shards_on_every_os() {
        let all = test_shards_json(QUEUE_OSES);
        assert!(
            all.contains(r#""windows-latest":["1/3","2/3","3/3"]"#),
            "{all}"
        );
        assert!(all.contains(r#""macos-latest":["1/2","2/2"]"#), "{all}");
        assert!(all.contains(r#""ubuntu-latest":["1/2","2/2"]"#), "{all}");
        assert_eq!(test_shards_json(&[]), "{}");
    }
}
