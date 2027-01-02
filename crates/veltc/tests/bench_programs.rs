//! The benchmark programs keep compiling: every `bench/**/*.velt` goes through parse, sema,
//! lowering and VIR verification (no codegen or linking, so the set checks in seconds).
//!
//! A program inside a package (a directory with `package.velt`: the server benchmarks depend on the
//! repository's packages by path) is compiled with that package's dependencies. Those that depend
//! on the database packages (github.com/velt-lang/db, by git) are checked by an ignored test, which
//! the nightly runs: it fetches them, and no pull request's test needs the network.
//!
//! Nothing else builds `bench/`, so a change to the standard library or the checker that breaks
//! a benchmark (a driver function gaining an error type, say) would otherwise go unnoticed until
//! someone runs it. The gate runs this test whenever the compiler, the standard library or
//! `bench/` changes (crates/xtask/src/plan.rs).
//!
//! A program that does not name `WeakMap`, `WeakSet` or `WeakRef`, or write a `weak` type, must
//! have no weak-capable types (docs/internals/design/weak-refs.md): its VIR is the one it had
//! before weak references existed, which shows as no call of the weak runtime (every release of a
//! weak-capable type has one).

mod no_window;
mod velt_cli;

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};

use veltc::cli::Emit;
use veltc::driver::{self, BuildError, BuildOptions, Session};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root")
}

/// The `.velt` files under `dir`, recursively, sorted; a file whose name starts with `_`, or is in such a
/// directory, is a module of a program, checked through the program that imports it (as in the goldens).
fn programs(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("directory entry").path();
        let module = (path.file_name()).is_some_and(|n| n.to_string_lossy().starts_with('_'));
        if module {
            continue;
        }
        if path.is_dir() {
            out.extend(programs(&path));
        } else if path.extension().is_some_and(|e| e == "velt")
            && path.file_name() != Some(vpm::manifest::MANIFEST_FILE.as_ref())
        {
            out.push(path);
        }
    }
    out.sort();
    out
}

/// Whether one of the program's first lines says `// requires: unix` or `// requires: windows`
/// (as in the goldens) and this host is the other: the program is not checked here.
fn other_os_only(path: &Path) -> bool {
    let src = std::fs::read_to_string(path).unwrap_or_default();
    let wants = |what: &str| {
        src.lines()
            .take(10)
            .filter_map(|l| l.trim().strip_prefix("// requires:"))
            .any(|names| names.split_whitespace().any(|n| n == what))
    };
    (wants("unix") && cfg!(windows)) || (wants("windows") && !cfg!(windows))
}

/// Whether the package `path` is in has a dependency from git, which has to be fetched.
fn fetches_packages(path: &Path) -> bool {
    (path.parent().and_then(vpm::manifest::find_package_root)).is_some_and(|root| {
        let manifest = vpm::manifest::Manifest::from_dir(&root).expect("package.velt");
        (manifest.dependencies.values())
            .any(|d| matches!(d, vpm::manifest::Dependency::Detailed(d) if d.git.is_some()))
    })
}

/// The dependencies of the package `path` is in (none outside a package), for this machine: all
/// are directories of this repository.
fn package_graph(path: &Path) -> Result<Option<vpm::PackageGraph>, String> {
    let Some(root) = path.parent().and_then(vpm::manifest::find_package_root) else {
        return Ok(None);
    };
    vpm::local::graph(&root, Some(&velt_codegen_cl::host_triple())).map(Some)
}

/// What the program at `path` is built for, when that isn't this machine: those of
/// bench/wasm_threads run on several threads in a browser, and may call host functions only a page
/// has.
fn target(path: &Path) -> Option<String> {
    let browser = path.starts_with(root().join("bench/wasm_threads"));
    browser.then(|| "wasm32-unknown-unknown-threads".to_string())
}

/// Compiles one program to verified VIR; `Some(message)` when it fails.
fn compile(path: &Path) -> Option<String> {
    if other_os_only(path) {
        return None;
    }
    let packages = match package_graph(path) {
        Ok(graph) => graph,
        Err(e) => return Some(format!("error: installing its package's dependencies: {e}")),
    };
    let opts = BuildOptions {
        input: path.to_path_buf(),
        emit: Emit::Vir,
        target: target(path),
        packages,
        ..Default::default()
    };
    let mut sess = Session::new();
    match catch_unwind(AssertUnwindSafe(|| driver::compile(&mut sess, &opts))) {
        Ok(Ok(vir)) => weak_without_weak_collections(path, &vir),
        Ok(Err(BuildError::Diagnostics)) => Some(sess.render_diagnostics()),
        Ok(Err(BuildError::Failed(msg))) => {
            Some(format!("{}\nerror: {msg}", sess.render_diagnostics()))
        }
        Ok(Err(BuildError::Ice(msg))) => Some(format!("internal compiler error: {msg}")),
        Err(_) => Some("the compiler panicked".to_string()),
    }
}

