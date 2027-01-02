//! A package's C headers for a phone: they are read by the clang of Android's NDK, or by Xcode's for iOS,
//! which only a build for it asks for. Here the NDK is a directory made like one and `xcrun` a program
//! of ours, whose clang is a script over zig's, so the tests need `VELT_ZIG`, as `c_headers.rs` does; without it they say so and pass.

#![cfg(unix)]

use std::ffi::OsStr;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

mod no_window;
mod test_dir;
mod velt_cli;
mod zig_env;

/// The clang of an NDK: what it is told to compile for is in `TOLD`, and the headers' own code sees Android.
const CLANG: &str = r#"#!/bin/sh
if [ "$1" = -cc1 ]; then exec "ZIG" clang "$@"; fi
told=$2
shift 2
exec "ZIG" cc -target x86_64-linux-musl -D__ANDROID__ "-DTOLD=\"$told\"" "$@"
"#;

const HEADER: &str = r#"
#ifdef __ANDROID__
#define KIND 29
enum { LENGTH = sizeof(TOLD) - 1 };
#else
#define KIND 1
enum { LENGTH = 0 };
#endif
int bind_twice(int n);
"#;

const LIB: &str = r#"declare c const KIND: i32;
declare c const LENGTH: i32;
declare c("bind") function bind_twice(n: i32): i32;

export function numbers(): i32 {
  // SAFETY: a function of a number.
  return KIND + LENGTH + unsafe { bind_twice(1) };
}
"#;

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn build(dir: &Path, target: &str, ndk: Option<&Path>, args: &[&str]) -> Command {
    let mut velt = velt_cli::command();
    for name in ["ANDROID_NDK_HOME", "ANDROID_NDK_ROOT", "ANDROID_HOME"] {
        velt.env_remove(name);
    }
    velt.envs(ndk.map(|ndk| ("ANDROID_NDK_HOME", ndk)))
        .args(["build", "src/main.velt", "--target", target])
        .args(args)
        .current_dir(dir.join("app"))
        .env("NO_COLOR", "1")
        .env("VELT_HOME", dir.join("home"));
    velt
}

fn text(o: &Output) -> String {
    let [out, err] = [&o.stdout, &o.stderr].map(|s| String::from_utf8_lossy(s));
    format!("{out}{err}")
}

/// The packages `bind`, with a header and a C source, and `app`, which prints its numbers.
fn project(dir: &Path) {
    let package = "import type { Package } from \"velt/package\";\n\nexport const pkg: Package = ";
    write(
        &dir.join("bind/package.velt"),
        &format!("{package}{{ name: \"bind\", version: \"0.1.0\", native: {{ c: {{ bind: {{ sources: [\"native/bind.c\"], headers: [\"native/bind.h\"] }} }} }} }};\n"),
    );
    write(&dir.join("bind/native/bind.h"), HEADER);
    write(
        &dir.join("bind/native/bind.c"),
        "int bind_twice(int n) { return 2 * n; }\n",
    );
    write(&dir.join("bind/src/lib.velt"), LIB);
    write(
        &dir.join("app/package.velt"),
        &format!("{package}{{ name: \"app\", version: \"0.1.0\", allowNative: [\"bind\"], dependencies: {{ bind: {{ path: \"../bind\" }} }} }};\n"),
    );
    write(
        &dir.join("app/src/main.velt"),
        "import { numbers } from \"bind\";\n\nfunction main() {\n  console.log(numbers());\n}\n",
    );
}

