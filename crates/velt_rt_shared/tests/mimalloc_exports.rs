//! The mimalloc functions std's heap hooks call (`declare c("c") function mi_…`) are the ones the
//! shared runtime exports on macOS (crates/velt_rt/mimalloc_exports.txt, crates/velt_rt/build.rs),
//! where a debug program, which links it, takes mimalloc from it (velt_link shared.rs
//! `helpers_arg`): one the list lacks would fail every debug link there. On macOS the built dylib
//! is checked too.

use std::collections::BTreeSet;
use std::path::Path;

fn listed() -> BTreeSet<String> {
    include_str!("../../velt_rt/mimalloc_exports.txt")
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_string)
        .collect()
}

/// The C names of std's `declare c("c") function mi_…` (a `$suffix` names the same function).
fn declared(dir: &Path, out: &mut BTreeSet<String>) {
    for entry in std::fs::read_dir(dir).expect("a std directory").flatten() {
        let path = entry.path();
        if path.is_dir() {
            declared(&path, out);
            continue;
        }
        if path.extension().is_none_or(|e| e != "velt") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("a std file");
        for line in text.lines() {
            let Some(rest) = line.split("declare c(\"c\") function ").nth(1) else {
                continue;
            };
            let name: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if name.starts_with("mi_") {
                out.insert(name);
            }
        }
    }
}

#[test]
fn the_list_is_what_std_calls_of_mimalloc() {
    let mut std_calls = BTreeSet::new();
    declared(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
        &mut std_calls,
    );
    assert!(std_calls.contains("mi_malloc"), "{std_calls:?}");
    assert_eq!(
        listed(),
        std_calls,
        "crates/velt_rt/mimalloc_exports.txt must list exactly the mi_* functions std declares"
    );
}

/// The shared runtime of this test's profile, current: `cargo test` builds the crate's test
/// targets, not its cdylib, so the test builds it, unless the gate built the workspace first and
/// says so (`VELT_RT_PREBUILT=1`, as veltc's tests/runtime_support does); either way it fails on a
/// dylib older than the export list or the build script that passes it to the linker.
#[cfg(target_os = "macos")]
fn current_dylib() -> std::path::PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    if !std::env::var_os("VELT_RT_PREBUILT").is_some_and(|v| v == "1") {
        let mut args = vec!["build", "-p", "velt_rt_shared"];
        if !cfg!(debug_assertions) {
            args.push("--release");
        }
        let st = std::process::Command::new(env!("CARGO"))
            .args(&args)
            .current_dir(manifest)
            .status()
            .expect("run cargo");
        assert!(st.success(), "`cargo {}` failed", args.join(" "));
    }
    // target/<profile>/deps/<this test> → target/<profile>/libvelt_rt_shared.dylib
    let exe = std::env::current_exe().unwrap();
    let dylib = (exe.parent().and_then(|deps| deps.parent()))
        .unwrap()
        .join("libvelt_rt_shared.dylib");
    let modified = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let built = modified(&dylib).unwrap_or_else(|| panic!("{} not built", dylib.display()));
    for src in ["../velt_rt/mimalloc_exports.txt", "../velt_rt/build.rs"] {
        let src = manifest.join(src);
        assert!(
            modified(&src).is_none_or(|m| m <= built),
            "{} is older than {}: build it first (`cargo build -p velt_rt_shared`)",
            dylib.display(),
            src.display()
        );
    }
    dylib
}

#[cfg(target_os = "macos")]
#[test]
fn the_dylib_exports_every_listed_function() {
    let dylib = current_dylib();
    let Ok(out) = std::process::Command::new("nm")
        .args(["-gU"])
        .arg(&dylib)
        .output()
    else {
        eprintln!("skipped: no nm");
        return;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let exported: BTreeSet<&str> = (text.lines())
        .filter_map(|l| l.split_whitespace().last())
        .collect();
    for name in listed() {
        assert!(
            exported.contains(format!("_{name}").as_str()),
            "{} does not export {name}",
            dylib.display()
        );
    }
}
