//! Decoding the `native` object of `package.velt`, with each check located at the value it
//! rejects.

mod prebuilt;

use super::{Reader, Value, ValueKind};
use std::collections::BTreeMap;

use crate::manifest::{check_native_target, CLibraryConfig, Manifest, C_SOURCES_DIR};

/// The longest C library key and system library name: well inside every linker's limits. A name
/// of some thousands of characters makes `link.exe` lose track of its arguments.
const MAX_LIBRARY_NAME: usize = 64;

/// The error for a name longer than [`MAX_LIBRARY_NAME`], quoting enough of it to find it.
fn check_name_length(name: &str) -> Result<(), String> {
    if name.len() <= MAX_LIBRARY_NAME {
        return Ok(());
    }
    let start: String = name.chars().take(24).collect();
    Err(format!(
        "`{start}…` is too long for a library name: {} bytes, at most {MAX_LIBRARY_NAME}",
        name.len()
    ))
}

impl Reader<'_> {
    /// `native: { c: …; targets?: string[]; prebuilt?: { url: string } }`: the C libraries, the
    /// `targets` a package whose libraries are C `sources` publishes them for, and where its
    /// release has those.
    pub(super) fn native(&mut self, value: &Value, manifest: &mut Manifest) {
        let mut libraries = None;
        let mut targets = None;
        let mut prebuilt = None;
        let Some(fields) = self.object(value, "`native`") else {
            return;
        };
        for (key, v) in fields {
            match key.name.as_str() {
                "c" => libraries = Some(self.c_libraries(v)),
                "targets" => targets = Some((self.native_targets(v), key.span)),
                "prebuilt" => prebuilt = Some((self.prebuilt(v), key.span)),
                // A Rust crate's library (the old native ABI, removed in velt-lang/velt#2563).
                "path" | "wasm" => self.error(
                    format!(
                        "`native.{}` was a Rust crate's, and velt no longer builds Rust crates: \
                         declare the package's C functions with `declare c` and their libraries \
                         in `native.c`",
                        key.name
                    ),
                    key.span,
                ),
                _ => self.unknown_key(key, crate::manifest::schema::NATIVE),
            }
        }
        let Some(libraries) = libraries else {
            self.error(
                "`native` has no `c`: a package's native code is C libraries, declared with \
                 `declare c` and listed in `native.c` (a Rust crate's library is no longer \
                 supported)",
                value.span,
            );
            return;
        };
        let built = libraries.values().any(CLibraryConfig::is_built);
        let no_targets = targets.as_ref().is_none_or(|(t, _)| t.is_empty());
        let targets = match targets {
            Some((targets, span)) if !built && !targets.is_empty() => {
                self.error(
                    "`targets` is what `velt publish` builds C `sources` and Rust crates for, and \
                     no library here has `sources` or `crate`",
                    span,
                );
                Vec::new()
            }
            Some((targets, _)) => targets,
            None => Vec::new(),
        };
        if let Some((url, span)) = prebuilt {
            if no_targets {
                self.error(
                    "`prebuilt` needs `targets`, the targets the release has libraries for",
                    span,
                );
            }
            manifest.c_prebuilt = url;
        }
        manifest.c_libraries = Some(libraries);
        manifest.c_targets = targets;
    }

    /// `c: { <library>: { system?: Record<string, string>, headers?: string[], unchecked?:
    /// boolean } }`; the entry `c`, the platform's C library, has `headers` or `unchecked`, not `system`.
    fn c_libraries(&mut self, value: &Value) -> BTreeMap<String, CLibraryConfig> {
        let mut out = BTreeMap::new();
        let Some(entries) = self.object(value, "`native.c`") else {
            return out;
        };
        for (name, v) in entries {
            if let Err(long) = check_name_length(&name.name) {
                self.error(long, name.span);
                continue;
            }
            if name.name.is_empty()
                || !name
                    .name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            {
                self.error(
                    format!(
                        "`{}` is not a C library name: letters, digits, `_` and `-`",
                        name.name
                    ),
                    name.span,
                );
                continue;
            }
            let mut lib = CLibraryConfig::default();
            if let Some(fields) = self.object(v, "a C library") {
                for (key, f) in fields {
                    match key.name.as_str() {
                        "system" if name.name == "c" => self.error(
                            "`c` is the platform's C library, which every target links: it has no `system`",
                            key.span,
                        ),
                        "sources" | "crate" if name.name == "c" => self.error(
                            format!("`c` is the platform's C library, which every target links: it has no `{}`", key.name),
                            key.span,
                        ),
                        "crate" => {
                            if let Some(text) = self.string(f, "a crate's directory") {
                                let checked = check_crate_dir(text);
                                if let Ok(dir) = &checked {
                                    lib.crate_dir = Some(dir.clone());
                                }
                                self.check(checked.map(drop), f.span);
                            }
                        }
                        "sources" => lib.sources = self.c_sources(f, None),
                        "defines" => lib.defines = self.c_defines(f),
                        "includes" => lib.includes = self.c_includes(f),
                        "platforms" => lib.platforms = self.c_platforms(f),
                        "headers" => {
                            let ValueKind::Array(elems) = &f.kind else {
                                self.error(
                                    format!("`headers` must be an array, not {}", f.kind.describe()),
                                    f.span,
                                );
                                continue;
                            };
                            for elem in elems {
                                if let Some(text) = self.string(elem, "a header") {
                                    self.check(check_header(text), elem.span);
                                    lib.headers.push(text.to_string());
                                }
                            }
                        }
                        "threads" => lib.threads = self.pool_threads(f, "threads"),
                        "unchecked" => match f.kind {
                            ValueKind::Bool(b) => lib.unchecked = b,
                            ref other => self.error(
                                format!("`unchecked` must be a boolean, not {}", other.describe()),
                                f.span,
                            ),
                        },
                        "system" => {
                            if let Some(conds) = self.object(f, "`system`") {
                                for (cond, s) in conds {
                                    let condition = check_target_condition(&cond.name);
                                    let known = condition.is_ok();
                                    self.check(condition, cond.span);
                                    if let Some(text) = self.string(s, "a system library") {
                                        let checked = check_system_library(text)
                                            .and_then(|()| check_framework(&cond.name, text));
                                        // Only what passes can reach `link_args`, even through
                                        // a caller that ignores the manifest's errors.
                                        if known && checked.is_ok() {
                                            lib.system.push((cond.name.clone(), text.to_string()));
                                        }
                                        self.check(checked, s.span);
                                    }
                                }
                            }
                        }
                        _ => self.unknown_key(key, crate::manifest::schema::C_LIBRARY),
                    }
                }
                if lib.unchecked && !lib.headers.is_empty() {
                    self.error(
                        format!(
                            "C library `{}` lists `headers` and says `unchecked`: keep one",
                            name.name
                        ),
                        name.span,
                    );
                }
                let from: Vec<&str> = [
                    ("sources", lib.has_sources()),
                    ("crate", lib.crate_dir.is_some()),
                    ("system", !lib.system.is_empty()),
                ]
                .iter()
                .filter(|(_, has)| *has)
                .map(|(key, _)| *key)
                .collect();
                if from.len() > 1 {
                    self.error(
                        format!(
                            "C library `{}` lists `{}`: a library comes from one of them",
                            name.name,
                            from.join("` and `")
                        ),
                        name.span,
                    );
                }
                if !lib.has_sources() && lib.headers.is_empty() && !lib.includes.is_empty() {
                    self.error(
                        format!(
                            "C library `{}` has `includes` but no `sources` or `headers`: they are where those find their includes",
                            name.name
                        ),
                        name.span,
                    );
                }
                if !lib.has_sources() && !lib.defines.is_empty() {
                    self.error(
                        format!(
                            "C library `{}` has `defines` but no `sources`: they are what the package's sources are compiled with",
                            name.name
                        ),
                        name.span,
                    );
                }
                if !lib.has_sources() && !lib.platforms.is_empty() {
                    self.error(
                        format!(
                            "C library `{}` has `platforms` but no `sources`, neither its own nor under one of them: they are what its C files need on a target",
                            name.name
                        ),
                        name.span,
                    );
                }
                self.check_shipped(&name.name, &lib, name.span);
            }
            out.insert(name.name.clone(), lib);
        }
        out
    }

    /// `sources` (a library's, or under `platforms`' `condition`): an array of the package's C files.
    pub(super) fn c_sources(&mut self, f: &Value, condition: Option<&str>) -> Vec<String> {
        let mut out = Vec::new();
        let ValueKind::Array(elems) = &f.kind else {
            self.error(
                format!("`sources` must be an array, not {}", f.kind.describe()),
                f.span,
            );
            return out;
        };
        if elems.is_empty() {
            self.error("`sources` is empty; remove the field instead", f.span);
        }
        for elem in elems {
            if let Some(text) = self.string(elem, "a source file") {
                let checked = check_source(text, condition);
                if checked.is_ok() {
                    out.push(text.to_string());
                }
                self.check(checked, elem.span);
            }
        }
        out
    }

    /// `defines`: an object of C macro names to their values.
    pub(super) fn c_defines(&mut self, f: &Value) -> Vec<(String, String)> {
        let mut out = Vec::new();
        if let Some(defines) = self.object(f, "`defines`") {
            for (define, s) in defines {
                self.check(check_define(&define.name), define.span);
                if let Some(text) = self.string(s, "a definition's value") {
                    out.push((define.name.clone(), text.to_string()));
                }
            }
        }
        out
    }

    /// `includes`: an array of directories under `native/`.
    pub(super) fn c_includes(&mut self, f: &Value) -> Vec<String> {
        let mut out = Vec::new();
        let ValueKind::Array(elems) = &f.kind else {
            self.error(
                format!("`includes` must be an array, not {}", f.kind.describe()),
                f.span,
            );
            return out;
        };
        for elem in elems {
            if let Some(text) = self.string(elem, "an include directory") {
                let checked = check_include(text);
                if checked.is_ok() {
                    out.push(text.to_string());
                }
                self.check(checked, elem.span);
            }
        }
        out
    }

    /// A library's `sources` or `crate`, and its own headers, are what the package ships: under
    /// `native/`.
    /// A rule on the whole library, whatever order its fields are in: a source form other than
    /// the package's own (#2367's `fetch`, whose paths are inside the fetched tree) is the one
    /// thing that changes it.
    fn check_shipped(&mut self, library: &str, lib: &CLibraryConfig, at: velt_common::Span) {
        if !lib.is_built() {
            return;
        }
        let under = |path: &String| path.starts_with(&format!("{C_SOURCES_DIR}/"));
        let platforms = lib.platforms.iter().flat_map(|(_, p)| &p.sources);
        for source in lib.sources.iter().chain(platforms).filter(|s| !under(s)) {
            self.error(
                format!(
                    "`{source}` is not a source of the package: a `/`-separated path under `{C_SOURCES_DIR}/` (`{C_SOURCES_DIR}/lib.c`)"
                ),
                at,
            );
        }
        let own = |h: &&String| !h.starts_with('<') && !under(h);
        if let Some(header) = lib.headers.iter().find(own) {
            self.error(
                format!(
                    "header `{header}` of C library `{library}` is not under `{C_SOURCES_DIR}/`, which is what the package ships of a library it builds"
                ),
                at,
            );
        }
    }

    fn native_targets(&mut self, value: &Value) -> Vec<String> {
        let ValueKind::Array(elems) = &value.kind else {
            self.error(
                format!("`targets` must be an array, not {}", value.kind.describe()),
                value.span,
            );
            return Vec::new();
        };
        let mut targets = Vec::new();
        for elem in elems {
            match &elem.kind {
                ValueKind::Str(target) => {
                    self.check(check_native_target(target, self.installed), elem.span);
                    targets.push(target.clone());
                }
                other => self.error(
                    format!(
                        "`targets` entries must be strings, not {}",
                        other.describe()
                    ),
                    elem.span,
                ),
            }
        }
        targets
    }
}