/// `Some(message)` when `vir` calls std's weak core (std/lang/hooks/weak.velt) although its
/// program never names a weak collection or writes a `weak` type (`parent: weak Node | null`).
fn weak_without_weak_collections(path: &Path, vir: &velt_vir::vir::Program) -> Option<String> {
    let src = std::fs::read_to_string(path).unwrap_or_default();
    if ["WeakMap", "WeakSet", "WeakRef", ": weak "]
        .iter()
        .any(|n| src.contains(n))
    {
        return None;
    }
    let weak: Vec<&str> = vir
        .funcs
        .iter()
        .map(|f| f.symbol.as_str())
        .filter(|s| s.starts_with("_V3stdP4langP5hooksP4weakN"))
        .collect();
    (!weak.is_empty()).then(|| {
        format!("weak-capable types in a program without weak collections (calls {weak:?})")
    })
}

/// The programs `bench/nightly.sh` lists with `"$ROOT"/bench/<path>`.
fn nightly_programs(root: &Path) -> Vec<PathBuf> {
    let script = std::fs::read_to_string(root.join("bench/nightly.sh")).expect("bench/nightly.sh");
    let mut out = vec![];
    for (at, _) in script.match_indices("\"$ROOT\"/bench/") {
        let rest = &script[at + "\"$ROOT\"/".len()..];
        let word = &rest[..rest.find([' ', ')', '\n']).unwrap_or(rest.len())];
        match word.strip_suffix("*.velt") {
            Some(dir) => {
                let entries = std::fs::read_dir(root.join(dir)).expect("a listed directory");
                out.extend(
                    entries
                        .map(|e| e.expect("directory entry").path())
                        .filter(|p| p.extension().is_some_and(|e| e == "velt")),
                );
            }
            None => out.push(root.join(word)),
        }
    }
    out
}

/// The nightly guard runs each program with no arguments and stops at the first that fails, so
/// one that indexes `process.argv` or `args()` without a default leaves every later benchmark
/// unmeasured (`bench/map_keys.velt`, #4635).
/// Such a program belongs in a directory the guard does not list.
#[test]
fn nightly_benchmarks_need_no_arguments() {
    let root = &root();
    let all = nightly_programs(root);
    assert!(all.len() > 50, "only {} programs found", all.len());
    let failures: Vec<String> = all
        .iter()
        .filter(|path| {
            std::fs::read_to_string(path)
                .unwrap_or_default()
                .lines()
                .any(|l| {
                    (l.contains("process.argv[") || l.contains("args()[")) && !l.contains("??")
                })
        })
        .map(|path| path.display().to_string())
        .collect();
    assert!(
        failures.is_empty(),
        "benchmarks bench/nightly.sh runs with no arguments read one without a default:\n{}",
        failures.join("\n")
    );
}

/// The shell scripts under `dir`, recursively, with their text.
fn scripts(dir: &Path, out: &mut Vec<(PathBuf, String)>) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("directory entry").path();
        if path.is_dir() {
            scripts(&path, out);
        } else if path.extension().is_some_and(|e| e == "sh") {
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            out.push((path, text));
        }
    }
}

/// With a `$VELT_HOME` of its own a cargo-built velt finds no pinned zig, and compiles release
/// programs with the system's clang: numbers of an LLVM no installed velt uses, with a warning in
/// a log nobody reads (#5228).
#[test]
fn bench_scripts_with_a_home_of_their_own_name_the_clang() {
    let bench = root().join("bench");
    let mut all = vec![];
    scripts(&bench, &mut all);
    all.sort();
    let builds = |t: &str| t.contains("VELT_HOME") && t.contains("--release");
    let named = |t: &str| {
        let code = || t.lines().filter(|l| !l.trim_start().starts_with('#'));
        code().any(|l| {
            l.contains("/pinned_zig.sh\"") || l.contains("VELT_ZIG") || l.contains("VELT_CLANG")
        })
    };
    let missing: Vec<String> = (all.iter())
        .filter(|(_, text)| builds(text) && !named(text))
        .map(|(path, _)| path.display().to_string())
        .collect();
    assert!(
        missing.is_empty(),
        "source bench/pinned_zig.sh in these scripts, or say which clang they mean:\n{}",
        missing.join("\n")
    );
}

