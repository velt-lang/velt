use super::*;
use std::path::PathBuf;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn reason(paths: &[&str]) -> Option<String> {
    let graph = Graph::default();
    os_layer_reason(
        &graph,
        &paths.iter().map(|p| p.to_string()).collect::<Vec<_>>(),
    )
}

fn strings(paths: &[&str]) -> Vec<String> {
    paths.iter().map(|p| p.to_string()).collect()
}

#[test]
fn os_layers_run_everything_on_windows_and_macos() {
    for path in [
        "crates/velt_codegen_llvm/src/emit.rs",
        "crates/velt_codegen_cl/src/lib.rs",
        "crates/velt_support/build.rs",
        "crates/velt_link/src/lib.rs",
        "crates/velt_toolchain/src/zig.rs",
        "crates/veltc/build.rs",
        "Cargo.lock",
        "rust-toolchain.toml",
        ".github/workflows/ci.yml",
        "scripts/check.sh",
        "crates/xtask/src/zig.rs",
        "std/fs/whole/read.velt",
        "std/net/http/client.velt",
        "std/prelude/timers.velt",
        // A file for one OS anywhere, and the files os.rs knows have a macOS branch.
        "std/lang/hooks/clock_darwin.velt",
        "std/lang/hooks/clock_win32.velt",
        "crates/veltc/src/dev/fault_unix.rs",
        "crates/veltc/src/dev/supervisor.rs",
        "crates/velt_vir/src/c_abi.rs",
        "crates/veltc/tests/wasm_goldens.rs",
        // One path per OS_LAYERS entry, so that dropping one fails here.
        "crates/velt_support/src/lib.rs",
        ".cargo/config.toml",
        "std/ffi/errno.velt",
        "std/host/env.velt",
        "std/native/lib.velt",
        "std/os/index.velt",
        "std/process/child/spawn.velt",
        "std/task/pool.velt",
        "std/time/zone.velt",
        "std/arch/arm/aes.velt",
        "crates/veltc/src/link.rs",
        "crates/veltc/src/commands/build.rs",
        "crates/veltc/src/driver/memory.rs",
        "crates/veltc/src/driver/std_cache/prebuilt.rs",
        "crates/veltc/src/native/mod.rs",
        "crates/velt_loader/src/import_meta.rs",
        // And per marker, outside every listed directory.
        "crates/velt_sema/src/a_win32.rs",
        "crates/velt_sema/src/a_windows.rs",
        "crates/velt_sema/src/a_darwin.rs",
        "crates/velt_sema/src/a_macos.rs",
        "crates/velt_sema/src/a_unix.rs",
        "crates/velt_sema/src/a_posix.rs",
    ] {
        assert!(reason(&[path]).is_some(), "{path} should be an OS layer");
    }
}

#[test]
fn other_changes_check_the_subset() {
    for path in [
        "crates/velt_sema/src/lib.rs",
        "crates/velt_syntax/src/parse.rs",
        "crates/veltc/src/commands/run.rs",
        "crates/veltc/tests/std_scheduler.rs",
        "std/json/parse.velt",
        "std/lang/hooks/sched.velt",
        "std/lang/hooks/clock_linux.velt",
        "tests/golden/std/fs_read.velt",
        "docs/internals/maintaining.md",
        // Documentation never counts, even in an OS layer.
        "std/fs/README.md",
        ".github/README.md",
    ] {
        assert_eq!(reason(&[path]), None, "{path}");
    }
    assert!(reason(&["std/json/parse.velt", "crates/velt_support/src/lib.rs"]).is_some());
}

#[test]
fn a_golden_is_os_sensitive_by_its_imports_c_declarations_and_requirements() {
    let yes = [
        "import { readFile } from \"velt/fs\";",
        "import { spawn } from \"velt/process/child\";",
        "import { Mutex } from 'velt/sync';",
        "declare c function getpid(): i32;",
        "// requires: unix\nprint(1);",
    ];
    for src in yes {
        assert!(golden_source_is_os_sensitive(src), "{src}");
    }
    let no = [
        "import { parse } from \"velt/json\";",
        "import { fsHelper } from \"./velt/fs\";",
        "import { x } from \"velt/fsx\";",
        "print(\"declare c\");",
        "// requires-env: DATABASE_URL",
    ];
    for src in no {
        assert!(!golden_source_is_os_sensitive(src), "{src}");
    }
}

