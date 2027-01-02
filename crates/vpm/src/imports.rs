//! Conditional imports, Node's `imports` field (CONTRACT: docs/internals/contracts/manifest.md):
//! a package (or the standard library, `std/imports.velt`) maps `#name` specifiers to one of
//! several files, chosen by the build's conditions.
//!
//! ```ts ignore
//! imports: {
//!   "#transport": { js: "./src/transport/js.velt", default: "./src/transport/native.velt" },
//!   "#config": "./src/config.velt",          // one file: the same as { default: … }
//! },
//! ```
//!
//! A build has a set of conditions ([`conditions`]: `native` or `wasm`, the operating system or
//! `wasi`/`js`, [`DEVELOPMENT`] when it is no `--release` one, the condition of the host package a
//! `--host` build is for (`crate::host`), always `default`). The first variant, in the order
//! written, whose condition the build has wins; `default` matches every build and so comes last. A
//! `#name` resolves only in the package that defines it (its own modules' imports); the compiler checks that the variants
//! of one name export the same API.

use std::collections::BTreeMap;
use std::path::{Component, Path};

use velt_common::target::System;

/// The standard library's map, in the std root: `export const imports: Imports = { … }`, its
/// variants `./`-relative to the std root.
pub const STD_IMPORTS_FILE: &str = "imports.velt";

/// The condition every build has: the variant used when no other one applies.
pub const DEFAULT: &str = "default";

/// The built-in conditions, which the target sets. `native` and `wasm` split the targets;
/// `darwin`, `linux` and `win32` (Node's `process.platform` names) refine `native`; `ios` refines
/// `darwin` and `android` refines `linux` ([`REFINED`]), whose files mostly serve both; and so do
/// `x64` and `arm64` (Node's `process.arch` names), the processor; `wasi` (`wasm32-wasip1`) and
/// `js` (`wasm32-unknown-unknown`, a module the JavaScript glue runs) refine `wasm`; [`BROWSER`] is `velt build --js`'s, and [`DEVELOPMENT`] that of every build but a `--release` one. A variant may also name a host package's condition (`crate::host`), which only
/// a `--host` build for that package has, as Node's custom conditions.
pub const CONDITIONS: &[&str] = &[
    "native",
    "ios",
    "darwin",
    "android",
    "linux",
    "win32",
    "x64",
    "arm64",
    "wasm",
    "wasi",
    "js",
    BROWSER,
    DEVELOPMENT,
    DEFAULT,
];

/// The condition of everything but a `--release` build: `velt dev`, `run`, `test`, `check`, the
/// language server and a plain `velt build` (with `--js` too), for the packages a program depends on
/// as for its own. The command alone sets it, on every target. The standard library's map doesn't
/// name it, so std's unit is one for both kinds of build.
pub const DEVELOPMENT: &str = "development";

/// `conditions`, with [`DEVELOPMENT`] before [`DEFAULT`] when `on`.
pub fn with_development(mut conditions: Vec<String>, on: bool) -> Vec<String> {
    if on {
        let at = conditions.len().saturating_sub(1);
        conditions.insert(at, DEVELOPMENT.to_string());
    }
    conditions
}

/// The condition of the modules written as JavaScript for a page (`velt build --js`), which no
/// target sets: `js` is a program compiled to WebAssembly, that runs on a server too.
pub const BROWSER: &str = "browser";

/// The conditions of a system that has a more general one's too, and that one: an iOS build takes
/// the `ios` variant where there is one, else the `darwin` one.
pub(crate) const REFINED: &[(&str, &str)] = &[("ios", "darwin"), ("android", "linux")];

/// The condition in `earlier` (the ones written before `condition`) that every build with
/// `condition` has too, so that its variant is never chosen: only for the systems of [`REFINED`].
pub(crate) fn hidden_by<'a>(condition: &str, earlier: &[&'a str]) -> Option<&'a str> {
    let (_, general) = REFINED.iter().find(|(c, _)| *c == condition)?;
    let hides = |c: &&&str| **c == "native" || *c == general;
    earlier.iter().find(hides).copied()
}

