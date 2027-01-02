//! The package manifest, `package.velt` (CONTRACT: docs/internals/contracts/manifest.md):
//!
//! ```ts ignore
//! import type { Package } from "velt/package";
//!
//! export const pkg: Package = {
//!   name: "hello",
//!   version: "0.1.0",
//!   entry: "src/main.velt",              // optional, this is the default
//!   registry: "https://registry.example.com",   // optional remote registry
//!   dependencies: {
//!     json: "1.2",                      // registry package, semver requirement
//!     util: { path: "../util" },        // local package
//!   },
//!   paths: { "@app/*": "src/*" },       // import aliases (`crate::paths`)
//!   imports: { "#io": { js: "./src/io/js.velt", default: "./src/io/native.velt" } },
//!                                       // conditional imports (`crate::imports`)
//!   hostModules: { kv: "./src/kv.mjs" }, // JS of `declare host("kv")` (`crate::host_modules`)
//!   host: { target: "…", condition: "…", entry: "./src/entry.mjs" },
//!                                       // a host package's platform (`crate::host`)
//!   tools: { pack: "src/tools/pack.velt" },  // programs for its users' command line (`tools`)
//!   jsx: { importSource: "sigx" },      // JSX runtime of the package's modules
//!   native: { c: { z: { system: { default: "z" } } } },  // C libraries (`crate::native`)
//!   tsCompat: ["src/models"],           // folders kept TypeScript-compatible
//!   lint: { perf: "warn" },             // how loud the lint rules are (`lint`)
//! };
//! ```
//!
//! [`read`] parses it without compiling or running anything. [`legacy`] only turns an old
//! `velt.toml` into the error that tells its owner what to write instead.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use velt_common::{Diagnostics, FileId, SourceMap};

pub mod allow_native;
mod c_library;
mod dependency;
pub mod ide;
pub mod legacy;
mod lint;
mod names;
pub mod read;
pub mod schema;
pub mod tools;
pub use allow_native::{AllowNative, AllowedFrom};
pub use c_library::{CLibraryConfig, CPlatformConfig, C_SOURCES_DIR, MAX_POOL_THREADS};

pub use lint::{LintConfig, LintLevel};
pub use names::{
    directory_of, file_name, is_root, is_valid_dependency_name, is_valid_lower_segment,
    is_valid_package_name, is_valid_scope_part, is_valid_segment, is_windows_device_name,
    last_segment, official_package, prefixes, renamed_import, renamed_package, root_of,
    split_scoped, RenamedImport, MAX_NAME, OFFICIAL_PACKAGES, RESERVED_NAMES,
};
pub(crate) mod write;

pub(crate) use dependency::check_dependency;
pub(crate) use names::{check_dependency_name, check_name};

/// File name of the manifest at a package root.
pub const MANIFEST_FILE: &str = "package.velt";
/// File name of a file beside or above a manifest whose fields go before its own on this machine. The
/// package manager reads and merges it (`packages/vpm/src/local/`).
pub const LOCAL_FILE: &str = "package.local.velt";
/// The manifest's former name: still found, to report how to migrate it ([`legacy`]).
pub const LEGACY_MANIFEST_FILE: &str = "velt.toml";
/// The manifest's name before sources moved to `.velt` (#2419): renaming it is all a package needs.
pub const OLD_MANIFEST_FILE: &str = "package.vlt"; // velt-ext: keep
/// Default runnable entry, relative to the package root.
pub const DEFAULT_ENTRY: &str = "src/main.velt";
/// Entry module seen by importers of a library package, relative to the package root.
pub const LIB_ENTRY: &str = "src/lib.velt";
/// Directory holding a package's modules, relative to the package root.
pub const SRC_DIR: &str = "src";
/// The requirement of a dependency that a workspace provides: the member of that name, or the
/// workspace's own requirement for it ([`crate::workspace`]).
pub const WORKSPACE_REQUIREMENT: &str = "workspace";

/// What a workspace's member has for its `version` when it is the workspace's.
pub const INHERITED_VERSION: &str = "workspace";

