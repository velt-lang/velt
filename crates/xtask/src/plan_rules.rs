//! What each kind of file selects: the lists behind [`super::Plan`].

/// Crates whose change can change what any compiled Velt program does: every end-to-end test
/// runs. (A crate not listed here or in [`TOOLING`] is treated like these.)
pub(crate) const PIPELINE: &[&str] = &[
    "velt_common",
    "velt_syntax",
    "velt_sema",
    // Which modules a program is made of (std, packages, the globals it loads).
    "velt_loader",
    "velt_vir",
    "velt_codegen_cl",
    "velt_codegen_llvm",
    "velt_opt",
    "velt_link",
    "velt_support",
    "veltc",
];

/// The code that describes variables for debuggers: a change checks every golden with it.
pub(crate) const DEBUG_VARS_CODE: &[&str] = &[
    "crates/velt_vir/src/lower/debug_vars.rs",
    "crates/velt_vir/src/verify/debug.rs",
    "crates/velt_vir/src/vir/debug.rs",
    "crates/veltc/tests/debug_vars.rs",
];

/// The code that loads std on demand: a change compares every golden's VIR in its pull request's
/// `golden` job ([`Plan::vir_identity_pr`]), and `cargo xtask affected` suggests the same locally
/// (`VELT_VIR_IDENTITY=all`). The merge queue compares the sample for it as for any other change
/// that can reach the comparison, and the nightly every golden on Linux
/// ([`Plan::vir_identity_queue`]). Directories end in `/`.
pub(crate) const VIR_IDENTITY_CODE: &[&str] = &[
    "crates/velt_loader/",
    "crates/velt_sema/src/body/lazy_std/",
    "crates/velt_common/src/std_hooks.rs",
    "crates/velt_common/src/std_hooks/string_hooks.rs",
    "crates/velt_common/src/std_hooks/weak_hooks.rs",
    "crates/velt_common/src/std_hooks/module_hooks.rs",
    "crates/velt_common/src/std_hooks/any_hooks.rs",
    "crates/velt_common/src/std_hooks/inspect_hooks.rs",
    "crates/veltc/src/driver.rs",
    "crates/veltc/src/driver/recover.rs",
    "crates/veltc/src/driver/std_load.rs",
    "crates/veltc/tests/eager_std_identity.rs",
    "std/lang/hooks/",
];

/// Crates whose change can make a program's VIR depend on when std was loaded: they read the
/// sources, number what sema makes, or lower it. `vpm` does the loader's file reads and reads
/// std's import map, and `velt_build_cache` holds std's parsed files and index.
pub(crate) const VIR_IDENTITY_CRATES: &[&str] = &[
    "velt_build_cache",
    "velt_common",
    "velt_syntax",
    "velt_sema",
    "velt_loader",
    "velt_vir",
    "vpm",
];

/// Crates that don't change compiled programs, with the `veltc` integration test binaries
/// (crates/veltc/tests/<name>.rs) that exercise them. `veltc`'s unit tests always run with them.
pub(crate) const TOOLING: &[(&str, &[&str])] = &[
    ("velt_lsp", &[]),
    ("velt_doc", &[]),
    ("velt_tscompat", &["ts_compat", "lint"]),
    ("velt_lint", &["lint", "ts_compat"]),
    // `packages`: the templates of `velt new` must be formatted (packages/velt-cli).
    ("velt_fmt", &["packages", "package_builds"]),
    (
        "vpm",
        &[
            "package_builds",
            "install_layout",
            // `velt check --ts-compat` in a package reads `tsCompat` from the manifest.
            "ts_compat",
            // `velt check --perf` reads `lint` and `tsCompat` from the manifest.
            "lint",
            // `velt test --locked` resolves each example app as a package.
            "example_apps",
            // `velt test` in each of the repository's packages (path dependencies, native code).
            "packages",
        ],
    ),
    // Asking `velt` (packages/velt-cli), and the `velt` field every command checks.
    (
        "velt_toolchain",
        &["package_builds", "packages", "install_layout"],
    ),
];

/// Packages that compile or read a crate's sources by path, which the dependency graph doesn't
/// show (`[lib] path`, `build = …`, `#[path]`, tests reading the sources as text): a change to
/// the crate, comments included, runs their tests too.
pub(crate) const SHARED_SOURCES: &[(&str, &[&str])] = &[
    // velt_codegen_llvm's tests build their programs with velt_opt's test builders.
    ("velt_opt", &["velt_codegen_llvm"]),
];

/// `vpm` resolves imports and packages for every program, so it runs the goldens too.
pub(crate) const GOLDENS_TOO: &[&str] = &["vpm"];

/// Files that build WebAssembly besides those with `wasm` in their path
/// (crates/velt_link/src/wasm.rs, the `wasm_goldens` test): a change to them runs the
/// WebAssembly goldens ([`Plan::wasm`]). velt_support's build script makes WebAssembly's archive;
/// golden_archive.rs deals the WebAssembly goldens' test functions to the CI jobs
/// (`shard_tests`), which only a run of them shows working.
pub(crate) const WASM_TOO: &[&str] = &[
    "crates/velt_support/build.rs",
    "crates/velt_codegen_llvm/src/target.rs",
    "crates/velt_codegen_llvm/src/llc.rs",
    "crates/xtask/src/golden_archive.rs",
];

/// Changes to these select everything.
pub(crate) const EVERYTHING: &[&str] = &[
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
    ".cargo/",
    ".config/",
    ".github/workflows/",
    ".github/actions/",
    "scripts/",
    "crates/xtask/",
];

/// The differential tester (`tests/difftest`): a crate of its own outside the workspace, which
/// drives the `velt` binary as a black box and depends on no workspace crate. Its changes need
/// only its own build, lints and unit tests.
pub(crate) const DIFFTEST: &str = "tests/difftest/";

/// `velt_native` (`sdk/rust/velt_native`), the crate a package's Rust crate completes calls with:
/// a crate of its own outside the workspace, as [`DIFFTEST`]. Its changes need its own lints and
/// unit tests, and the end-to-end test that builds a package's crate with it
/// (tests/c_crates.rs, through the header check's job: crates/xtask/src/c_headers.rs).
pub(crate) const VELT_NATIVE: &str = "sdk/rust/velt_native/";

/// The crates of their own outside the workspace, which `--workspace` steps never see.
pub(crate) const OWN_CRATES: &[&str] = &[DIFFTEST, VELT_NATIVE];

/// The VS Code extension, a Node package outside the Rust workspace.
pub(crate) const VSCODE: &str = "editors/vscode/";

/// Changes to these need no check.
pub(crate) const NOTHING: &[&str] = &[
    "LICENSE-APACHE",
    "LICENSE-MIT",
    "NOTICE",
    "CODE_OF_CONDUCT.md",
    "CONTRIBUTING.md",
    "CLAUDE.md",
    "ROADMAP.md",
    "SECURITY.md",
    ".gitignore",
    ".gitattributes",
    ".github/CODEOWNERS",
    ".github/pull_request_template.md",
    ".github/ISSUE_TEMPLATE/",
    ".claude/",
];

/// The tests, as nextest filters, that compare the repository's files with lists (which tests use
/// a package, file sizes, budgets). No changed crate says that a file added elsewhere breaks one
/// (a new test naming a package broke a merge train of ten that way). They take under a minute.
pub(crate) const REPOSITORY_TESTS: &[&str] = &["package(xtask)", "binary_id(veltc::standards)"];