/// Writes [`CLANG`] over `zig`, `first` its first lines, as the program `at`.
fn clang(at: &Path, zig: &Path, first: &str) {
    let text = CLANG.replace("ZIG", zig.to_str().unwrap());
    write(at, &text.replacen('\n', &format!("\n{first}"), 1));
    std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn a_build_for_android_reads_headers_with_the_ndk_s_clang() {
    let Some(zig) = zig_env::zig("run clang") else {
        return;
    };
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    project(dir);
    let ndk = dir.join("ndk");
    clang(
        &ndk.join("toolchains/llvm/prebuilt/this-host/bin/clang"),
        &zig,
        "",
    );
    write(&ndk.join("source.properties"), "Pkg.Revision = 29.0.1\n");

    let android = "aarch64-linux-android";
    let vir = |target: &str, ndk: Option<&Path>| {
        let mut velt = build(dir, target, ndk, &["--emit", "vir"]);
        velt.output().unwrap()
    };
    let o = vir(android, None);
    let out = text(&o);
    assert!(!o.status.success(), "{out}");
    assert!(
        out.contains("no NDK was found") && out.contains("set ANDROID_NDK_HOME"),
        "{out}"
    );
    // 29, and the length of `aarch64-linux-android29`.
    let o = vir(android, Some(&ndk));
    let out = text(&o);
    assert!(o.status.success(), "{out}");
    assert!(out.contains("29_i32") && out.contains("23_i32"), "{out}");
    // The declarations are compared too.
    write(
        &dir.join("bind/src/lib.velt"),
        &LIB.replace("bind_twice(n: i32)", "bind_twice(n: f64)"),
    );
    let out = text(&vir(android, Some(&ndk)));
    assert!(
        out.contains("parameter 1 of C function `bind_twice`"),
        "{out}"
    );
    write(&dir.join("bind/src/lib.velt"), LIB);
    // Another target doesn't look at what names an NDK.
    let o = vir("x86_64-unknown-linux-gnu", Some(Path::new("/nowhere")));
    let out = text(&o);
    assert!(o.status.success() && !out.contains("29_i32"), "{out}");
}

#[test]
fn a_build_for_ios_reads_headers_with_xcode_s_clang() {
    let Some(zig) = zig_env::zig("run clang") else {
        return;
    };
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    project(dir);
    // `xcrun --sdk iphonesimulator --show-sdk-version`, and `… clang <arguments>`.
    let first = "[ \"$2\" = iphonesimulator ] || exit 1\n\
                 if [ \"$3\" = --show-sdk-version ]; then echo 26.0; exit; fi\nshift 3\n";
    clang(&dir.join("bin/xcrun"), &zig, first);
    let path = std::env::var_os("PATH").unwrap_or_default();
    let path = [dir.join("bin")]
        .into_iter()
        .chain(std::env::split_paths(&path));
    let path = std::env::join_paths(path).unwrap();
    let vir = |path: Option<&OsStr>| {
        let mut velt = build(dir, "aarch64-apple-ios-sim", None, &["--emit", "vir"]);
        velt.envs(path.map(|p| ("PATH", p))).output().unwrap()
    };
    // 29 is the header's for the script's system, and the length of `arm64-apple-ios17.4-simulator`.
    let out = text(&vir(Some(&path)));
    assert_eq!(out.matches("29_i32").count(), 2, "{out}");
    if cfg!(not(target_os = "macos")) {
        let o = vir(None);
        let out = text(&o);
        assert!(
            !o.status.success() && out.contains("on a Mac with Xcode"),
            "{out}"
        );
    }
}

/// What an author records for a phone is made where its headers are, and is what a build that fetched the
/// package has.
#[test]
fn a_fetched_package_builds_for_a_phone_by_its_record() {
    let Some(zig) = zig_env::zig("run clang") else {
        return;
    };
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    project(dir);
    let ndk = dir.join("ndk");
    clang(
        &ndk.join("toolchains/llvm/prebuilt/this-host/bin/clang"),
        &zig,
        "",
    );
    let bind = dir.join("bind");
    // A library of the system's: no C of a fetched package is built here.
    let manifest = bind.join("package.velt");
    let text_of = std::fs::read_to_string(&manifest).unwrap();
    let system = text_of.replace(
        "sources: [\"native/bind.c\"]",
        "system: { default: \"bind\" }",
    );
    std::fs::write(&manifest, system).unwrap();
    let record = |ndk: Option<&Path>| {
        let mut velt = velt_cli::command();
        for name in ["ANDROID_NDK_HOME", "ANDROID_NDK_ROOT", "ANDROID_HOME"] {
            velt.env_remove(name);
        }
        velt.envs(ndk.map(|ndk| ("ANDROID_NDK_HOME", ndk)))
            .args(["native", "headers"])
            .current_dir(&bind)
            .env("NO_COLOR", "1")
            .env("VELT_HOME", dir.join("home"));
        let o = velt.output().unwrap();
        let out = text(&o);
        assert!(o.status.success(), "{out}");
        let made = vpm::c_headers::CHeaders::read(&bind).unwrap().unwrap();
        (out, made)
    };
    let git = |args: &[&str]| {
        let mut git = no_window::command("git");
        git.args(["-c", "user.name=t", "-c", "user.email=t@example.com"]);
        let o = git.args(args).current_dir(&bind).output().unwrap();
        assert!(o.status.success(), "{}", text(&o));
    };
    let fetched = || {
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "next"]);
        let _ = std::fs::remove_file(dir.join("app/velt.lock.json"));
        // No NDK: what the record says is enough.
        let mut velt = build(dir, "aarch64-linux-android", None, &["--emit", "vir"]);
        let o = velt.output().unwrap();
        (o.status.success(), text(&o))
    };
    git(&["init", "-q", "-b", "main"]);
    let url = format!("file://{}", bind.display());
    let app = dir.join("app/package.velt");
    let manifest = std::fs::read_to_string(&app).unwrap();
    let by_git = manifest
        .replace(
            "path: \"../bind\"",
            &format!("git: \"{url}\", branch: \"main\""),
        )
        .replace(
            "allowNative: [\"bind\"]",
            &format!("allowNative: [{{ name: \"bind\", git: \"{url}\" }}]"),
        );
    std::fs::write(&app, by_git).unwrap();
    let phone = "aarch64-linux-android";

    // An author without an NDK hears where to make the entry, and who builds for a phone whom to ask.
    let (out, made) = record(None);
    assert!(
        out.contains("no entry for aarch64-linux-android and x86_64-linux-android")
            && out.contains("a machine with Android's NDK too"),
        "{out}"
    );
    assert!(!made.checked.contains_key(phone));
    let (built, out) = fetched();
    assert!(!built, "{out}");
    for part in [
        "package `bind` has no value of C constant `KIND` for aarch64-linux-android",
        "package `bind`'s declarations of C library `bind` were not checked against its headers for aarch64-linux-android",
        "its author publishes it once more from a machine with Android's NDK",
    ] {
        assert!(out.contains(part), "no `{part}`:\n{out}");
    }

    let (_, with_ndk) = record(Some(&ndk));
    assert!(with_ndk.library(phone, "bind").is_some());
    let (built, out) = fetched();
    assert!(
        built && out.contains("29_i32") && out.contains("23_i32"),
        "{out}"
    );
    assert!(!out.contains("warning"), "{out}");

    // Another machine keeps the entry while the package is what it was, and no longer.
    let (out, made) = record(None);
    assert_eq!(
        made.checked.get(phone),
        with_ndk.checked.get(phone),
        "{out}"
    );
    assert_eq!(made.constants.get(phone), with_ndk.constants.get(phone));
    write(&bind.join("native/bind.h"), &HEADER.replace("29", "30"));
    let (_, made) = record(None);
    assert!(!made.checked.contains_key(phone) && !made.constants.contains_key(phone));
}

