//! An installed toolchain, for the tests of its layout: the debug compiler, runtime library and std
//! copied into a prefix, and commands of it without the variables of a checkout.

// Each test file uses a part.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Output;

pub const RUNTIME_LIB: &str = if cfg!(windows) {
    "velt_support.lib"
} else {
    "libvelt_support.a"
};
pub const EXE: &str = if cfg!(windows) { "veltc.exe" } else { "veltc" };

pub fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_tree(&path, &to.join(entry.file_name()));
        } else {
            std::fs::copy(&path, to.join(entry.file_name())).unwrap();
        }
    }
}

/// Build `<root>/prefix` from the cargo build outputs; `None` if the runtime library is missing.
pub fn install(root: &Path) -> Option<PathBuf> {
    let built = PathBuf::from(env!("CARGO_BIN_EXE_velt"));
    let runtime = built.parent()?.join(RUNTIME_LIB);
    if !runtime.is_file() {
        eprintln!(
            "skipping: {} not built (cargo build -p velt_support)",
            runtime.display()
        );
        return None;
    }
    let prefix = root.join("prefix");
    for dir in ["bin", "lib", "std"] {
        std::fs::create_dir_all(prefix.join(dir)).unwrap();
    }
    std::fs::copy(&built, prefix.join("bin").join(EXE)).unwrap();
    std::fs::copy(&runtime, prefix.join("lib").join(RUNTIME_LIB)).unwrap();
    let share = prefix.join("share").join("velt").join("lldb");
    std::fs::create_dir_all(&share).unwrap();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::copy(
        repo.join("editors").join("lldb").join("velt_lldb.py"),
        share.join("velt_lldb.py"),
    )
    .unwrap();
    let repo_std = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    if repo_std.is_dir() {
        copy_tree(&repo_std, &prefix.join("std"));
    }
    Some(prefix)
}

pub fn velt(prefix: &Path, cwd: &Path, home: &Path, args: &[&str]) -> Output {
    crate::no_window::command(prefix.join("bin").join(EXE))
        .args(args)
        .current_dir(cwd)
        .env("VELT_HOME", home)
        .env_remove("VELT_STD")
        .env_remove("VELT_SHARE")
        .env_remove("VELT_SUPPORT_LIB")
        .env("VELT_REGISTRY", home.join("registry"))
        .env_remove("VELT_LAUNCHER")
        .env_remove("VELT_CLI")
        .env_remove("VELT_TOOLCHAIN_SELECTED")
        .output()
        .unwrap()
}

/// `path` as JSON writes it in a string.
pub fn json_text(path: &Path) -> String {
    let quoted = serde_json::Value::from(path.display().to_string()).to_string();
    quoted.trim_matches('"').to_string()
}

/// [`velt`] with the variables `env` set too.
pub fn velt_with(
    prefix: &Path,
    cwd: &Path,
    home: &Path,
    args: &[&str],
    env: &[(&str, &str)],
) -> Output {
    let mut cmd = crate::no_window::command(prefix.join("bin").join(EXE));
    cmd.args(args)
        .current_dir(cwd)
        .env("VELT_HOME", home)
        .env_remove("VELT_STD")
        .env_remove("VELT_SHARE")
        .env_remove("VELT_SUPPORT_LIB")
        .env_remove("VELT_BUILD_CACHE")
        .env_remove("VELT_PREBUILT_HOOKS")
        .env_remove("VELT_STD_OBJECT_FILL")
        .env("VELT_REGISTRY", home.join("registry"))
        .env("VELT_STD_OBJECT_STATS", "1")
        .env("VELT_BUILD_STAMP", "off")
        .env_remove("VELT_LAUNCHER")
        .env_remove("VELT_CLI")
        .env_remove("VELT_TOOLCHAIN_SELECTED");
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.output().unwrap()
}