/// The tests of the showcase's report (bench/showcase/test_report.py), which `run.sh` there runs
/// first: that every Benchmarks Game program says how many threads it computes on, among them. A
/// program added without that stops the showcase at its start.
#[test]
fn the_showcase_s_report_passes_its_tests() {
    let python = ["python3", "python"].into_iter().find(|p| {
        let version = no_window::command(p).arg("--version").output();
        version.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).starts_with("Python 3"))
    });
    let Some(python) = python else {
        assert!(std::env::var_os("CI").is_none(), "no Python 3");
        eprintln!("skipped: no Python 3");
        return;
    };
    let out = no_window::command(python)
        .args(["-B", "-m", "unittest", "test_report"])
        .current_dir(root().join("bench/showcase"))
        .output()
        .expect("run the report's tests");
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "bench/showcase/test_report.py:\n{said}"
    );
}

#[test]
fn bench_programs_compile() {
    let root = &root();
    let mut all = programs(&root.join("bench"));
    all.retain(|p| !fetches_packages(p));
    assert!(!all.is_empty(), "no programs under bench/");
    let failures: Vec<String> = std::thread::scope(|scope| {
        let workers: Vec<_> = all
            .chunks(all.len().div_ceil(8))
            .map(|chunk| {
                scope.spawn(move || {
                    chunk
                        .iter()
                        .filter_map(|p| {
                            let rel = p.strip_prefix(root).unwrap_or(p).display().to_string();
                            compile(p).map(|m| format!("{rel}:\n{m}"))
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().expect("worker"))
            .collect()
    });
    println!("bench: {} programs checked", all.len());
    assert!(failures.is_empty(), "\n{}", failures.join("\n\n"));
}

/// The benchmarks on the database packages (bench/web, bench/chat, bench/feed) check with the
/// packages their lock files pin, fetched by `velt`, and all of them pin one commit, which
/// bench/velt_db.sh takes too.
#[test]
#[ignore = "fetches github.com/velt-lang/db: the nightly run has it"]
fn bench_programs_with_fetched_packages_compile() {
    let mut all = programs(&root().join("bench"));
    all.retain(|p| fetches_packages(p));
    assert!(!all.is_empty(), "no benchmark depends on a package by git");
    let home = tempfile::tempdir().unwrap();
    let mut failures = vec![];
    for program in &all {
        let out = velt_cli::command()
            .args(["check", "--locked"])
            .arg(program.file_name().unwrap())
            .current_dir(program.parent().unwrap())
            .env("VELT_HOME", home.path())
            .env("VELT_NATIVE_FROM_SOURCE", "1")
            .env("NO_COLOR", "1")
            .output()
            .expect("run velt check");
        if !out.status.success() {
            let said = String::from_utf8_lossy(&out.stderr);
            failures.push(format!("{}:\n{said}", program.display()));
        }
    }
    println!(
        "bench: {} programs with fetched packages checked",
        all.len()
    );
    assert!(failures.is_empty(), "\n{}", failures.join("\n\n"));
}

/// The benchmarks on the database packages use one commit of velt-lang/db, so that their numbers
/// and those of its own benchmarks (bench/velt_db.sh) are of the same packages.
#[test]
fn the_database_packages_are_pinned_to_one_commit() {
    let bench = root().join("bench");
    let mut pins = vec![];
    for manifest in ["web", "chat/velt", "feed/velt"].map(|d| bench.join(d).join("package.velt")) {
        let text = std::fs::read_to_string(&manifest).expect("package.velt");
        let rev = (text.split("rev: \"").nth(1)).and_then(|r| r.split('"').next());
        let rev = rev.unwrap_or_else(|| panic!("{}: no pinned commit", manifest.display()));
        assert_eq!(rev.len(), 40, "{}: {rev}", manifest.display());
        let lock = std::fs::read_to_string(manifest.with_file_name("velt.lock.json")).unwrap();
        assert!(
            lock.contains(&format!("#{rev}\"")),
            "{}: velt.lock.json has another commit",
            manifest.display()
        );
        pins.push(rev.to_string());
    }
    pins.dedup();
    assert_eq!(pins.len(), 1, "{pins:?}");
}

/// The public std modules under `dir` (`std/` paths without `/index.velt`, as `velt/` names
/// them): those user code may import (`velt_common::std_modules::importable`), a folder's
/// `index.velt` outside the prelude and `lang/`, and the modules in the old form until they leave
/// std (`sqlite.velt`).
fn std_modules(std: &Path, dir: &Path, out: &mut Vec<String>) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
    for entry in entries {
        let path = entry.expect("directory entry").path();
        let rel = path
            .strip_prefix(std)
            .expect("under std/")
            .to_string_lossy();
        let rel = rel.replace('\\', "/");
        if path.is_dir() {
            std_modules(std, &path, out);
        } else if velt_common::std_modules::importable(&rel)
            && (rel.ends_with("/index.velt") || !rel.contains('/'))
        {
            let module = rel.strip_suffix(".velt").unwrap_or(&rel);
            out.push(module.strip_suffix("/index").unwrap_or(module).to_string());
        }
    }
}

/// `compile/check_all_std` (bench/nightly.sh) divides the instructions of `velt check
/// bench/compile/all_std.velt` by the code lines of all of `std/`: a cost per line only while
/// that program loads every std module. A module it misses counts as lines nobody checks, and
/// importing it later from a checked module shows as a slowdown per line. User code imports only
/// public modules, whose own imports reach their internal files.
#[test]
fn all_std_imports_every_std_module() {
    let root = &root();
    let src = std::fs::read_to_string(root.join("bench/compile/all_std.velt")).expect("all_std");
    let std = root.join("std");
    let mut modules = vec![];
    std_modules(&std, &std, &mut modules);
    modules.sort();
    assert!(!modules.is_empty(), "no modules under std/");
    let missing: Vec<String> = modules
        .into_iter()
        .filter(|m| !src.contains(&format!("from \"velt/{m}\";")))
        .map(|m| {
            format!(
                "import * as std_{} from \"velt/{m}\";",
                m.replace(['/', '-'], "_")
            )
        })
        .collect();
    assert!(
        missing.is_empty(),
        "bench/compile/all_std.velt does not import every public std module; add:\n{}",
        missing.join("\n")
    );
}

/// All of std type-checks (#1658): every program checks the std definitions it reaches only
/// (docs/internals/design/lazy-std.md), and a program may import std's public modules only, so
/// `velt check --std` (every file of std, every definition) is what checks all of it, internal
/// files and the prelude's free functions included. It must report nothing, not even a warning.
#[test]
fn all_of_std_checks_without_diagnostics() {
    let root = &root();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["check", "--std"])
        .current_dir(root)
        .env("VELT_STD", root.join("std"))
        .output()
        .expect("run velt check --std");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success() && stderr.trim().is_empty(),
        "velt check --std:\n{stderr}"
    );
}

/// `velt check --std` checks the files nothing public reaches too (an internal helper only a
/// white-box test uses): an error in one is reported.
#[test]
fn check_std_reaches_internal_files() {
    let root = &root();
    let tmp = tempfile::tempdir().unwrap();
    let std = tmp.path().join("std");
    copy_dir(&root.join("std"), &std);
    std::fs::write(
        std.join("collections/unreached_probe.velt"),
        "// velt/collections (internal): a probe nothing imports.\nexport function probe(): i64 {\n  return \"not a number\";\n}\n",
    )
    .unwrap();
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["check", "--std"])
        .current_dir(tmp.path())
        .env("VELT_STD", &std)
        .output()
        .expect("run velt check --std");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && stderr.contains("unreached_probe.velt"),
        "{stderr}"
    );
}