/// A parsed and validated manifest. The serde attributes describe the legacy `velt.toml` layout
/// ([`legacy`]); `package.velt` is decoded by [`read`].
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Manifest {
    /// Top-level `registry = "https://…"`: the remote registry for this package's registry
    /// dependencies and `velt publish` (default: `$VELT_REGISTRY`, else
    /// [`crate::locations::DEFAULT_REGISTRY`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry: Option<String>,
    /// `private`: `velt publish` refuses the package.
    #[serde(skip)]
    pub private: bool,
    /// `registries`: the registry of every package under a root, by root (the root package's
    /// apply; [`crate::Locations::for_name`]).
    #[serde(skip)]
    pub registries: BTreeMap<String, String>,
    /// `name`, `version` and `entry` (`[package]` in `velt.toml`).
    pub package: Package,
    /// `velt`: the toolchain versions that build the package, a [`velt_toolchain::Requirement`]
    /// (`"0.1"`); the launcher runs the newest installed one it accepts.
    #[serde(default, rename = "velt", skip_serializing_if = "Option::is_none")]
    pub toolchain: Option<String>,
    /// `dependencies`, keyed by package name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dependencies: BTreeMap<String, Dependency>,
    /// `devDependencies`: what only the package's own tests, benches and tools import. Nobody who
    /// depends on the package gets them. No name is in both lists.
    #[serde(skip)]
    pub dev_dependencies: BTreeMap<String, Dependency>,
    /// `paths`: import specifier pattern → module path relative to the package root
    /// (`"@app/*" = "src/*"`, see [`crate::paths`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub paths: BTreeMap<String, String>,
    /// `imports`: conditional imports, `#name` → its variants (see [`crate::imports`]).
    #[serde(skip)]
    pub imports: crate::imports::ImportMap,
    /// `hostModules`: the JavaScript of the host modules the package's `declare host("m")`
    /// functions import, module name → file (see [`crate::host_modules`]).
    #[serde(skip)]
    pub host_modules: crate::host_modules::HostModules,
    /// `tools`: the programs the package brings for the command line of the projects that depend on
    /// it (see [`tools`]).
    #[serde(skip)]
    pub tools: tools::Tools,
    /// `host`: the package is a host package, which `velt build --host <package>` builds for
    /// (see [`crate::host`]).
    #[serde(skip)]
    pub host: Option<crate::host::HostConfig>,
    /// `native.c`: the C libraries the package's `declare c("<library>")` functions name, by
    /// that name (docs/internals/design/c-ffi.md); `Some` (perhaps empty) when the package
    /// declares C functions at all.
    #[serde(skip)]
    pub c_libraries: Option<BTreeMap<String, CLibraryConfig>>,
    /// `native.targets` of a package whose libraries are C `sources`: what `velt publish` builds.
    #[serde(skip)]
    pub c_targets: Vec<String>,
    /// `native.prebuilt.url`: where the author's release has the libraries for `native.targets`, with
    /// `{version}` and `{triple}` in it. `packages/vpm` downloads them; the compiler only checks it.
    #[serde(skip)]
    pub c_prebuilt: Option<String>,
    /// `allowNative`: the packages with native code the program allows, and where from (the root
    /// package's).
    #[serde(skip)]
    pub allow_native: Vec<AllowNative>,
    /// `nativeThreads`: the most threads each C library's pool runs, by library name (the root
    /// package's apply; over the packages' own `threads`).
    #[serde(skip)]
    pub native_threads: BTreeMap<String, u32>,
    /// `jsx`: how the package's modules compile JSX.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jsx: Option<JsxConfig>,
    /// `define`: build-time constants, name → the source of a literal (`"false"`,
    /// `"\"1.0.1\""`), as Vite's `define`: every use of the name as a value in the build's
    /// modules is that literal ([`define_literal`]). A package's apply to its own modules, and the root package's to every module, over theirs.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub define: BTreeMap<String, String>,
    /// `tsCompat`: folders, relative to the package root, whose modules stay in the
    /// TypeScript/Velt common subset (`velt check --ts-compat` and the language server lint
    /// them; docs/internals/design/tsx.md). `/`-separated, inside the package, none inside
    /// another; checked to exist by the tools that lint them ([`read::missing_ts_compat_dirs`]).
    #[serde(default, rename = "tsCompat", skip_serializing_if = "Vec::is_empty")]
    pub ts_compat: Vec<String>,
    /// `lint`: how loud the lint rules are in the package's own modules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lint: Option<LintConfig>,
    /// `build`: how the package's program is built. Only the root package's applies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<BuildConfig>,
    /// `workers`: where the state of the package's own modules lives once a value is installed
    /// on the workers (#5224). Only the root package's applies.
    #[serde(skip)]
    pub workers: Option<WorkersConfig>,
}