/// The condition of a native build, whose tasks the executor in Velt runs (#2649): only the
/// standard library's map names it (its sockets on the Velt reactor), and the loader adds it
/// ([`with_std_scheduler`]). Not a platform.
pub const STD_SCHEDULER: &str = "std-scheduler";

/// `conditions` with [`STD_SCHEDULER`] before [`DEFAULT`] when they are a native build's.
pub fn with_std_scheduler(mut conditions: Vec<String>) -> Vec<String> {
    if conditions.iter().any(|c| c == "native") {
        let at = conditions.len().saturating_sub(1);
        conditions.insert(at, STD_SCHEDULER.to_string());
    }
    conditions
}

/// The condition of a build that links a debug runtime (#2196 track K): only the standard
/// library's map names it, for the string core's debug-only work (the `VELT_RC_STATS` counters and
/// the invariant checks a debug runtime compiles in), and the loader adds it
/// ([`with_debug_runtime`]). Not a platform, nor the build's optimization: `velt build --release`
/// that links a debug runtime has it, as that runtime counts and checks.
pub const DEBUG_RUNTIME: &str = "debug-runtime";

/// The condition of a WebAssembly build for several threads (`wasm32-unknown-unknown-threads`,
/// docs/internals/design/wasm-threads.md): only the standard library's map names it, for the parts
/// of the executor, the heap and the output that a program of one thread has simpler. A variant
/// under it comes before the ones under `wasm` and `js`, which such a build has too.
pub const THREADS: &str = "threads";

/// The conditions only the standard library's map names.
pub const STD_ONLY: &[&str] = &[STD_SCHEDULER, DEBUG_RUNTIME, THREADS];

/// `conditions`, with [`DEBUG_RUNTIME`] before [`DEFAULT`] when `on`.
pub fn with_debug_runtime(mut conditions: Vec<String>, on: bool) -> Vec<String> {
    if on {
        let at = conditions.len().saturating_sub(1);
        conditions.insert(at, DEBUG_RUNTIME.to_string());
    }
    conditions
}

/// One file of a `#name` entry, under one condition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variant {
    /// A name of [`CONDITIONS`], or a host package's condition.
    pub condition: String,
    /// The file, `./`-relative to the package root (to the std root for std's map), with its
    /// source extension: `./src/transport/js.velt`.
    pub target: String,
}

/// `#name` → its variants, in the order written (a plain string is one [`DEFAULT`] variant).
pub type ImportMap = BTreeMap<String, Vec<Variant>>;

/// Whether `spec` is a conditional import (`#transport`).
pub fn is_specifier(spec: &str) -> bool {
    spec.starts_with('#')
}

/// The conditions of a build for target triple `triple` and, with `--host`, the condition of its
/// host package (`host`), [`DEFAULT`] included.
pub fn conditions(triple: &str, host: Option<&str>) -> Vec<String> {
    let mut out: Vec<&str> = vec![];
    if triple.starts_with("wasm") && triple.contains("-wasi") {
        out.extend(["wasm", "wasi"]);
    } else if triple.starts_with("wasm") {
        out.extend(["wasm", "js"]);
        if triple.ends_with("-threads") {
            out.push(THREADS);
        }
    } else {
        out.push("native");
        out.extend_from_slice(match System::of(triple) {
            Some(System::MacOs) => &["darwin"],
            Some(System::Ios { .. }) => &["ios", "darwin"],
            Some(System::Linux) => &["linux"],
            Some(System::Android) => &["android", "linux"],
            Some(System::Windows) => &["win32"],
            Some(System::Wasi | System::Web) | None => &[],
        });
        if triple.starts_with("x86_64") {
            out.push("x64");
        } else if triple.starts_with("aarch64") || triple.starts_with("arm64") {
            out.push("arm64");
        }
    }
    out.extend(host);
    out.push(DEFAULT);
    out.into_iter().map(str::to_string).collect()
}