/// A `system` library: `name` (linked as `-lname`, `name.lib` on Windows) or `framework:Name`
/// (a macOS framework). Letters, digits, `_`, `-`, `.` and `+` only, not starting with `-`, so
/// a manifest names a library and never passes the linker a flag.
pub(crate) fn check_system_library(text: &str) -> Result<(), String> {
    let name = text.strip_prefix("framework:").unwrap_or(text);
    check_name_length(name)?;
    let ok = !name.is_empty()
        && !name.starts_with(['-', '.'])
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+'));
    if !ok {
        return Err(format!(
            "`{text}` is not a system library: a library name such as `sqlite3` (linked as \
             `-lsqlite3`), or `framework:Name` for a macOS framework"
        ));
    }
    match library_of_file(name) {
        Some(library) => Err(format!(
            "`{text}` is a library's file: name the library, not its file: `{library}`"
        )),
        None => Ok(()),
    }
}

/// The library whose file `name` (checked to be ASCII) names: `foo` of `foo.lib`, `foo.dll`,
/// `libfoo.a`, `libfoo.so`, `libfoo.so.1` and `libfoo.dylib`; `None` for anything else, such as
/// `python3.11`. File names differ by case on Windows only, so any case counts.
fn library_of_file(name: &str) -> Option<&str> {
    let lower = name.to_ascii_lowercase();
    let versioned = lower.find(".so.").filter(|at| {
        lower[at + 4..]
            .chars()
            .all(|c| c.is_ascii_digit() || c == '.')
    });
    let unix = [".a", ".so", ".dylib"];
    let windows = [".lib", ".dll"];
    let ends = |suffixes: &[&str]| {
        suffixes
            .iter()
            .find(|s| lower.ends_with(**s))
            .map(|s| name.len() - s.len())
    };
    if let Some(at) = ends(&windows) {
        return Some(&name[..at]);
    }
    let stem = &name[..versioned.or_else(|| ends(&unix))?];
    Some(
        stem.strip_prefix("lib")
            .filter(|s| !s.is_empty())
            .unwrap_or(stem),
    )
}

