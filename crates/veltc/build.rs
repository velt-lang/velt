//! Embeds the git commit (`git rev-parse --short HEAD`) as `VELT_GIT_HASH` for `velt --version`.
//! Builds outside a git checkout (or without git) get an empty hash instead of failing.
//!
//! `VELT_RELEASE_TAG` is `v<version>` when this is the release of that version (the commit has
//! the tag, or GitHub Actions builds it for that tag push), else empty: `velt new` pins the
//! packages it takes from the Velt repository to the tag (crates/veltc/src/templates.rs).
//!
//! `velt` exports the words of std's process statics (`velt_process_*`,
//! src/dev/process_statics.rs), mimalloc's functions (`mi_*`, which std's heap hooks call) and the
//! hooks std's objects call out to ([`export_calls_out`]), and nothing else, dynamically (on
//! Windows by name, src/dev/host_exports.rs):
//! `velt dev` loads std's prebuilt hook modules from a shared library that allocates with
//! `velt`'s mimalloc and uses those words (src/driver/std_cache/prebuilt_jit.rs). The words and
//! the call-out hooks' forwards are C ([`compile_host`]), as mimalloc is: no Rust of `velt`'s is
//! called by a program's code.

use std::process::Command;

/// Compile src/dev/host.c (the process statics' words and the forwards of the call-out hooks)
/// into `velt`. The Rust that uses it (src/dev/process_statics.rs, src/dev/calls_out.rs)
/// references its symbols, so the linker keeps its one object.
fn compile_host() {
    cc::Build::new()
        .file("src/dev/host.c")
        .warnings(true)
        .compile("velt_dev_host");
    println!("cargo:rerun-if-changed=src/dev/host.c");
}

include!("src/dev/host_exports.rs");

/// `velt.exe`'s export list on Windows: the module definition file of [`HOST_DATA`] and
/// [`HOST_FUNCTIONS`] by name (a data export is `DATA`: an importer reaches it only through its
/// import address table, never through a thunk).
fn windows_def() -> String {
    let mut text = String::from("EXPORTS\n");
    for name in HOST_DATA {
        text.push_str(&format!("  {name} DATA\n"));
    }
    for name in HOST_FUNCTIONS {
        text.push_str(&format!("  {name}\n"));
    }
    text
}

/// Export the process statics' words and mimalloc's functions from the executables (module
/// docs): a dynamic list on Linux, an export list on macOS, a module definition file of every
/// export, the forwards of [`export_calls_out`] too, on Windows ([`windows_def`]).
fn export_host() {
    let Some(out) = std::env::var_os("OUT_DIR") else {
        return;
    };
    let out = std::path::Path::new(&out);
    let os = std::env::var("CARGO_CFG_TARGET_OS");
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|e| e == "msvc");
    if os.as_deref() == Ok("windows") && msvc {
        let path = out.join("velt.def");
        if std::fs::write(&path, windows_def()).is_ok() {
            println!("cargo:rustc-link-arg-bin=velt=/DEF:{}", path.display());
        }
        return;
    }
    let (file, text, flag) = match os.as_deref() {
        Ok("linux") => (
            "host.dynlist",
            "{\n  velt_process_*;\n  mi_*;\n};\n",
            "--dynamic-list=",
        ),
        Ok("macos") => (
            "host.exports",
            "_velt_process_*\n_mi_*\n",
            "-exported_symbols_list,",
        ),
        _ => return,
    };
    let path = out.join(file);
    if std::fs::write(&path, text).is_ok() {
        println!("cargo:rustc-link-arg-bins=-Wl,{flag}{}", path.display());
    }
}

