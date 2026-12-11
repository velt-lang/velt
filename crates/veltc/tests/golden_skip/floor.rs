//! What every golden's key shares: everything below the VIR that its build and run read (the
//! backends, the linker, the runtime and how they are built, the toolchain the link calls), the
//! machine and the environment, and this test's own code. A change to any of it runs every golden
//! again. The front end (parser, checker, lowering, optimizer) and std are left out: what they
//! give the backend is in each build's own key (`velt`'s `VELT_VIR_KEY_OUT`,
//! crates/veltc/src/driver/vir_key.rs).

use std::path::Path;

use velt_build_cache::KeyHasher;

/// The checkout's files whose code runs after a build's key is taken, or is linked into the
/// program, each with what is left out of it: whole crates (but their `tests/` and `benches/`,
/// which no program links) less the parts only the front end runs, and files. What isn't left out
/// is in, so a file added to these crates counts until it is listed as the front end's. A path
/// that does not exist is hashed as missing.
const BELOW_VIR: &[(&str, &[&str])] = &[
    // The runtime the program links, and what it is built from.
    ("crates/velt_support", &[]),
    ("crates/velt_rt", &[]),
    ("crates/velt_rt_shared", &[]),
    // The backends, and what they call: the VIR's types and helpers but lowering (whose output
    // the key holds), the CPU features but the hook table and std's modules (which the
    // optimizer and the std caches read before the key, whose objects it hashes).
    ("crates/velt_codegen_cl", &[]),
    ("crates/velt_codegen_llvm", &[]),
    ("crates/velt_vir", &["src/lower", "src/tests"]),
    (
        "crates/velt_common",
        &[
            "src/std_hooks",
            "src/std_hooks.rs",
            "src/std_hooks_tests.rs",
            "src/std_modules.rs",
            "src/hook_sig.rs",
            "src/hook_demand.rs",
        ],
    ),
    // The link, the toolchain it finds, the build cache objects come from.
    ("crates/velt_link", &[]),
    ("crates/velt_toolchain", &[]),
    ("crates/velt_http", &[]),
    ("crates/velt_build_cache", &[]),
    // `velt` but what runs before the key (the check, lowering, the std caches) and the commands
    // that build no program.
    (
        "crates/veltc",
        &[
            "src/driver.rs",
            "src/driver/all_std.rs",
            "src/driver/cpu_check.rs",
            "src/driver/heap_hooks.rs",
            "src/driver/host_modules.rs",
            "src/driver/memory.rs",
            "src/driver/outside.rs",
            "src/driver/recover.rs",
            "src/driver/sema_stage.rs",
            "src/driver/stamp_tests.rs",
            "src/driver/std_cache",
            "src/driver/std_load.rs",
            "src/driver/std_summary.rs",
            "src/driver/tests.rs",
            "src/driver/timings.rs",
            "src/driver/units_key.rs",
            "src/driver/warm.rs",
            "src/commands/check.rs",
            "src/commands/clean.rs",
            "src/commands/create.rs",
            "src/commands/doc.rs",
            "src/commands/doctor",
            "src/commands/fmt.rs",
            "src/commands/lint.rs",
            "src/commands/login.rs",
            "src/commands/lsp.rs",
            "src/commands/lsp_packages.rs",
            "src/commands/lsp_std_tests.rs",
            "src/commands/members",
            "src/commands/native_headers.rs",
            "src/commands/readme.rs",
            "src/commands/registry.rs",
            "src/commands/test",
            "src/commands/ts_compat.rs",
            "src/commands/version.rs",
            "src/commands/warm.rs",
            "src/debugger.rs",
            "src/dev",
            "src/generate",
            "src/numbers_report.rs",
            "src/playground",
            "src/templates.rs",
        ],
    ),
    // How all of it is built.
    ("Cargo.toml", &[]),
    ("Cargo.lock", &[]),
    ("rust-toolchain.toml", &[]),
    (".cargo", &[]),
    // This test: what it checks and how (and the modules it declares, [`HARNESS`]).
    ("crates/veltc/tests/golden.rs", &[]),
    ("crates/veltc/tests/golden_known_failing.txt", &[]),
];

