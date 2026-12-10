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

#[cfg(target_os = "macos")]
#[test]
fn the_dylib_exports_every_listed_function() {
    // target/<profile>/deps/<this test> → target/<profile>/libvelt_rt_shared.dylib
    let exe = std::env::current_exe().unwrap();
    let dylib = (exe.parent().and_then(|deps| deps.parent()))
        .unwrap()
        .join("libvelt_rt_shared.dylib");
    assert!(dylib.is_file(), "{} not built", dylib.display());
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