/// The conditions of Apple's systems: the targets that have frameworks and compile Objective-C.
const APPLE: [&str; 2] = ["darwin", "ios"];

/// A framework exists only on Apple's systems, and another target's linker would take
/// `-framework`'s name for an input file, so `framework:Name` is only for their conditions.
pub(super) fn check_framework(condition: &str, text: &str) -> Result<(), String> {
    if text.starts_with("framework:") && !APPLE.contains(&condition) {
        return Err(format!(
            "`{text}` under `{condition}`: only macOS and iOS have frameworks: put it under `darwin` or `ios`"
        ));
    }
    Ok(())
}

/// A `system` condition: one a native target's build has (a library is linked, so WebAssembly's
/// and host packages' conditions never apply).
pub(super) fn check_target_condition(condition: &str) -> Result<(), String> {
    const TARGET: &[&str] = &[
        "native", "ios", "darwin", "android", "linux", "win32", "default",
    ];
    if TARGET.contains(&condition) {
        return Ok(());
    }
    Err(format!(
        "`{condition}` is not a condition of a native target: a C library's are {}",
        TARGET
            .iter()
            .map(|c| format!("`{c}`"))
            .collect::<Vec<_>>()
            .join(", ")
    ))
}

/// Whether `path` is `/`-separated plain names, safe to write into a `#include`: letters,
/// digits, `_`, `-`, `+` and `.`; no `.` or `..` segment, and none that reads as a flag.
fn is_header_path(path: &str) -> bool {
    path.split('/').all(|segment| {
        !segment.is_empty()
            && segment != "."
            && segment != ".."
            && !segment.starts_with('-')
            && segment
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "_-+.".contains(c))
    })
}