/// This test's file, whose `mod name;` lines name the rest of its code (`tests/name.rs` or
/// `tests/name/`), all of which goes into the key.
const HARNESS: &str = "crates/veltc/tests/golden.rs";

/// Variables of this process's environment that `velt`, the runtime and std never read and that
/// only steer this test or the other checks of the same job: which goldens and checks, how many at
/// once, where builds go, where keys are read and written, which backend and modes (each run's
/// command line holds its choice). (`VELT_RT_PREBUILT` stays in: a runtime the gate builds with
/// the workspace resolves its dependencies' features otherwise than `-p velt_rt`.) The time limit of a run is a guard against hangs, not part of what a run checks.
const STEERING: &[&str] = &[
    "VELT_GOLDEN",
    "VELT_GOLDEN_FILE",
    "VELT_GOLDEN_SHARD",
    "VELT_GOLDEN_JOBS",
    "VELT_GOLDEN_SLOWEST",
    "VELT_GOLDEN_REPORT",
    "VELT_GOLDEN_WORK",
    "VELT_GOLDEN_PASSED",
    "VELT_GOLDEN_RECORD",
    "VELT_GOLDEN_LLVM",
    "VELT_GOLDEN_MODES",
    "VELT_GOLDEN_TIMEOUT",
    "VELT_VIR_IDENTITY",
    "VELT_WASM_GOLDENS",
    "VELT_WASM_SHARD",
    "VELT_TEST_SHARD",
    "VELT_OS_SCOPE",
    "VELT_NEXTEST_PROFILE",
    "VELT_ROBUSTNESS",
    "VELT_ROBUSTNESS_FILES",
    "VELT_FMT_CORPUS",
    "VELT_FMT_CORPUS_FILES",
    "VELT_DEBUG_VARS",
    "VELT_ZIG_TESTS",
    "VELT_CT_TESTS",
    "VELT_WORKERD",
    "VELT_WORKERD_TIMINGS",
    "VELT_TSC_ORACLE",
];

/// Other variables a build or a program reads: the time zone and locale, and where tools and
/// files are found.
const READ: &[&str] = &[
    "TZ",
    "LANG",
    "HOME",
    "USER",
    "PATH",
    "TMPDIR",
    "SHELL",
    // `fetch`'s proxies (std/net/http/fetch/client/proxy.velt).
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
];

/// Commands whose output names the tools the link and C libraries use, and the system's C
/// library: a different version is a different program.
const TOOLS: &[&[&str]] = &[
    &["cc", "--version"],
    &["clang", "--version"],
    &["ld", "--version"],
    &["zig", "version"],
    &["ldd", "--version"],
    &["uname", "-srm"],
];

/// The shared part of every key under `root` (the checkout) for the `velt` at `velt`, as hex.
pub fn floor(root: &Path, velt: &Path) -> String {
    let mut h = KeyHasher::new();
    h.part(b"velt golden floor 1");
    // The profile `velt` and the runtime beside it were built with (`target/<profile>/velt`).
    let profile = velt.parent().and_then(Path::file_name).unwrap_or_default();
    h.part(profile.to_string_lossy().as_bytes());
    for (path, out) in BELOW_VIR {
        let top = root.join(path);
        h.part(path.as_bytes());
        let left_out: Vec<_> = out.iter().map(|o| top.join(o)).collect();
        hash_tree(&mut h, root, &top, &left_out);
    }
    let tests = root.join(HARNESS);
    let tests = tests.parent().unwrap_or(root);
    for module in modules_of(&std::fs::read_to_string(root.join(HARNESS)).unwrap_or_default()) {
        h.part(module.as_bytes());
        for path in [tests.join(format!("{module}.rs")), tests.join(&module)] {
            hash_tree(&mut h, root, &path, &[]);
        }
    }
    h.part(std::env::consts::OS.as_bytes());
    h.part(std::env::consts::ARCH.as_bytes());
    h.part(cpu().as_bytes());
    for tool in TOOLS {
        h.part(tool.join(" ").as_bytes());
        h.part(&tool_version(tool));
    }
    for (name, value) in environment() {
        h.part(name.as_bytes());
        h.part(value.as_bytes());
    }
    h.finish().hex()
}