/// `velt check --std` compares the variants of std's own conditional imports; a program's check,
/// which can't change them, does not.
#[test]
fn check_std_compares_std_s_variants() {
    let root = &root();
    let tmp = tempfile::tempdir().unwrap();
    let std = tmp.path().join("std");
    copy_dir(&root.join("std"), &std);
    // The variants for the operating systems and the one for JS hosts, which no build here
    // selects, disagree on `added`.
    let js = std.join("lang/random/os_js.velt");
    let mut src = std::fs::read_to_string(&js).unwrap();
    src.push_str("\n/** Only here. */\nexport function added(): i64 {\n  return 1;\n}\n");
    std::fs::write(&js, src).unwrap();
    std::fs::write(
        tmp.path().join("main.velt"),
        "console.log(Math.random() < 1);\n",
    )
    .unwrap();
    let check = |what: &str| {
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["check", what])
            .current_dir(tmp.path())
            .env("VELT_STD", &std)
            .output()
            .expect("run velt check");
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        (out.status.success(), said)
    };
    let (ok, said) = check("--std");
    assert!(!ok && said.contains("`#os-random`: `added`"), "{said}");
    let (ok, said) = check("main.velt");
    assert!(ok, "{said}");
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_dir(&path, &to.join(entry.file_name()));
        } else {
            std::fs::copy(&path, to.join(entry.file_name())).unwrap();
        }
    }
}