/// The variant a build with `conditions` uses: the first whose condition it has.
pub fn select<'a>(variants: &'a [Variant], conditions: &[String]) -> Option<&'a Variant> {
    variants.iter().find(|v| conditions.contains(&v.condition))
}

/// One target per set of conditions a build can have: what [`target_selecting`] tries.
const REPRESENTATIVE_TARGETS: &[&str] = &[
    "x86_64-unknown-linux-gnu",
    "aarch64-apple-darwin",
    "x86_64-pc-windows-msvc",
    "wasm32-wasip1",
    "wasm32-unknown-unknown",
    "aarch64-apple-ios",
    "aarch64-linux-android",
];

/// A target whose build uses the file `target` (a variant's `./`-relative path) for some `#name`
/// of `map`, when a build for `host` does not: the editor checks an open variant as the build
/// that uses it. `None` when `host` uses it, or no `#name` names it.
pub fn target_selecting(map: &ImportMap, target: &str, host: &str) -> Option<&'static str> {
    // `./src//js.velt` and `./src/./js.velt` name `src/js.velt`.
    let file = |t: &str| -> Vec<String> {
        t.split('/')
            .filter(|s| !s.is_empty() && *s != ".")
            .map(str::to_string)
            .collect()
    };
    let wanted = file(target);
    let uses = |triple: &str| {
        let conditions = conditions(triple, None);
        map.values()
            .filter_map(|variants| select(variants, &conditions))
            .any(|v| file(&v.target) == wanted)
    };
    if uses(host) {
        return None;
    }
    REPRESENTATIVE_TARGETS.iter().copied().find(|t| uses(t))
}

/// Check a key: `#` and `/`-separated segments of ASCII letters, digits, `_` and `-`.
pub(crate) fn check_key(key: &str) -> Result<(), String> {
    let ok = key.strip_prefix('#').is_some_and(|name| {
        !name.is_empty()
            && name.split('/').all(|seg| {
                !seg.is_empty()
                    && seg
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            })
    });
    if ok {
        Ok(())
    } else if key.contains('*') {
        Err(format!(
            "`{key}`: patterns (`#name/*`) are not supported: list each name (`#io/file`)"
        ))
    } else {
        Err(format!(
            "`{key}` is not a conditional import: write `#` and a name (`#transport`, `#io/file`)"
        ))
    }
}