/// Export, besides those, `velt`'s forwards of the hooks that std's prebuilt
/// objects call out to (src/dev/host.c): the hook library `velt dev` loads calls them for
/// the program's (`_V3stdP4langP5hooksP6stdoutN*`, the stdout writer's symbols, and
/// `_V3stdP4langP5hooksP5panicN9panicExit`, the end of a panic). A list of its own, which the
/// linker takes with the other. Windows exports them with the rest ([`export_host`]).
fn export_calls_out() {
    let Some(out) = std::env::var_os("OUT_DIR") else {
        return;
    };
    let out = std::path::Path::new(&out);
    let (file, text, flag) = match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("linux") => (
            "calls_out.dynlist",
            "{\n  _V3stdP4langP5hooksP6stdoutN*;\n  _V3stdP4langP5hooksP5panicN9panicExit;\n};\n",
            "--dynamic-list=",
        ),
        Ok("macos") => (
            "calls_out.exports",
            "__V3stdP4langP5hooksP6stdoutN*\n__V3stdP4langP5hooksP5panicN9panicExit\n",
            "-exported_symbols_list,",
        ),
        _ => return,
    };
    let path = out.join(file);
    if std::fs::write(&path, text).is_ok() {
        println!("cargo:rustc-link-arg-bins=-Wl,{flag}{}", path.display());
    }
}

#[path = "../vpm/src/tested_files.rs"]
#[allow(dead_code)]
mod tested_files;

/// The checksum of the `http-server` of this source tree, which is tested with the compiler built from it
/// (crates/vpm/src/with_std.rs), as `VELT_TESTED_HTTP_SERVER`; empty in a tree without one.
fn tested_http_server() {
    let root = std::path::Path::new("../../packages/http-server");
    // A directory: also when a file below it is added or removed.
    for part in ["src", "package.velt"] {
        println!("cargo:rerun-if-changed={}", root.join(part).display());
    }
    println!("cargo:rerun-if-changed=../vpm/src/tested_files.rs");
    let files = tested_files::of(root).filter(|f| !f.is_empty());
    let sum = files.map_or(String::new(), |f| tested_files::of_all(&f));
    println!("cargo:rustc-env=VELT_TESTED_HTTP_SERVER={sum}");
}

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let text = text.trim();
    (out.status.success() && !text.is_empty()).then(|| text.to_string())
}

fn main() {
    compile_host();
    tested_http_server();
    export_host();
    export_calls_out();
    let hash = git(&["rev-parse", "--short", "HEAD"]).unwrap_or_default();
    println!("cargo:rustc-env=VELT_GIT_HASH={hash}");
    let tag = format!(
        "v{}",
        std::env::var("CARGO_PKG_VERSION").unwrap_or_default()
    );
    let pushed = std::env::var("GITHUB_REF_TYPE").is_ok_and(|t| t == "tag")
        && std::env::var("GITHUB_REF_NAME").is_ok_and(|n| n == tag);
    let tagged = git(&["tag", "--points-at", "HEAD"]).is_some_and(|t| t.lines().any(|l| l == tag));
    let release = if pushed || tagged { tag.as_str() } else { "" };
    println!("cargo:rustc-env=VELT_RELEASE_TAG={release}");
    println!("cargo:rerun-if-env-changed=GITHUB_REF_TYPE");
    println!("cargo:rerun-if-env-changed=GITHUB_REF_NAME");
    // Re-run when HEAD moves: HEAD itself (branch switches), the branch ref, and packed refs;
    // and when a tag is created (`refs/tags`, for VELT_RELEASE_TAG).
    let mut watched = vec![
        "HEAD".to_string(),
        "packed-refs".to_string(),
        "refs/tags".to_string(),
    ];
    watched.extend(git(&["symbolic-ref", "-q", "HEAD"]));
    for rel in watched {
        // A missing path would make cargo re-run this script on every build.
        let path = git(&["rev-parse", "--path-format=absolute", "--git-path", &rel]);
        if let Some(path) = path.filter(|p| std::path::Path::new(p).exists()) {
            println!("cargo:rerun-if-changed={path}");
        }
    }
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/dev/host_exports.rs");
}