#[test]
fn goldens_are_the_families_and_the_os_sensitive_files_outside_them() {
    let files = [
        ("tests/golden/std/fs_read.velt", "print(1)"),
        ("tests/golden/lang/math.velt", "print(1)"),
        (
            "tests/golden/lang/getpid.velt",
            "declare c function getpid(): i32;",
        ),
    ];
    let set = goldens(files);
    assert!(set.contains("tests/golden/std/fs_"));
    // Inside a family: no entry of its own.
    assert!(!set.contains("tests/golden/std/fs_read.velt"));
    assert!(set.contains("tests/golden/lang/getpid.velt"));
    assert!(!set.contains("tests/golden/lang/math.velt"));
}

#[test]
fn the_subset_has_shards_of_its_own_off_linux() {
    let oses = ["ubuntu-latest", "windows-latest", "macos-latest"];
    let subset = golden_shards_json(&oses, true);
    assert!(
        subset.contains(r#""ubuntu-latest":["1/10","2/10","#),
        "{subset}"
    );
    assert!(
        subset.contains(r#""windows-latest":["1/2","2/2"]"#),
        "{subset}"
    );
    assert!(
        subset.contains(r#""macos-latest":["1/2","2/2"]"#),
        "{subset}"
    );
    assert_eq!(
        golden_shards_json(&oses, false),
        os::golden_shards_json(&oses)
    );
    for (os, _) in os::GOLDEN_SHARDS {
        assert!(SUBSET_GOLDEN_SHARDS.iter().any(|(o, _)| o == os), "{os}");
    }
}

#[test]
fn full_without_a_base_checks_everything_everywhere() {
    let plan = full_plan(&root(), None, &OsScope::default()).unwrap();
    assert!(plan.full && plan.os_layers.is_some());
}

#[test]
fn github_lines_say_what_windows_and_macos_check() {
    let mut plan = Plan::everything("test");
    assert!(github_lines(&plan).starts_with("os_scope=full\n"));
    plan.os_layers = None;
    assert!(github_lines(&plan).starts_with("os_scope=subset\n"));
}

#[test]
fn a_long_golden_filter_goes_to_a_file() {
    let root = root();
    assert_eq!(
        golden_filter(&root, "a,b").unwrap(),
        ("VELT_GOLDEN", "a,b".to_string())
    );
    let long: Vec<String> = (0..2000)
        .map(|i| format!("tests/golden/x{i}.velt"))
        .collect();
    let (var, file) = golden_filter(&root, &long.join(",")).unwrap();
    assert_eq!(var, "VELT_GOLDEN_FILE");
    let text = std::fs::read_to_string(&file).unwrap();
    assert_eq!(text.lines().collect::<Vec<_>>(), long);
}

/// The data names what exists: every crate is in the workspace, every test family and golden
/// family matches something (a renamed test or golden must not drop out silently).
#[test]
fn the_data_names_what_exists() {
    let root = root();
    let graph = Graph::load(&root).unwrap();
    let plan = Plan::os_subset(&root, &graph, None).unwrap();
    let binaries = list(&root.join("crates/veltc/tests"), "rs").unwrap();
    for family in VELTC_TESTS {
        assert!(
            binaries.iter().any(|b| b.starts_with(family)),
            "VELTC_TESTS: no crates/veltc/tests/{family}*.rs"
        );
    }
    for suffix in VELTC_TEST_SUFFIXES {
        assert!(
            binaries.iter().any(|b| b.ends_with(suffix)),
            "VELTC_TEST_SUFFIXES: no crates/veltc/tests/*{suffix}.rs"
        );
    }
    let Veltc::Some(selected) = &plan.veltc else {
        panic!("the subset selects veltc's tests by name");
    };
    assert!(selected.contains("push_header_vir") && selected.contains("std_scheduler_rescue"));
    assert!(!selected.contains("units") && !selected.contains("wasm_goldens"));
    let mut files = vec![];
    collect_goldens(&root, &root.join("tests/golden"), &mut files).unwrap();
    collect_goldens(&root, &root.join("examples"), &mut files).unwrap();
    for family in GOLDEN_FAMILIES {
        assert!(
            files.iter().any(|f| f.contains(family)),
            "GOLDEN_FAMILIES: no golden path contains {family}"
        );
    }
    assert!(plan.packages.iter().all(|p| graph.deps.contains_key(p)));
    assert!(plan.os_subset && plan.os_layers.is_none() && plan.rust);
}

/// The subset stays a subset: between a twentieth and a third of the goldens (its shards are
/// sized for about a sixth, SUBSET_GOLDEN_SHARDS), with every golden that is known to fail only
/// on some OSes, and every one that says it needs an OS or symbolic links.
#[test]
fn the_subset_is_a_sixth_of_the_goldens_with_the_os_specific_ones() {
    let root = root();
    let plan = Plan::os_subset(&root, &Graph::load(&root).unwrap(), None).unwrap();
    let Goldens::Matching(selected) = &plan.goldens else {
        panic!("the subset selects goldens");
    };
    let mut files = vec![];
    collect_goldens(&root, &root.join("tests/golden"), &mut files).unwrap();
    let chosen = |f: &str| selected.iter().any(|s| f.contains(s.as_str()));
    let n = files.iter().filter(|f| chosen(f)).count();
    let share = n as f64 / files.len() as f64;
    assert!(
        (0.05..0.34).contains(&share),
        "{n} of {} goldens",
        files.len()
    );
    for f in &files {
        let src = std::fs::read_to_string(root.join(f)).unwrap();
        if src.lines().any(|l| l.starts_with("// requires: ")) {
            assert!(chosen(f), "{f} has a `// requires:` line");
        }
    }
    let known =
        std::fs::read_to_string(root.join("crates/veltc/tests/golden_known_failing.txt")).unwrap();
    for line in known.lines().filter(|l| l.contains(" os=")) {
        let path = line.split_whitespace().next().unwrap();
        assert!(chosen(path), "{path} fails only on some OSes");
    }
}

/// Every OS_LAYERS entry names something the repository has: a renamed directory must not
/// silently stop being a layer.
#[test]
fn every_os_layer_exists() {
    let tracked = crate::changes::git(&root(), &["ls-files"]).unwrap();
    let tracked: Vec<&str> = tracked.lines().collect();
    for layer in OS_LAYERS {
        assert!(
            tracked.iter().any(|t| t.starts_with(layer)),
            "OS_LAYERS: nothing tracked starts with {layer}"
        );
    }
}

/// The std files std/imports.velt picks for Windows, macOS, arm64 or the native unwinder, and
/// the std files that declare C functions, are layers whatever their names.
#[test]
fn std_files_are_layers_by_what_they_hold() {
    let root = root();
    let graph = Graph::load(&root).unwrap();
    for path in [
        "std/imports.velt",
        "std/lang/hooks/unwind_seh.velt",
        "std/lang/hooks/reactor_afd.velt",
        "std/lang/hooks/reactor_kqueue.velt",
        "std/lang/hooks/unwind_itanium.velt",
        "std/lang/math/fma_arm64.velt",
        "std/lang/hooks/heap_mimalloc.velt",
        // Of an entry on one line.
        "std/dev/stop_win32.velt",
        "std/sync/slot.velt",
    ] {
        assert!(
            root.join(path).is_file(),
            "{path} is gone: pick another example"
        );
        assert!(
            os_layer_reason(&graph, &strings(&[path])).is_some(),
            "{path}"
        );
    }
    // Each rule on its own: the key that picks the file, and the C declarations.
    let why = |p: &str| graph.std_os_files.get(p).cloned().unwrap_or_default();
    assert!(why("std/lang/hooks/unwind_seh.velt").contains("for win32"));
    assert!(why("std/lang/hooks/reactor_kqueue.velt").contains("for darwin"));
    assert!(why("std/lang/math/fma_arm64.velt").contains("for arm64"));
    assert!(why("std/dev/stop_win32.velt").contains("for win32"));
    assert!(why("std/lang/hooks/unwind_itanium.velt").contains("for native"));
    assert_eq!(why("std/sync/slot.velt"), "it declares C functions");
    // Only `export declare c type timespec;`: clock_darwin and out_darwin use it.
    assert_eq!(
        why("std/lang/hooks/c_timespec.velt"),
        "it declares C functions"
    );
    // Every file under a win32 or darwin key, read independently of std_os_files.
    let imports = std::fs::read_to_string(root.join("std/imports.velt")).unwrap();
    for line in imports.lines().map(str::trim) {
        if line.starts_with("win32:") || line.starts_with("darwin:") {
            let file = line.split('"').nth(1).unwrap().trim_start_matches("./");
            let path = format!("std/{file}");
            assert!(
                os_layer_reason(&graph, std::slice::from_ref(&path)).is_some(),
                "{path}"
            );
        }
    }
    for path in ["std/json/parse.velt", "std/lang/hooks/sched.velt"] {
        if root.join(path).is_file() && !graph.std_os_files.contains_key(path) {
            assert_eq!(os_layer_reason(&graph, &strings(&[path])), None, "{path}");
        }
    }
}

/// The merge queue's plan (`Plan::for_changes`) decides as the train's does.
#[test]
fn the_queue_plan_says_whether_an_os_layer_changed() {
    let graph = Graph::load(&root()).unwrap();
    let plan = |paths: &[&str]| Plan::for_paths(&graph, &strings(paths));
    assert_eq!(plan(&["std/json/parse.velt"]).os_layers, None);
    assert_eq!(plan(&["crates/velt_sema/src/lib.rs"]).os_layers, None);
    assert!(plan(&["crates/velt_support/src/lib.rs"])
        .os_layers
        .is_some());
    assert!(plan(&["std/fs/whole/read.velt"]).os_layers.is_some());
    // A path that selects every check (CI) is a layer too; one that selects everything for
    // other reasons isn't, by itself.
    assert!(plan(&[".github/workflows/ci.yml"]).os_layers.is_some());
}

#[test]
fn changed_goldens_and_tests_join_the_subset() {
    let graph = Graph::load(&root()).unwrap();
    let paths = strings(&[
        "tests/golden/lang/foo.out",
        "tests/golden/lang/bar.velt",
        "tests/golden/lang/_helper.velt",
        "examples/apps/x/_lib/a.velt",
        "crates/veltc/tests/std_cache.rs",
        "crates/veltc/tests/workspaces/fixture.txt",
        "crates/velt_sema/tests/scaling.rs",
        "tests/std/net/socket.test.velt",
        "crates/veltc/tests/golden_known_failing.txt",
        "std/json/parse.velt",
    ]);
    let diff = "--- a/crates/veltc/tests/golden_known_failing.txt\n\
                +++ b/crates/veltc/tests/golden_known_failing.txt\n\
                @@ -2 +1,0 @@\n\
                -tests/golden/lang/rwlock_read_tasks_stop.velt   #2917 os=macos,windows\n";
    let got = changed_tests(&graph, &paths, diff);
    let want: BTreeSet<String> = [
        "tests/golden/lang/foo.velt",
        "tests/golden/lang/bar.velt",
        "helper:tests/golden/lang/_helper.velt",
        "helper:examples/apps/x/_lib/a.velt",
        "veltc:std_cache",
        "veltc:workspaces",
        "package:velt_sema",
        "veltc:std_tests",
        "tests/golden/lang/rwlock_read_tasks_stop.velt",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(got, want);
}

#[test]
fn the_extras_reach_the_subset() {
    let root = root();
    let graph = Graph::load(&root).unwrap();
    let mut plan = Plan::os_subset(&root, &graph, None).unwrap();
    add_extra(
        &mut plan,
        &graph,
        "tests/golden/lang/math.velt,veltc:units,package:velt_sema,package:nope",
    );
    let Goldens::Matching(goldens) = &plan.goldens else {
        panic!()
    };
    assert!(goldens.contains("tests/golden/lang/math.velt"));
    let Veltc::Some(bins) = &plan.veltc else {
        panic!()
    };
    assert!(bins.contains("units"));
    assert!(plan.packages.contains("velt_sema") && !plan.packages.contains("nope"));
}

/// The train's path: `--full --base <its base>` plans Windows and macOS from the changes since
/// the base, in a repository of its own.
#[test]
fn a_train_plans_windows_and_macos_from_its_changes() {
    let dir = std::env::temp_dir().join(format!("velt-os-subset-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("crates")).unwrap();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .current_dir(&dir)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    let write = |path: &str, text: &str| {
        let p = dir.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    git(&["init", "-q"]);
    write("std/json/parse.velt", "export const a = 1;\n");
    write("std/fs/read.velt", "export const b = 1;\n");
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "base"]);
    let base = git(&["rev-parse", "HEAD"]);
    write("std/json/parse.velt", "export const a = 2;\n");
    write("tests/golden/lang/new_thing.velt", "print(1);\n");
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "no layer"]);
    let plan = full_plan(&dir, Some(&base), &OsScope::default()).unwrap();
    assert_eq!(plan.os_layers, None);
    assert!(plan.os_extra.contains("tests/golden/lang/new_thing.velt"));
    let mid = git(&["rev-parse", "HEAD"]);
    write("std/fs/read.velt", "export const b = 2;\n");
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "a layer"]);
    let plan = full_plan(&dir, Some(&mid), &OsScope::default()).unwrap();
    assert!(plan.os_layers.unwrap().contains("std/fs/read.velt"));
    // Without a base nobody knows the changes: everything.
    assert!(full_plan(&dir, None, &OsScope::default())
        .unwrap()
        .os_layers
        .is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

/// What the subset's jobs read is what CI sets: the variables' names in ci.yml and
/// queue-goldens.yml, and the outputs that carry them.
#[test]
fn the_workflows_pass_the_scope_and_the_extras() {
    let read = |p: &str| std::fs::read_to_string(root().join(p)).unwrap();
    let ci = read(".github/workflows/ci.yml");
    let goldens = read(".github/workflows/queue-goldens.yml");
    let windows_and_macos = "!startsWith(matrix.os, 'ubuntu')";
    for want in [
        "os_scope: ${{ steps.plan.outputs.os_scope || 'full' }}".to_string(),
        "os_extra: ${{ steps.plan.outputs.os_extra }}".to_string(),
        format!("{SCOPE_VAR}: ${{{{ {windows_and_macos} && needs.queue-plan.outputs.os_scope || 'full' }}}}"),
        format!("{EXTRA_VAR}: ${{{{ needs.queue-plan.outputs.os_extra }}}}"),
        format!("scope: ${{{{ {windows_and_macos} && needs.queue-plan.outputs.os_scope || 'full' }}}}"),
        "extra: ${{ needs.queue-plan.outputs.os_extra }}".to_string(),
    ] {
        assert!(ci.contains(&want), "ci.yml lacks `{want}`");
    }
    // The golden build, every shard and every VIR identity shard.
    for want in [
        format!("{SCOPE_VAR}: ${{{{ inputs.scope }}}}"),
        format!("{EXTRA_VAR}: ${{{{ inputs.extra }}}}"),
    ] {
        assert_eq!(
            goldens.matches(&want).count(),
            3,
            "queue-goldens.yml: `{want}`"
        );
    }
    // The subset's release builds all go through LLVM (golden.rs `release_backend`).
    assert!(goldens.contains("|| inputs.scope == 'subset')\n            && 'all' || '4' }}"));
    let mut plan = Plan::everything("test");
    plan.os_layers = None;
    plan.os_extra = ["veltc:units".to_string()].into();
    assert!(github_lines(&plan).contains("\nos_extra=veltc:units\n"));
}

#[test]
fn the_named_families_stay_in_the_subset() {
    let root = root();
    let plan = Plan::os_subset(&root, &Graph::load(&root).unwrap(), None).unwrap();
    let Goldens::Matching(selected) = &plan.goldens else {
        panic!()
    };
    for golden in [
        "tests/golden/lang/import_meta.velt",
        "tests/golden/lang/locale_compare.velt",
        "tests/golden/lang/array_alloc_past_memory.velt",
        "tests/golden/std/fs_rm.velt",
        "tests/golden/lang/spawn_join.velt",
    ] {
        if root.join(golden).is_file() {
            assert!(
                selected.iter().any(|s| golden.contains(s.as_str())),
                "{golden}"
            );
        }
    }
    assert!(root.join("tests/golden/lang/import_meta.velt").is_file());
}

/// Helpers and support modules run what uses them.
#[test]
fn changed_helpers_run_their_users() {
    let got = resolve_changed(
        &root(),
        [
            "helper:tests/golden/std/_tls.velt".to_string(),
            "veltc:sched_workers_support".to_string(),
            "veltc:std_scheduler".to_string(),
        ]
        .into(),
    );
    assert!(got.contains("tests/golden/std/net_tls.velt"), "{got:?}");
    assert!(got.contains("veltc:std_scheduler_workers"), "{got:?}");
    assert!(got.contains("veltc:std_scheduler"));
    assert!(!got
        .iter()
        .any(|e| e.starts_with("helper:") || e == "veltc:sched_workers_support"));
}

/// `Plan::os_subset` reads the extras from the environment the jobs set: this test binary runs
/// itself again with `VELT_OS_EXTRA` and `VELT_OS_SCOPE` set, and the child checks the plan.
#[test]
fn the_subset_reads_the_extras_from_the_environment() {
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "os_subset::tests::extras_child",
            "--exact",
            "--ignored",
            "--nocapture",
        ])
        .env(
            EXTRA_VAR,
            "veltc:units,tests/golden/lang/math_extra_probe.velt",
        )
        .env(SCOPE_VAR, "subset")
        .env("VELT_OS_SUBSET_CHILD", "1")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && text.contains("1 passed"), "{text}");
}