/// The `workers` object: module paths relative to the package root (`/`-separated, as
/// written), and dependency names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkersConfig {
    /// `process`: modules whose state the whole process shares (behind the module lock).
    pub process: Vec<String>,
    /// `perWorker`: modules whose state each worker keeps a copy of.
    pub per_worker: Vec<String>,
    /// `checked`: dependencies whose module state is checked as the package's own.
    pub checked: Vec<String>,
}

/// The `build` object.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildConfig {
    /// `cpu = "x86-64-v3"`: the CPU the program is built for, as `velt build --cpu` (which, and
    /// `$VELT_CPU`, take precedence). Checked here for its spelling, by the build for the target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu: Option<String>,
    /// `wasm`: how the program is built for WebAssembly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wasm: Option<WasmConfig>,
}

/// The `build.wasm` object.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WasmConfig {
    /// `threads: true`: several threads in a browser, as `velt build --threads` (`None`: not
    /// written).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub threads: Option<bool>,
}

impl Manifest {
    /// `build.wasm.threads`: the package's program runs on several threads in a browser.
    pub fn wasm_threads(&self) -> bool {
        let wasm = self.build.as_ref().and_then(|b| b.wasm.as_ref());
        wasm.and_then(|w| w.threads).unwrap_or(false)
    }
}

/// The `jsx` object (docs/internals/contracts/jsx.md "Choosing the provider").
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JsxConfig {
    /// `importSource = "sigx"`: the module whose `jsx-runtime` provides the JSX factories (a
    /// package, a `std/` module, a `paths` alias, or `./dir` relative to the package root);
    /// a `// @jsxImportSource` pragma in a file wins.
    #[serde(
        default,
        rename = "importSource",
        skip_serializing_if = "Option::is_none"
    )]
    pub import_source: Option<String>,
}

/// The targets a native library can be published for (the targets `velt` itself builds for).
pub const NATIVE_TARGETS: &[&str] = &[
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "x86_64-apple-darwin",
    "aarch64-apple-darwin",
    "aarch64-apple-ios",
    "aarch64-apple-ios-sim",
    "x86_64-linux-android",
    "aarch64-linux-android",
    "x86_64-pc-windows-msvc",
    "aarch64-pc-windows-msvc",
];

/// The package's identity: `name`, `version` and `entry`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Package {
    /// Package name: lowercase words of letters and digits joined by single `-` or `_`
    /// ([`is_valid_package_name`]).
    pub name: String,
    /// Semver version (validated). [`INHERITED_VERSION`] where the text alone was read: a reader of the
    /// package's directory puts the workspace's in its place.
    pub version: String,
    /// One line about the package, for `velt search` and registry listings.
    #[serde(default)]
    pub description: Option<String>,
    /// Search words (`[a-z0-9][a-z0-9-]{0,31}`, at most [`MAX_KEYWORDS`]).
    #[serde(default)]
    pub keywords: Vec<String>,
    /// Entry module, relative to the manifest directory.
    #[serde(default = "default_entry")]
    pub entry: String,
}

/// Longest `description`, in characters (Unicode scalar values); `velt search` shows as much as
/// fits on one line.
pub const MAX_DESCRIPTION: usize = 300;
/// Most `keywords`.
pub const MAX_KEYWORDS: usize = 10;
/// Longest keyword.
pub const MAX_KEYWORD: usize = 32;

fn default_entry() -> String {
    DEFAULT_ENTRY.to_string()
}

/// One `dependencies` entry.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Dependency {
    /// `name = "1.2"`
    Version(String),
    /// `name = { version = "1.2" }` or `name = { path = "../x" }`
    Detailed(DetailedDependency),
}

/// Table form of a dependency.
#[derive(Clone, Debug, PartialEq, Eq, Default, Deserialize)]
pub struct DetailedDependency {
    /// Semver requirement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Local package directory, relative to the depending manifest; with `git` or `url`, the
    /// package's directory in the repository or archive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// A git repository URL ([`crate::git`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git: Option<String>,
    /// With `git`: the branch to follow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// With `git`: the tag.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    /// With `git`: a full commit hash.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<String>,
    /// A release archive's URL (`.tar.gz` or `.zip`, [`crate::url_source`]); `path` is then the
    /// package's directory in the archive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// With `url`: the archive's SHA-256, in lowercase hex. Required.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// With `url`: how many leading directories to remove (each must be the only entry at its
    /// level, as `tar --strip-components` on a release's one top directory).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strip: Option<u32>,
}

impl Manifest {
    /// Read and validate `package.velt` text; errors are rendered against the name `package.velt`.
    pub fn parse(src: &str) -> Result<Manifest, String> {
        Manifest::read(FileId(0), src).map_err(|d| render(Path::new(MANIFEST_FILE), src, &d))
    }

