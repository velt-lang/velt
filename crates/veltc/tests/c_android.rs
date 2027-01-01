//! A package's C headers for Android: they are read by the clang of Android's NDK, which only a build for
//! Android asks for. The NDK here is a directory made like one, whose clang is a script over zig's, so the
//! test needs `VELT_ZIG`, as `c_headers.rs` does; without it it says so and passes.

#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Output;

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

fn check(dir: &Path, target: &str, ndk: Option<&Path>, args: &[&str]) -> Output {
    let mut velt = velt_cli::command();
    for name in ["ANDROID_NDK_HOME", "ANDROID_NDK_ROOT", "ANDROID_HOME"] {
        velt.env_remove(name);
    }
    velt.envs(ndk.map(|ndk| ("ANDROID_NDK_HOME", ndk)))
        .args(["build", "src/main.velt", "--target", target])
        .args(args)
        .current_dir(dir.join("app"))
        .env("NO_COLOR", "1")
        .env("VELT_HOME", dir.join("home"))
        .output()
        .unwrap()
}

fn text(o: &Output) -> String {
    let [out, err] = [&o.stdout, &o.stderr].map(|s| String::from_utf8_lossy(s));
    format!("{out}{err}")
}

#[test]
fn a_build_for_android_reads_headers_with_the_ndk_s_clang() {
    let Some(zig) = zig_env::zig("run clang") else {
        return;
    };
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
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
    let ndk = dir.join("ndk");
    let clang = ndk.join("toolchains/llvm/prebuilt/this-host/bin/clang");
    write(&clang, &CLANG.replace("ZIG", zig.to_str().unwrap()));
    std::fs::set_permissions(&clang, std::fs::Permissions::from_mode(0o755)).unwrap();
    write(&ndk.join("source.properties"), "Pkg.Revision = 29.0.1\n");

    let android = "aarch64-linux-android";
    let vir = |target: &str, ndk: Option<&Path>| check(dir, target, ndk, &["--emit", "vir"]);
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