/// `Ok` for a `sources` entry (under `platforms`' `condition`, if any): a `/`-separated relative
/// path of a C file, or of an Objective-C one under `darwin`, the only target that compiles them.
/// Where it may be is [`Reader::check_shipped`]'s. C++ and Zig need a C++ standard library per
/// target and `zig build`: they aren't here yet.
fn check_source(text: &str, condition: Option<&str>) -> Result<(), String> {
    let inside = !text.is_empty()
        && !text.starts_with('/')
        && !text.contains('\\')
        && !text.contains(':')
        && !text
            .split('/')
            .any(|p| p == ".." || p == "." || p.is_empty());
    if !inside {
        return Err(format!(
            "`{text}` is not a source of the package: a `/`-separated path under `{C_SOURCES_DIR}/` (`{C_SOURCES_DIR}/lib.c`)"
        ));
    }
    if text.ends_with(".m") {
        return match condition {
            Some(c) if APPLE.contains(&c) => Ok(()),
            Some(other) => Err(format!(
                "`{text}` under `{other}`: only macOS and iOS compile an Objective-C file: put it under `darwin` or `ios`"
            )),
            None => Err(format!(
                "`{text}` is an Objective-C file, which only macOS and iOS compile: list it in `platforms.darwin.sources` or `platforms.ios.sources`"
            )),
        };
    }
    if !text.ends_with(".c") {
        return Err(format!(
            "`{text}` is not a C file: `sources` builds `.c` files for now (and `.m` under `platforms.darwin`)"
        ));
    }
    Ok(())
}