    /// [`Manifest::parse`] of a package that is installed ([`Manifest::installed_at`]).
    pub fn parse_installed(src: &str) -> Result<Manifest, String> {
        Manifest::read_installed(FileId(0), src)
            .map_err(|d| render(Path::new(MANIFEST_FILE), src, &d))
    }

    /// Read and validate the manifest file at `path`. The file is never read past
    /// [`read::MAX_BYTES`].
    pub fn from_path(path: &Path) -> Result<Manifest, String> {
        Manifest::from_path_with(path, Manifest::read)
    }

    fn from_path_with(
        path: &Path,
        read: impl Fn(FileId, &str) -> Result<Manifest, Diagnostics>,
    ) -> Result<Manifest, String> {
        let cannot = |e: &dyn std::fmt::Display| format!("cannot read {}: {e}", path.display());
        let file = std::fs::File::open(path).map_err(|e| cannot(&e))?;
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(
            &mut std::io::Read::take(file, read::MAX_BYTES as u64 + 1),
            &mut bytes,
        )
        .map_err(|e| cannot(&e))?;
        if bytes.len() > read::MAX_BYTES {
            return Err(format!(
                "{}: the manifest is larger than {} KiB",
                path.display(),
                read::MAX_BYTES / 1024
            ));
        }
        let src = String::from_utf8(bytes)
            .map_err(|_| format!("{}: the manifest is not valid UTF-8", path.display()))?;
        let mut manifest = read(FileId(0), &src).map_err(|d| render(path, &src, &d))?;
        if manifest.package.version == INHERITED_VERSION {
            let dir = path.parent().unwrap_or(Path::new(""));
            manifest.package.version = crate::workspace::member_version(dir)
                .map_err(|e| render(path, &src, &vec![read::at_version(FileId(0), &src, e)]))?;
        }
        // `workers` names files of the package: each must be one (#5224).
        if manifest.workers.is_some() {
            let root = path.parent().unwrap_or(Path::new(""));
            let missing = read::missing_workers_files(FileId(0), &src, root);
            if !missing.is_empty() {
                return Err(render(path, &src, &missing));
            }
        }
        Ok(manifest)
    }

    /// Read the manifest of the package rooted at `dir`. A directory with only a `velt.toml` gets
    /// the migration error ([`legacy::migration_error`]).
    pub fn from_dir(dir: &Path) -> Result<Manifest, String> {
        let path = dir.join(MANIFEST_FILE);
        if !path.is_file() && dir.join(OLD_MANIFEST_FILE).is_file() {
            return Err(format!(
                "`{}` is no longer read: rename it to `{MANIFEST_FILE}`",
                dir.join(OLD_MANIFEST_FILE).display()
            ));
        }
        if !path.is_file() && dir.join(LEGACY_MANIFEST_FILE).is_file() {
            return Err(legacy::migration_error(dir));
        }
        Manifest::from_path(&path)
    }

    /// The manifest of the installed package at `dir`, which a newer velt may have published:
    /// `native.targets` may have targets this one doesn't know.
    pub fn installed_at(dir: &Path) -> Result<Manifest, String> {
        Manifest::from_path_with(&dir.join(MANIFEST_FILE), Manifest::read_installed)
    }

    /// The manifest as `package.velt` text, formatted like `velt fmt` formats it. Defaults are left
    /// out.
    pub fn to_velt(&self) -> String {
        write::to_velt(self)
    }

    /// The manifest as JSON in `package.velt`'s shape (`velt manifest --json`), with defaults
    /// filled in.
    pub fn to_json(&self) -> serde_json::Value {
        write::to_json(self)
    }

    /// The `tsCompat` folders of the package rooted at `root`, as paths under it.
    pub fn ts_compat_dirs(&self, root: &Path) -> Vec<PathBuf> {
        self.ts_compat.iter().map(|dir| root.join(dir)).collect()
    }

    /// Every dependency the package itself is built with: `dependencies`, then `devDependencies`.
    pub fn own_dependencies(&self) -> impl Iterator<Item = (&String, &Dependency)> {
        self.dependencies.iter().chain(&self.dev_dependencies)
    }

    /// The package version as a parsed semver version (validated on parse).
    pub fn version(&self) -> semver::Version {
        semver::Version::parse(&self.package.version)
            .expect("ICE: manifest version validated on parse")
    }
}

