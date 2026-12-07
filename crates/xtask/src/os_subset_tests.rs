use super::*;
use std::path::PathBuf;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn reason(paths: &[&str]) -> Option<String> {
    os_layer_reason(&paths.iter().map(|p| p.to_string()).collect::<Vec<_>>())
}

#[test]
fn os_layers_run_everything_on_windows_and_macos() {
    for path in [
        "crates/velt_codegen_llvm/src/emit.rs",
        "crates/velt_codegen_cl/src/lib.rs",
        "crates/velt_rt/src/timer.rs",
        "crates/velt_rt_host/src/lib.rs",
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
    assert!(reason(&["std/json/parse.velt", "crates/velt_rt/src/lib.rs"]).is_some());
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
        subset.contains(r#""ubuntu-latest":["1/3","2/3","3/3"]"#),
        "{subset}"
    );
    assert!(
        subset.contains(r#""windows-latest":["1/2","2/2"]"#),
        "{subset}"
    );
    assert!(subset.contains(r#""macos-latest":["1/1"]"#), "{subset}");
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
    let plan = full_plan(&root(), None).unwrap();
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
    let plan = Plan::os_subset(&root, &graph).unwrap();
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
            files.iter().any(|f| f.starts_with(family)),
            "GOLDEN_FAMILIES: no golden starts with {family}"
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
    let plan = Plan::os_subset(&root, &Graph::load(&root).unwrap()).unwrap();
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