/// The child of [`the_subset_reads_the_extras_from_the_environment`].
#[test]
#[ignore = "run by the_subset_reads_the_extras_from_the_environment"]
fn extras_child() {
    assert_eq!(std::env::var("VELT_OS_SUBSET_CHILD").as_deref(), Ok("1"));
    let plan = full_plan(&root(), None, &OsScope::from_env()).unwrap();
    assert!(plan.os_subset, "VELT_OS_SCOPE=subset gives the subset");
    let Veltc::Some(bins) = &plan.veltc else {
        panic!()
    };
    assert!(bins.contains("units"));
    let Goldens::Matching(goldens) = &plan.goldens else {
        panic!()
    };
    assert!(goldens.contains("tests/golden/lang/math_extra_probe.velt"));
}

/// The macOS and Windows jobs of a subset train run these tests with `VELT_OS_SCOPE=subset` and
/// `VELT_OS_EXTRA` set: they pass there too, the plans taking the scope as a parameter. This test
/// binary runs this module's tests again in a child with both set (all but this one, and the
/// two above that set them themselves).
#[test]
fn the_tests_pass_under_a_subset_jobs_environment() {
    if std::env::var_os("VELT_OS_SUBSET_CHILD").is_some() {
        return;
    }
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "os_subset::tests::",
            "--skip",
            "the_tests_pass_under_a_subset_jobs",
        ])
        .args(["--skip", "the_subset_reads_the_extras_from_the_environment"])
        .env(SCOPE_VAR, "subset")
        .env(
            EXTRA_VAR,
            "veltc:units,tests/golden/lang/math_extra_probe.velt",
        )
        .env("VELT_OS_SUBSET_CHILD", "1")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && text.contains(" passed; 0 failed"),
        "{text}"
    );
}
