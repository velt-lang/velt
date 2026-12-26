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
    // Beside what checks know of std without its bodies (`std.known`), as the last packaging into
    // this prefix left it: the host's check doesn't go by it.
    let snapshot = prefix.join("lib").join("std-snapshot");
    let args = [
        "cache",
        "std-snapshot",
        "--out",
        &*snapshot.to_string_lossy(),
    ];
    let made = velt_with(&prefix, &work, &home, &args, &off);
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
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
    assert!(declared.len() >= 12, "{declared:?}");
    assert_eq!(serves, declared);

    // Deep equality and a replacer, whose code asks for JSON's.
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

/// Every file below `dir`, by its path there, with its contents.
fn tree(dir: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    let mut found = std::collections::BTreeMap::new();
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(d) = dirs.pop() {
        for path in (std::fs::read_dir(d).unwrap().flatten()).map(|e| e.path()) {
            if path.is_dir() {
                dirs.push(path);
            } else {
                let bytes = std::fs::read(&path).unwrap();
                found.insert(path.strip_prefix(dir).unwrap().to_path_buf(), bytes);
            }
        }
    }
    found
}

/// An installed toolchain, whose own unit is of std alone, has the one with a program's packages made
/// in the cache, once: its checks find it there, and programs without packages go on with the
/// toolchain's.
#[test]
fn an_installed_toolchain_makes_the_unit_with_packages_once() {
    let tmp = test_dir::TestDir::new();
    let Some(prefix) = install(tmp.path()) else {
        return;
    };
    let work = tmp.path().join("work");
    let put = |path: &str, text: &str| {
        let path = work.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let manifest = |name: &str, rest: &str| {
        format!("import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ name: \"{name}\", version: \"0.1.0\"{rest} }};\n")
    };
    put("lib/package.velt", &manifest("lib", ""));
    put(
        "lib/src/lib.velt",
        "export function twice(n: number): number {\n  return n * 2;\n}\n",
    );
    let uses = ", dependencies: { lib: { path: \"../lib\" } }";
    put("app/package.velt", &manifest("app", uses));
    put(
        "app/main.velt",
        "import { twice } from \"lib\";\nconsole.log(twice(2));\n",
    );
    put("plain/main.velt", "console.log(1);\n");
    let home = tmp.path().join("home");
    let out = prefix.join("lib").join("std-unit");
    let args = ["cache", "std-unit", "--out", &*out.to_string_lossy()];
    let off = [("VELT_BUILD_CACHE", "off")];
    assert!(velt_with(&prefix, &work, &home, &args, &off)
        .status
        .success());
    let cache = home.join("cache");
    let units = velt_build_cache::Cache::new(&cache, u64::MAX).own_dir("std-unit");
    let check = |program: &str| {
        let env = [
            ("VELT_BUILD_CACHE", &*cache.to_string_lossy()),
            ("VELT_UNITS", "always"),
            ("VELT_UNITS_PACKAGES", "all"),
            ("VELT_UNITS_SAY", "1"),
            ("VELT_CACHE_WARM", "on"),
            ("CI", ""),
        ];
        let o = velt_with(
            &prefix,
            &work.join(program),
            &home,
            &["check", "main.velt"],
            &env,
        );
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        assert!(o.status.success(), "{err}");
        err
    };
    const STARTED: &str = "making the unit in the background";
    let first = check("app");
    if first.contains("not made in the background") && first.contains("of memory") {
        eprintln!("skipped: {first}");
        return;
    }
    assert!(first.contains(STARTED), "{first}");
    assert!(first.contains("std's unit loaded from disk"), "{first}");
    let of = |x: &str| {
        let all = std::fs::read_dir(&units).into_iter().flatten().flatten();
        all.filter(|e| e.path().extension().is_some_and(|e| e == x))
            .count()
    };
    let start = std::time::Instant::now();
    while of("unit") == 0 || of("mark") > 0 {
        assert!(start.elapsed().as_secs() < 240, "no unit was made");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let next = check("app");
    assert!(!next.contains(STARTED), "{next}");
    assert!(
        !next.contains("no unit on disk with the program's packages"),
        "{next}"
    );
    let plain = check("plain");
    assert!(
        plain.contains("std's unit loaded from disk") && !plain.contains(STARTED),
        "{plain}"
    );
    assert_eq!((of("unit"), of("facts")), (1, 0));
    // A package that can't be in one: nothing is made in its place.
    put(
        "lib/src/lib.velt",
        "export function twice(n: number): number {\n  return n * 2;\n}\n\nexport class Box {\n  held = [];\n  size = 1;\n}\n",
    );
    assert!(check("app").contains(STARTED));
    let refused = || {
        let all = std::fs::read_dir(&units).into_iter().flatten().flatten();
        all.filter_map(|e| std::fs::read_to_string(e.path()).ok())
            .any(|t| t.starts_with("refused"))
    };
    while !refused() {
        assert!(
            start.elapsed().as_secs() < 240,
            "nothing says it was refused"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(
        (of("unit"), of("facts")),
        (1, 0),
        "a unit of std alone was made"
    );
}

/// A toolchain carries std checked as a unit of its own (`lib/std-unit`, written by
/// `velt cache std-unit`): the first check and build of an install, whatever its place and its files'
/// times, take it where they look for a unit, and write nothing there. One that isn't of this std or
/// this compiler, or is damaged, is not used, and the program is checked as without it.
#[test]
fn an_installed_toolchain_s_std_unit_serves_the_first_check() {
    let tmp = test_dir::TestDir::new();
    let Some(packaged) = install(tmp.path()) else {
        return;
    };
    let work = tmp.path().join("work");
    std::fs::create_dir_all(&work).unwrap();
    let out = packaged.join("lib").join("std-unit");
    let args = ["cache", "std-unit", "--out", &*out.to_string_lossy()];
    // Twice: packaging again leaves one unit.
    for _ in 0..2 {
        let off = [("VELT_BUILD_CACHE", "off")];
        let made = velt_with(&packaged, &work, &tmp.path().join("home"), &args, &off);
        let said = String::from_utf8_lossy(&made.stderr).into_owned();
        assert!(made.status.success(), "{said}");
        let mut kinds: Vec<_> = (tree(&out).keys())
            .map(|p| p.extension().unwrap().to_string_lossy().into_owned())
            .collect();
        kinds.sort();
        assert_eq!(kinds, ["facts", "unit"], "{said}");
    }

    // The install: a copy at another place, its files written later than the packaged ones.
    let prefix = tmp.path().join("installed").join("velt");
    copy_tree(&packaged, &prefix);
    std::fs::remove_dir_all(&packaged).unwrap();
    let unit = prefix.join("lib").join("std-unit");
    let shipped = tree(&unit);
    let main = "async function f(): Promise<number> {\n  return 1;\n}\n\
                async function main() {\n  console.log(`hi ${1 + (await f())}`);\n}\n";
    std::fs::write(work.join("a.velt"), main).unwrap();
    let wrong = "class A implements Disposable {}\nconsole.log(new A());\n";
    std::fs::write(work.join("wrong.velt"), wrong).unwrap();
    let mut homes = 0;
    // On a machine where Velt never ran: its output, and whether std's unit was loaded.
    let mut fresh = |args: &[&str], units: &str| {
        homes += 1;
        let home = tmp.path().join(format!("home-{homes}"));
        let cache = home.join("cache");
        let env = [
            ("VELT_BUILD_CACHE", &*cache.to_string_lossy()),
            ("VELT_UNITS", units),
            ("VELT_UNITS_SAY", "1"),
        ];
        let o = velt_with(&prefix, &work, &home, args, &env);
        let err = String::from_utf8_lossy(&o.stderr).into_owned();
        let kept = (cache.is_dir().then(|| tree(&cache)).into_iter().flatten())
            .filter(|(p, _)| p.extension().is_some_and(|x| x == "unit"));
        assert_eq!(kept.count(), 0, "a unit in the cache: {err}");
        let loaded = err.contains("std's unit loaded from disk");
        (o, err, loaded)
    };
    let (o, err, loaded) = fresh(&["check", "a.velt"], "always");
    assert!(o.status.success() && loaded, "{err}");
    let (o, err, loaded) = fresh(&["run", "a.velt"], "always");
    assert!(loaded, "{err}");
    assert_eq!(String::from_utf8_lossy(&o.stdout), "hi 2\n", "{err}");
    let (o, err, loaded) = fresh(&["check", "a.velt"], "off");
    assert!(o.status.success() && !loaded, "{err}");
    // An error's note names std's file where it is installed, not where it was packaged.
    let (with, without) = (
        fresh(&["check", "wrong.velt"], "always"),
        fresh(&["check", "wrong.velt"], "off"),
    );
    let errors = |e: &str| -> Vec<String> {
        let said = |l: &&str| !l.starts_with("velt-units: ") && !l.starts_with("velt: prebuilt");
        let lines = e.lines().filter(said);
        lines.map(str::to_string).collect()
    };
    assert!(with.2 && !with.0.status.success(), "{}", with.1);
    assert_eq!(errors(&with.1), errors(&without.1));
    let named = prefix.join("std/lang/disposable").display().to_string();
    assert!(with.1.contains(&named), "{named}: {}", with.1);
    assert_eq!(
        tree(&unit),
        shipped,
        "the toolchain's directory was written"
    );

    // Damaged in the middle, cut short, and with damaged facts: checked as without a unit.
    for (path, bytes) in &shipped {
        let mut flipped = bytes.clone();
        flipped[bytes.len() / 2] ^= 0x15;
        for damaged in [flipped, bytes[..bytes.len() / 2].to_vec(), vec![]] {
            std::fs::write(unit.join(path), damaged).unwrap();
            let (o, err, loaded) = fresh(&["check", "a.velt"], "always");
            assert!(o.status.success() && !loaded, "{}: {err}", path.display());
        }
        std::fs::write(unit.join(path), bytes).unwrap();
    }
    let (_, err, loaded) = fresh(&["check", "a.velt"], "always");
    assert!(loaded, "{err}");

    // Another compiler: the executable with another version in it.
    #[cfg(target_os = "linux")]
    {
        let exe = prefix.join("bin").join(EXE);
        let own = std::fs::read(&exe).unwrap();
        let version = env!("CARGO_PKG_VERSION").as_bytes();
        let mut other = own.clone();
        let mut at = 0;
        while let Some(i) = (other[at..].windows(version.len())).position(|w| w == version) {
            other[at + i] ^= 1;
            at += i + version.len();
        }
        assert!(at > 0, "no version in the executable");
        // Or one of the same version, built from other sources.
        let longer = [&own[..], b"0"].concat();
        for bytes in [other, longer] {
            std::fs::write(&exe, &bytes).unwrap();
            let (o, err, loaded) = fresh(&["check", "a.velt"], "always");
            assert!(o.status.success() && !loaded, "{err}");
        }
        std::fs::write(&exe, &own).unwrap();
    }

    // One byte of std changed, in a comment of a file the program doesn't use.
    let edited = prefix.join("std/compress/index.velt");
    let mut text = std::fs::read_to_string(&edited).unwrap();
    text.push('\n');
    std::fs::write(&edited, text).unwrap();
    let (o, err, loaded) = fresh(&["run", "a.velt"], "always");
    assert!(!loaded, "{err}");
    assert_eq!(String::from_utf8_lossy(&o.stdout), "hi 2\n", "{err}");
}