/// The variables of this process's environment that go into the key: `VELT_*` but those that
/// only steer this test, `LC_*`, [`READ`], and the runner image's on CI, sorted.
fn environment() -> Vec<(String, String)> {
    let mut vars: Vec<(String, String)> = std::env::vars_os()
        .filter_map(|(n, v)| Some((n.into_string().ok()?, v.to_string_lossy().into_owned())))
        .filter(|(n, _)| {
            (n.starts_with("VELT_") && !STEERING.contains(&n.as_str()))
                || n.starts_with("LC_")
                || READ.contains(&n.as_str())
                || n == "ImageOS"
                || n == "ImageVersion"
        })
        .collect();
    vars.sort();
    vars
}

/// The CPU: a program built for this machine's CPU (`--cpu native`) depends on it.
fn cpu() -> String {
    if cfg!(target_os = "linux") {
        let info = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
        let field = |name: &str| {
            (info.lines())
                .find(|l| l.split(':').next().is_some_and(|k| k.trim() == name))
                .unwrap_or_default()
                .to_string()
        };
        return format!("{}\n{}", field("model name"), field("flags"));
    }
    if cfg!(target_os = "macos") {
        let out = std::process::Command::new("sysctl")
            .args(["-n", "machdep.cpu.brand_string", "hw.optional"])
            .output();
        return out.map_or(String::new(), |o| {
            String::from_utf8_lossy(&o.stdout).into_owned()
        });
    }
    std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_default()
}

/// What `tool` prints (stdout and stderr), or `missing`.
fn tool_version(tool: &[&str]) -> Vec<u8> {
    match std::process::Command::new(tool[0])
        .args(&tool[1..])
        .output()
    {
        Ok(o) => [o.stdout, o.stderr].concat(),
        Err(_) => b"missing".to_vec(),
    }
}

/// Hash `path` into `h`: a file's path below `root` and bytes; a directory's files in name order,
/// leaving out `left_out`, `tests/` and `benches/` directly below a crate (`crates/<name>/`) and
/// `target/`.
fn hash_tree(h: &mut KeyHasher, root: &Path, path: &Path, left_out: &[std::path::PathBuf]) {
    if path.is_file() {
        let rel = path.strip_prefix(root).unwrap_or(path);
        h.part(rel.to_string_lossy().replace('\\', "/").as_bytes());
        h.part(&std::fs::read(path).unwrap_or_default());
        return;
    }
    let Ok(dir) = std::fs::read_dir(path) else {
        h.part(b"missing");
        return;
    };
    let mut entries: Vec<_> = dir.flatten().map(|e| e.path()).collect();
    entries.sort();
    let crate_dir = path.parent().is_some_and(|p| p.ends_with("crates"));
    for entry in entries {
        let name = entry.file_name().unwrap_or_default().to_string_lossy();
        let skipped = name == "target"
            || (crate_dir && (name == "tests" || name == "benches"))
            || left_out.contains(&entry);
        if !skipped {
            hash_tree(h, root, &entry, left_out);
        }
    }
}

/// The modules a test file declares (`mod name;`, `#[path]` aside).
fn modules_of(src: &str) -> Vec<String> {
    (src.lines())
        .filter_map(|l| l.trim().strip_prefix("mod ")?.strip_suffix(';'))
        .map(|m| m.trim().to_string())
        .collect()
}

#[test]
fn the_harness_modules_are_its_mod_lines() {
    let src = "mod a;\nmod b_c;\n    mod nested;\nfn mod_x() {}\nmod inline {\n}\n";
    assert_eq!(modules_of(src), ["a", "b_c", "nested"]);
}
