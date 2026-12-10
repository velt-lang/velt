//! The installed toolchain layout (`<prefix>/bin/velt`, `<prefix>/lib/<runtime libs>`,
//! `<prefix>/std`) works without any `VELT_*` variables: the debug `velt` binary, runtime library
//! and std are copied into a temp prefix, then `velt doctor` and `velt run` run from there.

use std::path::{Path, PathBuf};
use std::process::Output;

mod no_window;
mod test_dir;

const RUNTIME_LIB: &str = if cfg!(windows) {
    "velt_rt.lib"
} else {
    "libvelt_rt.a"
};
/// The shared runtime debug builds link: the library (and on Windows its import library).
const SHARED_RUNTIME: &[&str] = if cfg!(windows) {
    &["velt_rt_shared.dll", "velt_rt_shared.dll.lib"]
} else if cfg!(target_os = "macos") {
    &["libvelt_rt_shared.dylib"]
} else {
    &["libvelt_rt_shared.so"]
};
const EXE: &str = if cfg!(windows) { "velt.exe" } else { "velt" };

fn copy_tree(from: &Path, to: &Path) {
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
fn install(root: &Path) -> Option<PathBuf> {
    let built = PathBuf::from(env!("CARGO_BIN_EXE_velt"));
    let runtime = built.parent()?.join(RUNTIME_LIB);
    if !runtime.is_file() {
        eprintln!(
            "skipping: {} not built (cargo build -p velt_rt)",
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
    for name in SHARED_RUNTIME {
        let lib = built.parent()?.join(name);
        if lib.is_file() {
            std::fs::copy(&lib, prefix.join("lib").join(name)).unwrap();
        }
    }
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

fn velt(prefix: &Path, cwd: &Path, home: &Path, args: &[&str]) -> Output {
    crate::no_window::command(prefix.join("bin").join(EXE))
        .args(args)
        .current_dir(cwd)
        .env("VELT_HOME", home)
        .env_remove("VELT_STD")
        .env_remove("VELT_SHARE")
        .env_remove("VELT_RT_LIB")
        .env_remove("VELT_RT_LINK")
        .env("VELT_REGISTRY", home.join("registry"))
        .env_remove("VELT_LAUNCHER")
        .env_remove("VELT_TOOLCHAIN_SELECTED")
        .output()
        .unwrap()
}

/// [`velt`] with the variables `env` set too.
fn velt_with(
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
        .env_remove("VELT_RT_LIB")
        .env_remove("VELT_RT_LINK")
        .env_remove("VELT_BUILD_CACHE")
        .env_remove("VELT_PREBUILT_HOOKS")
        .env_remove("VELT_STD_OBJECT_FILL")
        .env("VELT_REGISTRY", home.join("registry"))
        .env("VELT_STD_OBJECT_STATS", "1")
        .env("VELT_BUILD_STAMP", "off")
        .env_remove("VELT_LAUNCHER")
        .env_remove("VELT_TOOLCHAIN_SELECTED");
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd.output().unwrap()
}

/// What a build's statistics say of the module of `toPrecision` (std/lang/hooks/number_digits):
/// `off` where they say nothing of it (prebuilt objects off: nothing is looked up).
fn digits_object(o: &Output) -> &'static str {
    let err = String::from_utf8_lossy(&o.stderr);
    if err.contains("lang/hooks/number_digits: object found (shipped)") {
        "shipped"
    } else if err.contains("lang/hooks/number_digits: object found") {
        "cached"
    } else if err.contains("lang/hooks/number_digits: no object") {
        "none"
    } else {
        "off"
    }
}

/// The files under `dir` that are prebuilt hook objects of a build cache (veltc
/// `std_cache/prebuilt.rs`: file entries of kind `stdhook`).
fn hook_objects_in(dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    (entries.flatten())
        .map(|e| {
            let path = e.path();
            match path.is_dir() {
                true => hook_objects_in(&path),
                false => {
                    let text = path.to_string_lossy().replace('\\', "/");
                    usize::from(text.contains("/stdhook/files/"))
                }
            }
        })
        .sum()
}

/// A toolchain carries the prebuilt hook modules' objects (`lib/hooks/<target>`, written by
/// `velt cache hooks`, #3262): a program that calls a prebuilt hook links the toolchain's object
/// in place, with the build cache off or on.
/// An object is not taken for std sources that were edited, nor from another compiler's
/// toolchain; the program then compiles the module itself, with the same output.
#[test]
fn an_installed_toolchain_s_hook_objects_are_linked() {
    let tmp = test_dir::TestDir::new();
    let Some(prefix) = install(tmp.path()) else {
        return;
    };
    let work = tmp.path().join("work");
    let home = tmp.path().join("home");
    std::fs::create_dir_all(&work).unwrap();
    let lib_hooks = prefix.join("lib").join("hooks");
    let out = lib_hooks.to_string_lossy().into_owned();
    let made = velt_with(
        &prefix,
        &work,
        &home,
        &["cache", "hooks", "--out", &out],
        &[],
    );
    let said = String::from_utf8_lossy(&made.stderr).into_owned();
    if !made.status.success() && said.contains("clang") {
        eprintln!("skipping: the objects need clang to compile\n{said}");
        return;
    }
    assert!(made.status.success(), "{said}");
    // One directory, the host's, which `velt` named.
    let targets: Vec<PathBuf> = (std::fs::read_dir(&lib_hooks).unwrap())
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(targets.len(), 1, "{targets:?}");
    let hooks = targets[0].clone();
    assert!(hooks.join("lang_hooks_number_digits.o").is_file(), "{said}");
    assert!(hooks.join("lang_hooks_number_digits.manifest").is_file());

    std::fs::write(
        work.join("a.velt"),
        "function main() {\n  console.log((1234.5678).toPrecision(6));\n}\n",
    )
    .unwrap();
    let off = [("VELT_BUILD_CACHE", "off")];
    let expected = "1234.57\n";
    // A debug build, as on a machine without clang.
    let args: &[&str] = &["run", "a.velt"];
    let run = |env: &[(&str, &str)]| {
        let o = velt_with(&prefix, &work, &home, args, env);
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(o.status.success(), "{err}");
        assert_eq!(String::from_utf8_lossy(&o.stdout), expected, "{err}");
        (digits_object(&o), err)
    };

    // The build cache off: the toolchain's objects, every time.
    for _ in 0..2 {
        let (from, err) = run(&off);
        assert_eq!(from, "shipped", "{err}");
        // number_digits for toPrecision, number_shortest, which std's number printing uses,
        // std's writer of stdout (out_native) and the string core (str_core), whose copy and
        // drop every program's strings call.
        assert!(err.contains("prebuilt hooks: 4 objects linked"), "{err}");
    }
    // The cache on (the default, under the home directory): the toolchain's too, every time,
    // linked in place; the cache holds no copy of it.
    for _ in 0..2 {
        let (from, err) = run(&[]);
        assert_eq!(from, "shipped", "{err}");
    }
    let cache = home.join("build-cache");
    assert!(
        cache.is_dir(),
        "the build cache is under the home directory"
    );
    assert_eq!(
        hook_objects_in(&cache),
        0,
        "an object copied into the cache"
    );
    // Without std's heap hooks the objects call the runtime's allocator, as `velt dev`'s JIT
    // takes them: the toolchain carries those too, below the target's directory.
    assert!(hooks
        .join("runtime-alloc/lang_hooks_number_digits.o")
        .is_file());
    let (from, err) = run(&[("VELT_BUILD_CACHE", "off"), ("VELT_HEAP_HOOKS", "0")]);
    assert_eq!(from, "shipped", "{err}");
    // Prebuilt objects off: the module is compiled into the program.
    let (from, err) = run(&[("VELT_BUILD_CACHE", "off"), ("VELT_PREBUILT_HOOKS", "0")]);
    assert_eq!(from, "off", "{err}");
    assert!(!err.contains("objects linked"), "{err}");

    // Another compiler's toolchain (its version line differs): not taken.
    let manifest = hooks.join("lang_hooks_number_digits.manifest");
    let text = std::fs::read_to_string(&manifest).unwrap();
    let other = text.replacen("compiler ", "compiler another ", 1);
    assert_ne!(other, text);
    std::fs::write(&manifest, &other).unwrap();
    let (from, err) = run(&off);
    assert_eq!(from, "none", "{err}");
    std::fs::write(&manifest, &text).unwrap();
    let (from, err) = run(&off);
    assert_eq!(from, "shipped", "{err}");

    // A std source the object was compiled from, edited: not taken, with the cache on or off.
    let source = prefix.join("std/lang/hooks/number_digits.velt");
    let src = std::fs::read_to_string(&source).unwrap();
    std::fs::write(&source, format!("{src}\n// edited\n")).unwrap();
    for env in [&off[..], &[]] {
        let (from, err) = run(env);
        assert_eq!(from, "none", "{err}");
    }
}

#[test]
fn installed_prefix_runs_doctor_and_programs() {
    let tmp = test_dir::TestDir::new();
    let Some(prefix) = install(tmp.path()) else {
        return;
    };
    let work = tmp.path().join("work");
    let home = tmp.path().join("home");
    std::fs::create_dir_all(&work).unwrap();

    let o = velt(&prefix, &work, &home, &["doctor"]);
    let report = String::from_utf8_lossy(&o.stdout);
    assert!(
        o.status.success(),
        "doctor failed:\n{report}{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let lib = prefix.join("lib").join(RUNTIME_LIB);
    let std = prefix.join("std");
    assert!(
        report.contains(&lib.display().to_string()),
        "runtime lib not from the prefix:\n{report}"
    );
    assert!(
        report.contains(&std.display().to_string()),
        "std not from the prefix:\n{report}"
    );
    let script = ["share", "velt", "lldb", "velt_lldb.py"]
        .iter()
        .fold(prefix.clone(), |p, part| p.join(part));
    assert!(
        report.contains(&script.display().to_string()),
        "debugger scripts not from the prefix:\n{report}"
    );
    assert!(report.contains("✓ hello (debug)"), "{report}");
    // Not run by the launcher (#948): doctor says so, and `velt toolchain` points at it.
    assert!(
        report.contains("toolchain") && report.contains("started directly"),
        "{report}"
    );
    let o = velt(&prefix, &work, &home, &["toolchain", "list"]);
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(
        !o.status.success() && err.contains("is run by the velt launcher"),
        "{err}"
    );
    if prefix.join("lib").join(SHARED_RUNTIME[0]).is_file() {
        let shared = prefix.join("lib").join(SHARED_RUNTIME.last().unwrap());
        assert!(
            report.contains(&shared.display().to_string()),
            "shared runtime not from the prefix:\n{report}"
        );
    }

    std::fs::write(
        work.join("hello.velt"),
        "function main() {\n  console.log(\"installed ok\");\n}\n",
    )
    .unwrap();
    let o = velt(&prefix, &work, &home, &["run", "hello.velt"]);
    assert_eq!(
        String::from_utf8_lossy(&o.stdout),
        "installed ok\n",
        "{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let exe = work
        .join("target/velt")
        .join(if cfg!(windows) { "hello.exe" } else { "hello" });
    assert!(exe.is_file());

    // What the VS Code extension asks for: the program and the LLDB script, as absolute paths.
    let o = velt(&prefix, &work, &home, &["build", "hello.velt", "--json"]);
    let out: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(out["errors"], 0, "{out}");
    // On Windows the default (Cranelift) build keeps its DWARF only when the bundled lld links it,
    // which doctor's `linker` line names.
    let bundled = report
        .lines()
        .any(|l| l.split_whitespace().skip(1).take(2).collect::<Vec<_>>() == ["linker", "bundled"]);
    assert_eq!(
        out["debugInfo"],
        !cfg!(windows) || bundled,
        "{out}\n{report}"
    );
    let same = |key: &str, path: &Path| {
        let got = Path::new(out[key].as_str().unwrap_or_else(|| panic!("{out}")));
        assert_eq!(
            got.canonicalize().unwrap(),
            path.canonicalize().unwrap(),
            "{key}: {out}"
        );
    };
    same("executable", &exe);
    same("lldbScript", &script);

    // The runtime's build profile: doctor names it, and a release build warns about a debug one
    // (cargo's debug runtime here, unless the tests run with `--release`).
    let debug_runtime = cfg!(debug_assertions);
    let profile = if debug_runtime {
        "(debug build"
    } else {
        "(release build)"
    };
    assert!(report.contains(profile), "no `{profile}` in:\n{report}");
    // From another directory, so the release link writes a new executable instead of the debug
    // one that just ran (on Windows a just-run executable can stay locked for a moment).
    let release = work.join("release");
    std::fs::create_dir_all(&release).unwrap();
    let o = velt(
        &prefix,
        &release,
        &home,
        &["run", "--release", "../hello.velt"],
    );
    assert_eq!(String::from_utf8_lossy(&o.stdout), "installed ok\n");
    let stderr = String::from_utf8_lossy(&o.stderr);
    assert_eq!(
        stderr.contains("linked a debug build of the runtime"),
        debug_runtime,
        "{stderr}"
    );
}

/// The hosts a build cache built for generators (`<cache>/generate-host/*`).
fn cached_hosts(cache: &Path) -> usize {
    std::fs::read_dir(cache.join("generate-host")).map_or(0, |d| d.count())
}

/// A toolchain carries the host of std's JSON generators (`lib/generate-host/<target>`, written
/// by `velt cache generator-host`): a first build using JSON runs it and builds no host of its
/// own. Once a std file the host was built from is edited, the toolchain's host is not run and
/// the build cache builds a fresh one, with the same output.
#[test]
fn an_installed_toolchain_s_generator_host_is_run_until_std_changes() {
    let tmp = test_dir::TestDir::new();
    let Some(prefix) = install(tmp.path()) else {
        return;
    };
    let work = tmp.path().join("work");
    let home = tmp.path().join("home");
    std::fs::create_dir_all(&work).unwrap();
    let shipped = prefix.join("lib").join("generate-host");
    let out = shipped.to_string_lossy().into_owned();
    let off = [("VELT_BUILD_CACHE", "off")];
    // Twice: packaging into a prefix that already carries the host builds it again.
    for _ in 0..2 {
        let args = ["cache", "generator-host", "--out", &out];
        let made = velt_with(&prefix, &work, &home, &args, &off);
        let said = String::from_utf8_lossy(&made.stderr).into_owned();
        assert!(made.status.success(), "{said}");
    }
    // One target, one host, with its manifest.
    let hosts: Vec<PathBuf> = (std::fs::read_dir(&shipped).unwrap().flatten())
        .flat_map(|t| std::fs::read_dir(t.path()).unwrap().flatten())
        .map(|h| h.path())
        .collect();
    assert_eq!(hosts.len(), 1, "{hosts:?}");
    let manifest = std::fs::read_to_string(hosts[0].join("manifest")).unwrap();
    assert!(!manifest.contains(&*prefix.to_string_lossy()), "{manifest}");

    std::fs::write(
        work.join("a.velt"),
        "class P { x: i64 = 0; }\nfunction main() {\n  \
         const p = JSON.parse<P>(\"{\\\"x\\\":3}\");\n  console.log(JSON.stringify(p));\n}\n",
    )
    .unwrap();
    let run = |cache: &Path| {
        let cache = cache.to_string_lossy().into_owned();
        let o = velt_with(
            &prefix,
            &work,
            &home,
            &["run", "a.velt"],
            &[("VELT_BUILD_CACHE", &cache)],
        );
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(o.status.success(), "{err}");
        assert_eq!(String::from_utf8_lossy(&o.stdout), "{\"x\":3}\n", "{err}");
    };
    let first = tmp.path().join("cache-1");
    run(&first);
    assert_eq!(cached_hosts(&first), 0, "the toolchain's host ran");

    // A std file the host's build read, edited: the cache builds its own host.
    let rel = (manifest.lines())
        .filter_map(|l| l.strip_prefix("file ")?.split_once(' ').map(|(_, rel)| rel))
        .find(|rel| rel.starts_with("encoding/json/generate/"))
        .unwrap_or_else(|| panic!("a json file in the manifest:\n{manifest}"));
    let edited = prefix.join("std").join(rel);
    let mut text = std::fs::read_to_string(&edited).unwrap();
    text.push_str("\n// edited\n");
    std::fs::write(&edited, text).unwrap();
    let second = tmp.path().join("cache-2");
    run(&second);
    assert_eq!(cached_hosts(&second), 1, "a fresh host was built");
}

/// A toolchain carries a snapshot of std's parsed files (`lib/std-snapshot`, written by
/// `velt cache std-snapshot`): a first build reads std from it, and a std file edited since is
/// read from disk (here a syntax error, which a build served from the snapshot would not see).
#[test]
fn an_installed_toolchain_s_std_snapshot_is_used_until_a_file_changes() {
    let tmp = test_dir::TestDir::new();
    let Some(prefix) = install(tmp.path()) else {
        return;
    };
    let work = tmp.path().join("work");
    let home = tmp.path().join("home");
    std::fs::create_dir_all(&work).unwrap();
    let out = prefix.join("lib").join("std-snapshot");
    let args = ["cache", "std-snapshot", "--out", &*out.to_string_lossy()];
    let made = velt_with(&prefix, &work, &home, &args, &[("VELT_BUILD_CACHE", "off")]);
    let said = String::from_utf8_lossy(&made.stderr).into_owned();
    assert!(made.status.success(), "{said}");
    assert!(said.contains("wrote the snapshot of"), "{said}");
    assert!(out.join("std.snapshot").is_file());

    let main = "function main() {\n  console.log(`hi ${1 + 1}`);\n}\n";
    std::fs::write(work.join("a.velt"), main).unwrap();
    let build = |cache: &str| {
        let env = [("VELT_BUILD_CACHE", cache)];
        velt_with(&prefix, &work, &home, &["run", "a.velt"], &env)
    };
    let first = tmp.path().join("cache-1").to_string_lossy().into_owned();
    let o = build(&first);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(String::from_utf8_lossy(&o.stdout), "hi 2\n");

    let edited = prefix.join("std/prelude/console_format.velt");
    let mut text = std::fs::read_to_string(&edited).unwrap();
    text.push_str("\nexport function {\n");
    std::fs::write(&edited, text).unwrap();
    let second = tmp.path().join("cache-2").to_string_lossy().into_owned();
    let o = build(&second);
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(!o.status.success(), "the edited file was not read: {err}");
    assert!(err.contains("console_format"), "{err}");
}