/// Diagnostics of the manifest text `src` at `path`, rendered like compiler errors.
fn render(path: &Path, src: &str, diags: &Diagnostics) -> String {
    let mut sm = SourceMap::new();
    sm.add(path, src);
    let parts: Vec<String> = diags.iter().map(|d| d.render(&sm)).collect();
    parts.join("\n\n")
}

// The field checks of [`read`], which attaches a location to their messages.

/// `entry` is a `/`-separated path to a module inside the package.
fn check_entry(entry: &str) -> Result<(), String> {
    // Checked on the text, not with `std::path`, so a manifest means the same on every OS
    // (`C:/x` is a drive on Windows only).
    let segments: Vec<&str> = entry.split('/').collect();
    let inside = !entry.contains(['\\', ':'])
        && segments.iter().all(|s| !s.is_empty() && *s != "..")
        && segments.iter().any(|s| *s != ".");
    if inside {
        Ok(())
    } else {
        Err(format!(
            "entry `{entry}` must be a `/`-separated path to a file inside the package"
        ))
    }
}

fn check_registry(url: &str) -> Result<(), String> {
    if crate::locations::is_url(url) {
        Ok(())
    } else {
        Err(format!(
            "registry `{url}` must be an http:// or https:// URL"
        ))
    }
}

/// `description`: one line of at most [`MAX_DESCRIPTION`] characters, without surrounding
/// whitespace (the stored value is what the file says).
fn check_description(text: &str) -> Result<(), String> {
    let chars = text.chars().count();
    if text.is_empty() {
        Err("`description` is empty; remove the field instead".into())
    } else if chars > MAX_DESCRIPTION {
        Err(format!(
            "`description` has {chars} characters; at most {MAX_DESCRIPTION} are allowed (`velt search` shows the start of a long one)"
        ))
    } else if text.chars().any(char::is_control) {
        Err(
            "`description` must be one line (no line breaks, tabs or other control characters)"
                .into(),
        )
    } else if let Some(c) = text.chars().find(|c| invisible(*c)) {
        Err(format!(
            "`description` contains the invisible character U+{:04X} (it can reorder or hide text where the description is shown)",
            c as u32
        ))
    } else if text.trim() != text {
        Err("`description` starts or ends with whitespace".into())
    } else {
        Ok(())
    }
}

/// Line and paragraph separators, and format characters that reorder or hide text (bidi
/// overrides and isolates, zero-width characters, the byte-order mark).
fn invisible(c: char) -> bool {
    matches!(c as u32,
        0x00AD | 0x061C | 0x180E | 0x200B..=0x200F | 0x2028..=0x202E | 0x2060..=0x2064
        | 0x2066..=0x206F | 0xFEFF | 0xFFF9..=0xFFFB)
}

/// One keyword: lowercase ASCII letters, digits and `-`, starting with a letter or digit, at most
/// [`MAX_KEYWORD`] characters.
fn check_keyword(word: &str) -> Result<(), String> {
    let mut chars = word.chars();
    let ok = word.len() <= MAX_KEYWORD
        && chars
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if ok {
        Ok(())
    } else {
        Err(format!(
            "keyword `{word}` must be lowercase letters, digits and `-`, starting with a letter or digit (at most {MAX_KEYWORD} characters)"
        ))
    }
}

/// The message names the value, not the field: callers prefix it.
fn check_own_version(version: &str) -> Result<(), String> {
    match version {
        INHERITED_VERSION => Ok(()),
        _ => check_version(version),
    }
}

/// The message names the value, not the field: callers prefix it.
fn check_version(version: &str) -> Result<(), String> {
    semver::Version::parse(version)
        .map(drop)
        .map_err(|e| format!("`{version}` is not a semver version: {e}"))
}

/// The message names the value, not the field: callers prefix it.
fn check_toolchain(requirement: &str) -> Result<(), String> {
    velt_toolchain::Requirement::parse(requirement).map(drop)
}

/// The message names the value, not the table: callers prefix it.
/// A `build.cpu` value: lowercase letters, digits, `.` and `-` (`x86-64-v3`, `znver4`).
fn check_cpu(cpu: &str) -> Result<(), String> {
    let ok = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.';
    if !cpu.is_empty() && cpu.chars().all(ok) {
        Ok(())
    } else {
        Err(format!(
            "build.cpu `{cpu}` is not a CPU name (such as `x86-64-v3`, `native` or `znver4`)"
        ))
    }
}

fn check_import_source(source: &str) -> Result<(), String> {
    if source.is_empty() || source.ends_with('/') || source.contains('\\') {
        Err(format!("importSource `{source}` is not a module specifier"))
    } else {
        Ok(())
    }
}

