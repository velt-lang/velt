//! The installed toolchain layout (`<prefix>/bin/veltc`, `<prefix>/lib/<runtime libs>`,
//! `<prefix>/std`) works without any `VELT_*` variables: the debug compiler, runtime library and std
//! are copied into a temp prefix, and it finds its parts and runs programs from there.

use std::path::{Path, PathBuf};
use std::process::Output;

mod no_window;
mod test_dir;

const RUNTIME_LIB: &str = if cfg!(windows) {
    "velt_support.lib"
} else {
    "libvelt_support.a"
};
const EXE: &str = if cfg!(windows) { "veltc.exe" } else { "veltc" };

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

fn velt(prefix: &Path, cwd: &Path, home: &Path, args: &[&str]) -> Output {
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
fn json_text(path: &Path) -> String {
    let quoted = serde_json::Value::from(path.display().to_string()).to_string();
    quoted.trim_matches('"').to_string()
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
        // std's writer of stdout (out_native), the string core (str_core), whose copy and
        // drop every program's strings call, and the start-up check's work (cpu_found).
        assert!(err.contains("prebuilt hooks: 5 objects linked"), "{err}");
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
fn an_installed_prefix_finds_its_parts_and_runs_programs() {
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
        report.contains(&json_text(&lib)),
        "runtime lib not from the prefix:\n{report}"
    );
    assert!(
        report.contains(&json_text(&std)),
        "std not from the prefix:\n{report}"
    );
    let script = ["share", "velt", "lldb", "velt_lldb.py"]
        .iter()
        .fold(prefix.clone(), |p, part| p.join(part));
    assert!(
        report.contains(&json_text(&script)),
        "debugger scripts not from the prefix:\n{report}"
    );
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
    // which doctor's `linker` check names.
    let report: serde_json::Value = serde_json::from_str(&report).unwrap();
    let bundled = (report["checks"].as_array().unwrap().iter())
        .any(|c| c["name"] == "linker" && c["detail"].as_str().unwrap().starts_with("bundled"));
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

    // A release build warns when `velt` is a debug one, as here, unless the tests run with
    // `--release`.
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
        stderr.contains("this `velt` is a debug build"),
        cfg!(debug_assertions),
        "{stderr}"
    );
}

/// The hosts a build cache built for generators (`<cache>/generate-host/*`).
fn cached_hosts(cache: &Path) -> usize {
    std::fs::read_dir(cache.join("generate-host")).map_or(0, |d| d.count())
}

/// The generators std declares, as a shipped host's manifest lists them.
fn std_generators() -> Vec<String> {
    let mut declared = vec![];
    let mut dirs = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std")];
    while let Some(dir) = dirs.pop() {
        for path in (std::fs::read_dir(dir).unwrap().flatten()).map(|e| e.path()) {
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            let name = path.to_string_lossy().into_owned();
            if !name.ends_with(".velt") || name.ends_with(".test.velt") {
                continue;
            }
            for line in std::fs::read_to_string(&path).unwrap().lines() {
                let Some(rest) = line.strip_prefix("export declare generated(\"") else {
                    continue;
                };
                let (module, rest) = rest.split_once("\") function ").unwrap();
                let function = rest.split(['<', '(']).next().unwrap();
                declared.push(format!("serves {module} {function}"));
            }
        }
    }
    declared.sort();
    declared
}

/// A toolchain carries the host of all of std's generators (`lib/generate-host/<target>`, written
/// by `velt cache generator-host`): a first build using JSON, or any other of them in any order,
/// runs it and builds no host of its own; one with a generator of the program's builds that one. Once a std file the host was built from is edited, the toolchain's host is not run and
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
    // A std module with new generators needs a use in `generate/shipped_probe.velt`.
    let serves: Vec<&str> = (manifest.lines())
        .filter(|l| l.starts_with("serves "))
        .collect();
    let declared = std_generators();
    assert!(declared.len() >= 15, "{declared:?}");
    assert_eq!(serves, declared);

    // Deep equality, a replacer and `velt/db`, whose code asks for JSON's.
    let probe = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/generate/shipped_probe.velt"
    );
    std::fs::copy(probe, work.join("all.velt")).unwrap();
    let own = "import { InstanceRequest, Output } from \"velt/generate\";\n\
         export function twice(req: InstanceRequest, out: Output): void { out.line(\"return x + x;\"); }\n";
    std::fs::write(work.join("own_gen.velt"), own).unwrap();
    std::fs::write(
        work.join("own.velt"),
        "declare generated(\"./own_gen\") function twice<T>(x: T): T;\n\
         function main() { console.log(twice<i64>(2), JSON.stringify({ x: 1 })); }\n",
    )
    .unwrap();
    for (file, built) in [("all.velt", 0), ("own.velt", 1)] {
        let cache = tmp.path().join(format!("cache-{file}"));
        let env = [("VELT_BUILD_CACHE", &*cache.to_string_lossy())];
        let o = velt_with(&prefix, &work, &home, &["run", file], &env);
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(o.status.success(), "{file}: {err}");
        assert_eq!(cached_hosts(&cache), built, "{file}: {err}");
    }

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

    // One this machine can't start: no program, or one that ends at once (as the system's loader
    // ends a program whose C library it doesn't have). Its hash is right, so it is tried; the
    // program's own is built, and `-v` says why.
    let exe = (std::fs::read_dir(&hosts[0]).unwrap().flatten())
        .map(|e| e.path())
        .find(|p| p.file_stem().is_some_and(|s| s == "host"))
        .unwrap();
    let whole = std::fs::read(&exe).unwrap();
    let not_a_program = b"\x7fELF but no program".to_vec();
    let ends_at_once = std::fs::read(env!("CARGO_BIN_EXE_velt")).unwrap();
    for (i, bytes) in [not_a_program, ends_at_once].iter().enumerate() {
        std::fs::write(&exe, bytes).unwrap();
        let hash = |b: &[u8]| vpm::probe::content_hash(b);
        let changed = manifest.replace(&hash(&whole), &hash(bytes));
        assert_ne!(changed, manifest);
        std::fs::write(hosts[0].join("manifest"), changed).unwrap();
        let cache = tmp.path().join(format!("cache-start-{i}"));
        let env = [("VELT_BUILD_CACHE", &*cache.to_string_lossy())];
        let o = velt_with(&prefix, &work, &home, &["check", "-v", "a.velt"], &env);
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(o.status.success(), "{err}");
        let said = "velt: the toolchain's generator host did not run, building one: ";
        assert_eq!(err.matches(said).count(), 1, "{err}");
        assert_eq!(cached_hosts(&cache), 1, "{err}");
        // Nothing is said without `-v`.
        let quiet = tmp.path().join(format!("cache-quiet-{i}"));
        let env = [("VELT_BUILD_CACHE", &*quiet.to_string_lossy())];
        let o = velt_with(&prefix, &work, &home, &["check", "a.velt"], &env);
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(
            o.status.success() && !err.contains("generator host"),
            "{err}"
        );
    }
    std::fs::write(&exe, &whole).unwrap();
    std::fs::write(hosts[0].join("manifest"), &manifest).unwrap();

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
