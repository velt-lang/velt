//! The prelude modules loaded on use ([`crate::on_use`]) over a test's own std root.

use std::fs;
use std::path::Path;

use velt_common::SourceMap;

use crate::{load_more, load_program, LoadOptions, Loaded};

/// A std root whose prelude is `core` (always loaded) and the on-use modules `wide` (an `extend`
/// member), `clock` (an export) and `late` (named only by `clock`), with `files` besides.
fn std_root(files: &[(&str, &str)]) -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let mut all = vec![
        ("prelude/index.velt", "import \"./core\";\n"),
        (
            "prelude/on_use.velt",
            "// On use.\nimport \"./wide\";\nimport \"./clock\";\nimport \"./late\";\n",
        ),
        (
            "prelude/core.velt",
            "export function core(): i64 { return 0; }\n",
        ),
        (
            "prelude/wide.velt",
            "extend i64 {\n  widened(): i64 { return this; }\n}\n",
        ),
        (
            "prelude/clock.velt",
            "export function tick(): i64 { return lateOne(); }\n",
        ),
        (
            "prelude/late.velt",
            "export function lateOne(): i64 { return 1; }\n",
        ),
    ];
    all.extend_from_slice(files);
    for (rel, src) in all {
        let p = tmp.path().join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, src).unwrap();
    }
    tmp
}

fn load(std: &Path, src: &str, demand_std: bool, whole_prelude: bool) -> (Loaded, SourceMap) {
    let opts = LoadOptions {
        std_root: Some(std.to_path_buf()),
        root_source: Some(src.to_string()),
        demand_std,
        whole_prelude,
        refuse_out_of_rule: true,
        ..Default::default()
    };
    let (mut sm, mut diags) = (SourceMap::default(), vec![]);
    let loaded = load_program(&mut sm, &std.join("main.velt"), opts, &mut diags).unwrap();
    assert!(diags.is_empty(), "{diags:?}");
    (loaded, sm)
}

fn prelude(l: &Loaded) -> Vec<&str> {
    (l.modules.iter())
        .filter_map(|m| m.path.strip_prefix("std/prelude/"))
        .collect()
}

#[test]
fn a_module_loads_once_code_names_what_it_adds() {
    let tmp = std_root(&[]);
    // Named only in a comment and in a string's text: not loaded.
    let (l, _) = load(
        tmp.path(),
        "// widened, tick\nfunction main() { const s = \"widened tick\"; }\n",
        true,
        false,
    );
    assert_eq!(prelude(&l), ["core"]);
    assert!(l.state.on_use_pending());
    // An `extend` member, and an export; `late` follows from `clock`'s code.
    let (l, _) = load(
        tmp.path(),
        "function main() { const n: i64 = 1; n.widened(); }\n",
        true,
        false,
    );
    assert_eq!(prelude(&l), ["core", "wide"]);
    let (l, _) = load(tmp.path(), "function main() { tick(); }\n", true, false);
    assert_eq!(prelude(&l), ["core", "clock", "late"]);
    assert!(l.state.on_use_pending());
    // The whole prelude: every module, the ones named first, the rest in list order.
    let (l, _) = load(tmp.path(), "function main() { tick(); }\n", true, true);
    assert_eq!(prelude(&l), ["core", "clock", "late", "wide"]);
    assert!(!l.state.on_use_pending());
    // std up front loads them on use still: a build has the same modules either way.
    let (l, _) = load(tmp.path(), "function main() { tick(); }\n", false, false);
    assert_eq!(prelude(&l), ["core", "clock", "late"]);
}

/// A std module served during the check is scanned too: an on-use module it names is served
/// with it, and refused, since it extends a type of another module (the check starts again
/// with the demanded module loaded up front, which loads the on-use module up front too).
#[test]
fn a_module_served_during_the_check_loads_what_it_names() {
    let tmp = std_root(&[(
        "lang/hooks/uses_wide.velt",
        "export function w(n: i64): i64 { return n.widened(); }\n",
    )]);
    let (mut l, mut sm) = load(tmp.path(), "function main() {}\n", true, false);
    assert_eq!(prelude(&l), ["core"]);
    let opts = LoadOptions {
        std_root: Some(tmp.path().to_path_buf()),
        demand_std: true,
        refuse_out_of_rule: true,
        ..Default::default()
    };
    let mut diags = vec![];
    let demanded = ["std/lang/hooks/uses_wide".to_string()];
    let batch = load_more(
        &mut sm,
        &mut l.state,
        &l.modules,
        &demanded,
        &opts,
        &mut diags,
    );
    let served: Vec<&str> = batch.modules.iter().map(|m| m.path.as_str()).collect();
    assert_eq!(served, ["std/lang/hooks/uses_wide", "std/prelude/wide"]);
    assert!(
        batch.refused.iter().any(|r| r.contains("std/prelude/wide")),
        "{:?}",
        batch.refused
    );
    // Up front, as the check again loads it: both, with no refusal.
    let opts = LoadOptions {
        std_root: Some(tmp.path().to_path_buf()),
        root_source: Some("function main() {}\n".into()),
        demand_std: true,
        preload: &demanded,
        refuse_out_of_rule: true,
        ..Default::default()
    };
    let (mut sm, mut diags) = (SourceMap::default(), vec![]);
    let l = load_program(&mut sm, &tmp.path().join("main.velt"), opts, &mut diags).unwrap();
    assert!(diags.is_empty(), "{diags:?}");
    assert_eq!(prelude(&l), ["core", "wide"]);
}