/// Whether `name` has a condition's spelling: a lowercase letter, then lowercase letters, digits
/// and `-`.
fn condition_spelling(name: &str) -> bool {
    name.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Check a variant's condition: a built-in one, or, when `hosts` (a package's map, not std's), a
/// host package's (any name spelled as one).
pub(crate) fn check_condition(condition: &str, hosts: bool) -> Result<(), String> {
    if !hosts && condition == DEVELOPMENT {
        return Err(format!(
            "`{DEVELOPMENT}`: the standard library is the same in every kind of build"
        ));
    }
    if !hosts && STD_ONLY.contains(&condition) {
        return Ok(());
    }
    if hosts && STD_ONLY.contains(&condition) {
        return Err(format!(
            "`{condition}` is the standard library's own condition: a package names the built-in \
             ones ({}) or a host package's",
            CONDITIONS.join(", ")
        ));
    }
    if CONDITIONS.contains(&condition) || (hosts && condition_spelling(condition)) {
        return Ok(());
    }
    if !hosts {
        return Err(format!(
            "unknown condition `{condition}`: the standard library names only the built-in ones \
             ({})",
            CONDITIONS.join(", ")
        ));
    }
    Err(format!(
        "`{condition}` is not a condition: the built-in ones are {}, and a host package's is \
         lowercase letters, digits and `-`",
        CONDITIONS.join(", ")
    ))
}

/// Check the condition a host package gives its builds (`crate::host`): spelled as one, and not
/// a built-in one, which the target sets.
pub(crate) fn check_host_condition(condition: &str) -> Result<(), String> {
    if CONDITIONS.contains(&condition) || STD_ONLY.contains(&condition) {
        return Err(format!(
            "`{condition}` is a built-in condition, which the target or the command sets: name the host's own"
        ));
    }
    if !condition_spelling(condition) {
        return Err(format!(
            "`{condition}`: a host's condition is a lowercase letter, then lowercase letters, \
             digits and `-`"
        ));
    }
    Ok(())
}

/// Check a variant's file: `./`-relative, `/`-separated, inside the package (below `src/` when
/// `src` is set, as a package's modules are), naming a source file by its extension.
pub(crate) fn check_target(target: &str, src: bool) -> Result<(), String> {
    let Some(rel) = target.strip_prefix("./") else {
        return Err(format!(
            "`{target}`: a variant is a `./`-relative path (`./src/x.velt`)"
        ));
    };
    let inside = !rel.contains('\\')
        && Path::new(rel)
            .components()
            .all(|c| matches!(c, Component::Normal(_)));
    if !inside {
        return Err(format!(
            "`{target}`: a variant must be a `/`-separated path inside the package"
        ));
    }
    if src && !rel.starts_with("src/") {
        return Err(format!(
            "`{target}`: a variant is one of the package's modules, below `./src/`"
        ));
    }
    if !crate::sources::is_source_name(rel) {
        return Err(format!(
            "`{target}`: name the file with its extension (`.velt`, `.ts` or `.tsx`)"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn variants(list: &[(&str, &str)]) -> Vec<Variant> {
        list.iter()
            .map(|(c, t)| Variant {
                condition: c.to_string(),
                target: t.to_string(),
            })
            .collect()
    }

    #[test]
    fn the_std_scheduler_condition_is_std_only_and_native_only() {
        let native = conditions("aarch64-apple-darwin", None);
        assert_eq!(
            with_std_scheduler(native),
            ["native", "darwin", "arm64", STD_SCHEDULER, "default"]
        );
        let js = conditions("wasm32-unknown-unknown", None);
        assert_eq!(with_std_scheduler(js.clone()), js);
        let wasi = conditions("wasm32-wasip1", None);
        assert_eq!(with_std_scheduler(wasi.clone()), wasi);
        assert!(check_condition(STD_SCHEDULER, false).is_ok());
        assert!(check_condition(STD_SCHEDULER, true).is_err());
        assert!(check_host_condition(STD_SCHEDULER).is_err());
    }

    #[test]
    fn the_debug_runtime_condition_is_std_only_on_every_target() {
        for triple in [
            "x86_64-unknown-linux-gnu",
            "wasm32-wasip1",
            "wasm32-unknown-unknown",
        ] {
            let base = conditions(triple, None);
            let with = with_debug_runtime(base.clone(), true);
            assert_eq!(with[with.len() - 2], DEBUG_RUNTIME, "{triple}");
            assert_eq!(with.last().map(String::as_str), Some(DEFAULT));
            assert_eq!(with_debug_runtime(base.clone(), false), base);
        }
        assert!(check_condition(DEBUG_RUNTIME, false).is_ok());
        assert!(check_condition(DEBUG_RUNTIME, true)
            .is_err_and(|e| e.contains("the standard library's own condition")));
        assert!(check_host_condition(DEBUG_RUNTIME).is_err());
    }
    #[test]
    fn conditions_per_target() {
        assert_eq!(
            conditions("aarch64-apple-darwin", None),
            ["native", "darwin", "arm64", "default"]
        );
        assert_eq!(
            conditions("x86_64-apple-darwin", None),
            ["native", "darwin", "x64", "default"]
        );
        for ios in ["aarch64-apple-ios", "aarch64-apple-ios-sim"] {
            assert_eq!(
                conditions(ios, None),
                ["native", "ios", "darwin", "arm64", "default"]
            );
        }
        assert_eq!(
            conditions("x86_64-linux-android", None),
            ["native", "android", "linux", "x64", "default"]
        );
        // Another system of Apple's has no macOS files.
        assert_eq!(
            conditions("aarch64-apple-tvos", None),
            ["native", "arm64", "default"]
        );
        assert_eq!(
            conditions("x86_64-unknown-linux-gnu", None),
            ["native", "linux", "x64", "default"]
        );
        assert_eq!(
            conditions("aarch64-unknown-linux-musl", None),
            ["native", "linux", "arm64", "default"]
        );
        assert_eq!(
            conditions("x86_64-pc-windows-msvc", None),
            ["native", "win32", "x64", "default"]
        );
        assert_eq!(
            conditions("aarch64-pc-windows-msvc", None),
            ["native", "win32", "arm64", "default"]
        );
        assert_eq!(
            conditions("wasm32-wasip1", None),
            ["wasm", "wasi", "default"]
        );
        assert_eq!(
            conditions("wasm32-unknown-unknown", None),
            ["wasm", "js", "default"]
        );
        assert_eq!(
            conditions("wasm32-unknown-unknown-threads", None),
            ["wasm", "js", "threads", "default"]
        );
        // A host package's condition comes after the target's.
        assert_eq!(
            conditions("wasm32-unknown-unknown", Some("edge")),
            ["wasm", "js", "edge", "default"]
        );
        for triple in [
            "aarch64-apple-darwin",
            "wasm32-wasip1",
            "wasm32-unknown-unknown",
        ] {
            assert!(conditions(triple, None)
                .iter()
                .all(|c| CONDITIONS.contains(&c.as_str())));
        }
        for ok in ["edge", "my-host2"] {
            assert!(
                check_condition(ok, true).is_ok() && check_host_condition(ok).is_ok(),
                "{ok}"
            );
        }
        for bad in ["Edge", "2x", "", "a_b", "a.b"] {
            assert!(
                check_condition(bad, true).is_err() && check_host_condition(bad).is_err(),
                "{bad}"
            );
        }
        let err = check_host_condition("js").unwrap_err();
        assert!(err.contains("built-in condition"), "{err}");
        assert!(check_condition("js", true).is_ok());
    }

    /// The command sets it, on every target; neither std's map nor a host package may name it.
    #[test]
    fn the_development_condition_is_a_package_s_on_every_target() {
        for triple in ["x86_64-unknown-linux-gnu", "wasm32-unknown-unknown"] {
            let base = conditions(triple, None);
            let with = with_development(base.clone(), true);
            assert_eq!(with[with.len() - 2..], [DEVELOPMENT, DEFAULT], "{triple}");
            assert_eq!(with_development(base.clone(), false), base);
        }
        assert!(check_condition(DEVELOPMENT, true).is_ok());
        assert!(check_condition(DEVELOPMENT, false).is_err());
        assert!(check_host_condition(DEVELOPMENT).is_err());
    }

    #[test]
    fn the_first_variant_the_build_has_wins() {
        let v = variants(&[
            ("js", "./src/js.velt"),
            ("wasm", "./src/wasm.velt"),
            ("default", "./src/native.velt"),
        ]);
        let pick = |triple: &str| select(&v, &conditions(triple, None)).map(|v| v.target.as_str());
        // A host's variant comes before the target's when written first.
        let edge = variants(&[("edge", "./src/w.velt"), ("js", "./src/js.velt")]);
        let on = |host| select(&edge, &conditions("wasm32-unknown-unknown", host));
        assert_eq!(
            on(Some("edge")).map(|v| v.target.as_str()),
            Some("./src/w.velt")
        );
        assert_eq!(on(None).map(|v| v.target.as_str()), Some("./src/js.velt"));
        assert_eq!(pick("wasm32-unknown-unknown"), Some("./src/js.velt"));
        assert_eq!(pick("wasm32-wasip1"), Some("./src/wasm.velt"));
        assert_eq!(pick("x86_64-unknown-linux-gnu"), Some("./src/native.velt"));
        // Without `default`, a build no variant names has none.
        let no_default = variants(&[("js", "./src/js.velt")]);
        assert_eq!(
            select(&no_default, &conditions("wasm32-wasip1", None)),
            None
        );
    }

    #[test]
    fn a_system_takes_its_own_variant_else_its_relatives() {
        let both = variants(&[("ios", "./src/i.velt"), ("darwin", "./src/d.velt")]);
        let one = variants(&[("darwin", "./src/d.velt"), ("default", "./src/o.velt")]);
        let pick = |v: &[Variant], t: &str| select(v, &conditions(t, None)).unwrap().target.clone();
        assert_eq!(pick(&both, "aarch64-apple-ios"), "./src/i.velt");
        assert_eq!(pick(&both, "aarch64-apple-darwin"), "./src/d.velt");
        assert_eq!(pick(&one, "aarch64-apple-ios"), "./src/d.velt");
        assert_eq!(pick(&one, "aarch64-linux-android"), "./src/o.velt");
        assert_eq!(hidden_by("ios", &["linux", "darwin"]), Some("darwin"));
        assert_eq!(hidden_by("android", &["native"]), Some("native"));
        assert_eq!(hidden_by("ios", &["linux", "arm64"]), None);
        assert_eq!(hidden_by("darwin", &["native", "ios"]), None);
    }

    #[test]
    fn a_variant_the_host_does_not_use_gets_a_target_that_does() {
        let map = ImportMap::from([(
            "#io".to_string(),
            variants(&[
                ("js", "./src/io/js.velt"),
                ("win32", "./src/io/win.velt"),
                ("ios", "./src/io/ios.velt"),
                ("default", "./src/io/native.velt"),
            ]),
        )]);
        let host = "aarch64-apple-darwin";
        assert_eq!(
            target_selecting(&map, "./src/io/js.velt", host),
            Some("wasm32-unknown-unknown")
        );
        assert_eq!(
            target_selecting(&map, "./src/io/win.velt", host),
            Some("x86_64-pc-windows-msvc")
        );
        assert_eq!(
            target_selecting(&map, "./src/io/ios.velt", host),
            Some("aarch64-apple-ios")
        );
        assert_eq!(target_selecting(&map, "./src/io/native.velt", host), None);
        assert_eq!(target_selecting(&map, "./src/other.velt", host), None);
        assert_eq!(
            target_selecting(&map, "./src//io/./js.velt", host),
            Some("wasm32-unknown-unknown")
        );
        assert_eq!(
            conditions("aarch64-apple-macos", None),
            ["native", "darwin", "arm64", "default"]
        );
        // Any WebAssembly triple is `wasm`, never `native`.
        assert_eq!(
            conditions("wasm64-unknown-unknown", None),
            ["wasm", "js", "default"]
        );
    }

    #[test]
    fn keys_conditions_and_targets() {
        for ok in ["#transport", "#io/file", "#a-b_c1"] {
            assert!(check_key(ok).is_ok(), "{ok}");
        }
        for bad in [
            "transport",
            "#",
            "#/x",
            "#x/",
            "#a b",
            "#x//y",
            "##x",
            "#a.b",
        ] {
            assert!(check_key(bad).is_err(), "{bad}");
        }
        assert!(check_key("#io/*").unwrap_err().contains("patterns"));
        assert!(check_condition("js", false).is_ok());
        assert!(check_condition("edge", false)
            .unwrap_err()
            .contains("only the built-in"));
        let err = check_condition("No_de", true).unwrap_err();
        assert!(err.contains("native, ios, darwin"), "{err}");
        assert!(check_target("./src/a/b.velt", true).is_ok());
        assert!(check_target("./net/x.velt", false).is_ok());
        for (bad, why) in [
            ("src/a.velt", "`./`-relative"),
            ("./src/../../x.velt", "inside the package"),
            ("./src\\a.velt", "inside the package"),
            ("./lib/a.velt", "below `./src/`"),
            ("./src/a", "extension"),
            ("./src/a.d.ts", "extension"),
        ] {
            let err = check_target(bad, true).unwrap_err();
            assert!(err.contains(why), "{bad}: {err}");
        }
    }
}