/// Whether `text` is well formed as a target triple (docs/internals/contracts/native_abi.md): it is
/// part of a URL and of a path in the cache.
fn is_triple(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    let word = |part: &&str| {
        !part.starts_with(['_', '.'])
            && !part.is_empty()
            && part
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.')
    };
    text.len() <= 64 && (3..=4).contains(&parts.len()) && parts.iter().all(word)
}

/// The message names the value, not the table: callers prefix it.
/// `any`: one this velt doesn't know is right too, when it reads as a target triple.
fn check_native_target(target: &str, any: bool) -> Result<(), String> {
    if NATIVE_TARGETS.contains(&target) || (any && is_triple(target)) {
        Ok(())
    } else {
        Err(format!(
            "target `{target}` is not supported (supported: {})",
            NATIVE_TARGETS.join(", ")
        ))
    }
}

/// The literal a `define` value stands for: `true`, `false`, `null`, a non-negative number, or
/// a string literal in double or single quotes (`"\"1.0.1\""`, `"'prod'"`). Like Vite's
/// `define`, the value is the source of an expression; only literals are supported.
pub fn define_literal(text: &str) -> Result<velt_syntax::ast::Lit, String> {
    use velt_syntax::ast::Lit;
    let t = text.trim();
    let bad = || {
        format!(
            "`{text}` is not a literal: write `true`, `false`, `null`, a number, or a quoted string such as `\"\\\"1.0\\\"\"`"
        )
    };
    match t {
        "true" => return Ok(Lit::Bool(true)),
        "false" => return Ok(Lit::Bool(false)),
        "null" => return Ok(Lit::Null),
        _ => {}
    }
    if t.starts_with('"') {
        return serde_json::from_str::<String>(t)
            .map(Lit::Str)
            .map_err(|_| bad());
    }
    if let Some(inner) = t.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        if inner.contains(['\'', '\\']) {
            return Err(bad());
        }
        return Ok(Lit::Str(inner.to_string()));
    }
    if !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()) {
        if let Ok(value) = t.parse::<u128>() {
            return Ok(Lit::Int {
                value: velt_common::U128::new(value),
                suffix: None,
            });
        }
    }
    if t.starts_with(|c: char| c.is_ascii_digit()) {
        if let Ok(value) = t.parse::<f64>() {
            if value.is_finite() {
                return Ok(Lit::Float {
                    value,
                    suffix: None,
                });
            }
        }
    }
    Err(bad())
}

/// Whether `name` is an identifier a `define` can replace (`__DEV__`, `$x`).
pub fn is_define_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

/// The root directory of the nearest package enclosing `start` (a file or directory): the first
/// ancestor containing a `package.velt` (or a `velt.toml`, which [`Manifest::from_dir`] then
/// reports as needing migration).
pub fn find_package_root(start: &Path) -> Option<PathBuf> {
    let start = if start.is_absolute() {
        start.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(start)
    };
    start
        .ancestors()
        .find(|d| {
            [MANIFEST_FILE, OLD_MANIFEST_FILE, LEGACY_MANIFEST_FILE]
                .iter()
                .any(|name| d.join(name).is_file())
        })
        .map(Path::to_path_buf)
}

/// [`find_package_root`] for a command, which `start` is the folder of. A `package.velt` of another user
/// above the current folder is an error: what it says is built and run only where one goes to it. The
/// package manager has the same rule (`packageAround` in packages/vpm/src/workspace/find.velt).
pub fn package_around(start: &Path) -> Result<Option<PathBuf>, String> {
    let Some(root) = find_package_root(start) else {
        return Ok(None);
    };
    // (The current folder is named by its real path; `start` may lead there by a link.)
    let cwd = std::env::current_dir().unwrap_or_default();
    let at = std::fs::canonicalize(&root).unwrap_or_else(|_| root.clone());
    if cwd != at && cwd.starts_with(&at) {
        let file = [MANIFEST_FILE, OLD_MANIFEST_FILE, LEGACY_MANIFEST_FILE]
            .iter()
            .map(|name| root.join(name))
            .find(|file| file.is_file());
        if let Some(file) = file.filter(|f| crate::rights::is_of_another(&cwd, f)) {
            return Err(format!(
                "{} belongs to another user, so it isn't used from here: run the command in its folder",
                file.display()
            ));
        }
    }
    Ok(Some(root))
}

#[cfg(test)]
mod tests;
