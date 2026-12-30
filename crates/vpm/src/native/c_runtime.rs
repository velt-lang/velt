//! The C runtime of a crate's DLL on Windows. Rust's MSVC targets and the C compiler that build scripts
//! use link Visual C++'s from DLLs (`/MD`: `vcruntime140.dll`, `msvcp140.dll` for C++), which come with
//! Visual Studio or its redistributable and not with Windows. A program that uses the package would not
//! start on a machine without them.
//!
//! So a crate is built with `crt-static`, which build scripts see too (the `cc` crate compiles with
//! `/MT` then): Visual C++'s part is in the DLL. The Universal CRT, part of Windows 10 and later, stays
//! the system's `ucrtbase.dll` ([`LINK_ARGS`]), so the DLL has the heap, the `errno` and the files of
//! the program and of its other libraries: what one allocates another may free.
//!
//! A crate that says itself which runtime it wants gets that one ([`is_chosen`]), and one that doesn't
//! link this way (it has a library compiled for the DLLs) is linked as cargo does by itself. Whoever
//! builds a DLL that needs the redistributable is told ([`redistributable`]).

use std::path::Path;

use super::crate_tools;

/// Part of a bundle's key, for the targets this [`applies`] to: raised when a crate's DLL gets another
/// runtime.
pub(super) const VERSION: &str = "c runtime 1";

/// rustc's flags for the whole build: Visual C++'s runtime from its static libraries.
pub(super) const RUSTC_FLAGS: [&str; 2] = ["-C", "target-feature=+crt-static"];

/// Of the static runtime all but the Universal CRT, which is linked as a DLL.
pub(super) const LINK_ARGS: [&str; 4] = [
    "-C",
    "link-arg=/NODEFAULTLIB:libucrt.lib",
    "-C",
    "link-arg=/DEFAULTLIB:ucrt.lib",
];

/// Whether `target` is one whose crates have Visual C++'s runtime.
pub(super) fn applies(target: &str) -> bool {
    target.ends_with("-windows-msvc")
}

/// Whether rustc's flags that the author of the crate at `root` gives say how the runtime is linked.
pub(super) fn is_chosen(root: &Path, target: &str) -> bool {
    let files = crate_tools::cargo_configs(root, crate_tools::cargo_home(root));
    let env = |name: &str| std::env::var(name).ok();
    chosen_in(&files, target, &env, &|| target_cfg(root, target))
}

/// What holds for `target`, a line each (`windows`, `target_os="windows"`), as the crate's rustc says.
fn target_cfg(root: &Path, target: &str) -> Option<String> {
    let o = std::process::Command::new(super::crate_build::rustc())
        .args(["--print", "cfg", "--target", target])
        .current_dir(root)
        .output();
    let o = o.ok().filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&o.stdout).into_owned())
}

/// Of the places with flags those count that cargo takes them from ([`crate_tools::configure`]): the
/// variables of a build before the `files`, and in those a `target`'s before the `build` ones.
fn chosen_in(
    files: &[toml::Table],
    target: &str,
    env: &dyn Fn(&str) -> Option<String>,
    cfg: &dyn Fn() -> Option<String>,
) -> bool {
    const FLAG: &str = "crt-static";
    if let Some(flags) = env("CARGO_ENCODED_RUSTFLAGS").or_else(|| env("RUSTFLAGS")) {
        return flags.contains(FLAG);
    }
    let says = |flags: &toml::Value| match flags {
        toml::Value::String(s) => s.contains(FLAG),
        toml::Value::Array(a) => a
            .iter()
            .filter_map(|f| f.as_str())
            .any(|f| f.contains(FLAG)),
        _ => false,
    };
    let of_target = target.to_uppercase().replace(['-', '.'], "_");
    let variables = [
        "CARGO_BUILD_RUSTFLAGS".to_string(),
        format!("CARGO_TARGET_{of_target}_RUSTFLAGS"),
    ];
    if (variables.iter()).any(|name| env(name).is_some_and(|flags| flags.contains(FLAG))) {
        return true;
    }
    let targets: Vec<(&String, &toml::Value)> = (files.iter())
        .filter_map(|file| file.get("target")?.as_table())
        .flatten()
        .filter(|(name, _)| *name == target || name.starts_with("cfg("))
        .filter_map(|(name, t)| Some((name, t.get("rustflags")?)))
        .collect();
    if targets.is_empty() {
        let mut of_build = files
            .iter()
            .filter_map(|f| f.get("build")?.get("rustflags"));
        return of_build.any(says);
    }
    (targets.into_iter())
        .filter(|(_, flags)| says(flags))
        .any(|(name, _)| name == target || holds(name, cfg()))
}