/// A `crate` entry: the directory of a Rust crate under `native/` (`native/md`, or `native`
/// itself), `/`-separated plain names, as the package ships it. A trailing `/` is dropped.
fn check_crate_dir(text: &str) -> Result<String, String> {
    let dir = text.strip_suffix('/').unwrap_or(text);
    let under = dir == C_SOURCES_DIR
        || dir
            .strip_prefix(C_SOURCES_DIR)
            .is_some_and(|rest| rest.starts_with('/') && is_header_path(&rest[1..]));
    if !under {
        return Err(format!(
            "`{text}` is not a crate of the package: the `/`-separated path of its directory under `{C_SOURCES_DIR}/` (`{C_SOURCES_DIR}/md`), which holds its `Cargo.toml` and `Cargo.lock`"
        ));
    }
    Ok(dir.to_string())
}

/// `Ok` for an `includes` entry: a `/`-separated directory under `native/`, which is what the
/// package ships and what its build is keyed on (a directory elsewhere would be neither).
fn check_include(text: &str) -> Result<(), String> {
    let inside = text.starts_with(&format!("{C_SOURCES_DIR}/"))
        && !text.contains('\\')
        && !text.contains(':')
        && !text
            .split('/')
            .any(|p| p == ".." || p == "." || p.is_empty());
    match inside {
        true => Ok(()),
        false => Err(format!(
            "`{text}` is not an include directory of the package: a `/`-separated path under `{C_SOURCES_DIR}/` (`{C_SOURCES_DIR}/include`)"
        )),
    }
}

/// `Ok` for a `defines` key: a C identifier, so it stays one argument's name.
fn check_define(name: &str) -> Result<(), String> {
    let ok = name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
    match ok {
        true => Ok(()),
        false => Err(format!("`{name}` is not a C macro name")),
    }
}

/// `Ok` for a header entry: `<name.h>`, or a `/`-separated path inside the package.
fn check_header(text: &str) -> Result<(), String> {
    if let Some(inner) = text.strip_prefix('<').and_then(|t| t.strip_suffix('>')) {
        return match is_header_path(inner) {
            true => Ok(()),
            false => Err(format!("`{text}` is not a header name")),
        };
    }
    match is_header_path(text) {
        true => Ok(()),
        false => Err(format!(
            "`{text}` is not a header of the package: a `/`-separated path inside it (`native/lib.h`), or `<name.h>` for a C library header"
        )),
    }
}
