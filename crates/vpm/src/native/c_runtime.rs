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
    chosen_in(&files, target, &|name| std::env::var(name).ok())
}

fn chosen_in(files: &[toml::Table], target: &str, env: &dyn Fn(&str) -> Option<String>) -> bool {
    let says = |flags: &toml::Value| match flags {
        toml::Value::String(s) => s.contains("crt-static"),
        toml::Value::Array(a) => a
            .iter()
            .any(|f| f.as_str().is_some_and(|f| f.contains("crt-static"))),
        _ => false,
    };
    let of_target = target.to_uppercase().replace(['-', '.'], "_");
    let variables = [
        "CARGO_ENCODED_RUSTFLAGS".to_string(),
        "RUSTFLAGS".to_string(),
        "CARGO_BUILD_RUSTFLAGS".to_string(),
        format!("CARGO_TARGET_{of_target}_RUSTFLAGS"),
    ];
    let in_env = |name: &String| env(name).is_some_and(|flags| flags.contains("crt-static"));
    let in_file = |file: &toml::Table| {
        let of_build = file.get("build").and_then(|b| b.get("rustflags"));
        let targets = file.get("target").and_then(|t| t.as_table());
        let of_targets = (targets.into_iter().flatten())
            .filter(|(name, _)| *name == target || name.starts_with("cfg("))
            .filter_map(|(_, t)| t.get("rustflags"));
        of_build.into_iter().chain(of_targets).any(says)
    };
    variables.iter().any(in_env) || files.iter().any(in_file)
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

    fn chosen(file: &str, env: &[(&str, &str)]) -> bool {
        let env = |name: &str| {
            let found = env.iter().find(|(n, _)| *n == name);
            found.map(|(_, v)| v.to_string())
        };
        chosen_in(&[file.parse().unwrap()], TARGET, &env)
    }

    /// The author may say it in each place cargo takes rustc's flags from.
    #[test]
    fn the_author_s_choice_is_found_wherever_it_is() {
        assert!(!chosen("", &[]));
        let flags = "rustflags = [\"-C\", \"target-feature=-crt-static\"]\n";
        for place in ["build", "target.x86_64-pc-windows-msvc", "target.'cfg(x)'"] {
            assert!(chosen(&format!("[{place}]\n{flags}"), &[]), "{place}");
        }
        let text = "[build]\nrustflags = \"-C target-feature=+crt-static\"\n";
        assert!(chosen(text, &[]));
        // Another target's, and flags that say nothing of it.
        assert!(!chosen(&format!("[target.t-linux]\n{flags}"), &[]));
        assert!(!chosen(
            "[build]\nrustflags = [\"-C\", \"target-cpu=x\"]\n",
            &[]
        ));
        for name in [
            "RUSTFLAGS",
            "CARGO_ENCODED_RUSTFLAGS",
            "CARGO_BUILD_RUSTFLAGS",
            "CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS",
        ] {
            let env = [(name, "-Ctarget-feature=-crt-static")];
            assert!(chosen("", &env), "{name}");
        }
        assert!(!chosen("", &[("RUSTFLAGS", "-C target-cpu=x")]));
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