/// Whether the `cfg(…)` named `name` holds where the lines of `cfg` do. One that can't be told does: the
/// crate is built as cargo does by itself then.
fn holds(name: &str, cfg: Option<String>) -> bool {
    use syn::{punctuated::Punctuated, Meta, Token};
    fn one(meta: &Meta, cfg: &str) -> Option<bool> {
        let line = match meta {
            Meta::Path(p) => p.get_ident()?.to_string(),
            Meta::NameValue(v) => {
                let syn::Expr::Lit(value) = &v.value else {
                    return None;
                };
                let syn::Lit::Str(value) = &value.lit else {
                    return None;
                };
                format!("{}=\"{}\"", v.path.get_ident()?, value.value())
            }
            Meta::List(list) => {
                let parts = Punctuated::<Meta, Token![,]>::parse_terminated;
                let parts = list.parse_args_with(parts).ok()?;
                let parts: Option<Vec<bool>> = parts.iter().map(|m| one(m, cfg)).collect();
                let parts = parts?;
                return match list.path.get_ident()?.to_string().as_str() {
                    "cfg" | "all" => Some(parts.iter().all(|p| *p)),
                    "any" => Some(parts.iter().any(|p| *p)),
                    "not" => parts.first().map(|p| !p),
                    _ => None,
                };
            }
        };
        Some(cfg.lines().any(|l| l.trim_end() == line))
    }
    let told = || one(&syn::parse_str(name).ok()?, &cfg?);
    told().unwrap_or(true)
}

/// Whether cargo failed (it `said` so) at a step that the way the runtime is linked decides: the link, or
/// a build script, which may look for a library built for one of them. An error of the code is none.
pub(super) fn may_be_why(said: &str) -> bool {
    said.contains("error: linking with `")
        || said.contains("failed to run custom build command for `")
}

/// The DLLs of Visual C++'s redistributable that `dll` imports, sorted.
pub(super) fn redistributable(dll: &Path) -> Result<Vec<String>, String> {
    use object::Object;
    let failed = |e: String| format!("cannot read the imports of `{}`: {e}", dll.display());
    let data = std::fs::read(dll).map_err(|e| failed(e.to_string()))?;
    let file = object::File::parse(&*data).map_err(|e| failed(e.to_string()))?;
    let imports = file.imports().map_err(|e| failed(e.to_string()))?;
    let mut names: Vec<String> = imports
        .iter()
        .map(|i| String::from_utf8_lossy(i.library()).to_lowercase())
        .filter(|name| is_redistributable(name))
        .collect();
    names.sort();
    names.dedup();
    Ok(names)
}