/// A package that is not for phones is published as before, unless it says it is.
#[test]
fn a_package_that_fails_for_a_phone_alone_is_recorded_without_it() {
    let Some(zig) = zig_env::zig("run clang") else {
        return;
    };
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    project(dir);
    let ndk = dir.join("ndk");
    clang(
        &ndk.join("toolchains/llvm/prebuilt/this-host/bin/clang"),
        &zig,
        "",
    );
    let bind = dir.join("bind");
    let header = format!("#ifdef __ANDROID__\n#error no phones\n#endif\n{HEADER}");
    write(&bind.join("native/bind.h"), &header);
    let record = || {
        let mut velt = velt_cli::command();
        velt.args(["native", "headers"])
            .current_dir(&bind)
            .env("NO_COLOR", "1")
            .env("VELT_HOME", dir.join("home"))
            .env("ANDROID_NDK_HOME", &ndk);
        let o = velt.output().unwrap();
        (o.status.success(), text(&o))
    };
    let (done, out) = record();
    assert!(
        done && out.contains("c-headers.json has no entry for aarch64-linux-android: "),
        "{out}"
    );
    let manifest = bind.join("package.velt");
    let text = std::fs::read_to_string(&manifest).unwrap();
    let promised = "native: { targets: [\"aarch64-linux-android\"], ";
    std::fs::write(&manifest, text.replace("native: { ", promised)).unwrap();
    let (done, out) = record();
    assert!(!done && out.contains("no phones"), "{out}");
}