/// Whether the DLL `name` (in lower case) is Visual C++'s and not Windows': `vcruntime140_1.dll`,
/// `msvcp140_atomic_wait.dll`. Windows has a `msvcp_win.dll` and an `msvcrt.dll` of its own.
fn is_redistributable(name: &str) -> bool {
    let families = ["vcruntime", "msvcp", "concrt", "vccorlib", "vcomp", "vcamp"];
    families.iter().any(|family| {
        name.strip_prefix(family)
            .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TARGET: &str = "x86_64-pc-windows-msvc";

    const CFG: &str = "debug_assertions\ntarget_env=\"msvc\"\ntarget_os=\"windows\"\nwindows\n";

    fn chosen(file: &str, env: &[(&str, &str)]) -> bool {
        let env = |name: &str| {
            let found = env.iter().find(|(n, _)| *n == name);
            found.map(|(_, v)| v.to_string())
        };
        let cfg = || Some(CFG.to_string());
        chosen_in(&[file.parse().unwrap()], TARGET, &env, &cfg)
    }

    const FLAGS: &str = "rustflags = [\"-C\", \"target-feature=-crt-static\"]\n";

    /// The author may say it in each place cargo takes rustc's flags from.
    #[test]
    fn the_author_s_choice_is_found_wherever_it_is() {
        assert!(!chosen("", &[]));
        for place in ["build", "target.x86_64-pc-windows-msvc"] {
            assert!(chosen(&format!("[{place}]\n{FLAGS}"), &[]), "{place}");
        }
        let text = "[build]\nrustflags = \"-C target-feature=+crt-static\"\n";
        assert!(chosen(text, &[]));
        // Another target's, and flags that say nothing of it.
        assert!(!chosen(&format!("[target.t-linux]\n{FLAGS}"), &[]));
        let other = "rustflags = [\"-C\", \"target-cpu=x\"]\n";
        assert!(!chosen(&format!("[build]\n{other}"), &[]));
        for name in [
            "RUSTFLAGS",
            "CARGO_ENCODED_RUSTFLAGS",
            "CARGO_BUILD_RUSTFLAGS",
            "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS",
        ] {
            let env = [(name, "-Ctarget-feature=-crt-static")];
            assert!(chosen("", &env), "{name}");
        }
        // Flags that cargo doesn't take, as it has others.
        let build = format!("[build]\n{FLAGS}");
        assert!(!chosen(&build, &[("RUSTFLAGS", "-C target-cpu=x")]));
        let target = format!("{build}[target.{TARGET}]\n{other}");
        assert!(!chosen(&target, &[]));
    }

    /// Flags for musl programs are often under a `cfg` of Linux, and say nothing of Windows.
    #[test]
    fn a_cfg_counts_where_it_holds() {
        for (cfg, holds) in [
            ("windows", true),
            ("target_os = \"windows\"", true),
            ("all(windows, target_env = \"msvc\")", true),
            ("any(unix, windows)", true),
            ("not(unix)", true),
            ("target_os = \"linux\"", false),
            ("all(windows, target_env = \"gnu\")", false),
            ("not(windows)", false),
            // It can't be told.
            ("version(\"1.0\")", true),
        ] {
            let text = format!("[target.'cfg({cfg})']\n{FLAGS}");
            assert_eq!(chosen(&text, &[]), holds, "{cfg}");
        }
        assert!(holds("cfg(unix)", None));
    }

    #[test]
    fn windows_own_dlls_are_told_from_the_redistributable_s() {
        for name in [
            "vcruntime140.dll",
            "vcruntime140_1.dll",
            "msvcp140.dll",
            "msvcp140_atomic_wait.dll",
            "concrt140.dll",
            "vcomp140.dll",
        ] {
            assert!(is_redistributable(name), "{name}");
        }
        for name in [
            "kernel32.dll",
            "ucrtbase.dll",
            "msvcrt.dll",
            "msvcp_win.dll",
            "api-ms-win-crt-runtime-l1-1-0.dll",
        ] {
            assert!(!is_redistributable(name), "{name}");
        }
    }

    /// A crate is built a second time only for what the runtime may be the reason of.
    #[test]
    fn an_error_of_the_code_is_not_the_runtime_s() {
        assert!(may_be_why(
            "error: linking with `link.exe` failed: exit code: 1120"
        ));
        assert!(may_be_why(
            "error: failed to run custom build command for `md v0.1.0`"
        ));
        assert!(!may_be_why(
            "error[E0425]: cannot find value `x`\nerror: could not compile `md`"
        ));
    }

    #[test]
    fn only_msvc_targets_have_this_runtime() {
        assert!(applies(TARGET) && applies("aarch64-pc-windows-msvc"));
        assert!(!applies("x86_64-unknown-linux-gnu") && !applies("aarch64-apple-darwin"));
    }
}
