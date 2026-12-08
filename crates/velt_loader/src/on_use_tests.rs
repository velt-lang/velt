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

/// An on-use module a std module imports by its `velt/prelude/…` path (as `velt/time` re-exports
/// `velt/prelude/timers`) is loaded once: the import loads it, and the scan, which then finds
/// its words in the importer's code, does not add it again (sema would see each export twice).
/// It leaves the pending ones too: its own code names its words.
#[test]
fn a_module_an_import_loaded_is_not_loaded_again() {
    let tmp = std_root(&[
        (
            "time/index.velt",
            "export { tick } from \"velt/prelude/clock\";\n",
        ),
        (
            "other/index.velt",
            "import \"velt/prelude/wide\";\nexport const one: i64 = 1;\n",
        ),
    ]);
    let src = "import { tick as t } from \"velt/time\";\nfunction main() { t(); }\n";
    for whole in [false, true] {
        let (l, _) = load(tmp.path(), src, true, whole);
        let mut got = prelude(&l);
        got.sort();
        let want: &[&str] = if whole {
            &["clock", "core", "late", "wide"]
        } else {
            &["clock", "core", "late"]
        };
        assert_eq!(got, want, "whole prelude: {whole}");
        let pending: &[&str] = if whole { &[] } else { &["wide"] };
        assert_eq!(pending_of(&l), pending, "whole prelude: {whole}");
    }
    // Imported and named only by its own code: not pending either.
    let (l, _) = load(
        tmp.path(),
        "import { one } from \"velt/other\";\nfunction main() { one; }\n",
        true,
        false,
    );
    assert_eq!(prelude(&l), ["core", "wide"]);
    assert_eq!(pending_of(&l), ["clock", "late"]);
}

/// The scan's words are the source's runs of identifier characters: `$` and `_` are in one, a
/// character past ASCII ends one, as the lexer reads identifiers.
#[test]
fn the_scan_reads_whole_identifiers() {
    let src = "a.rotateLeft($x_1)+tick2; é tick //tick\n";
    let got: Vec<&str> = crate::on_use::identifiers(src).collect();
    assert_eq!(got, ["a", "rotateLeft", "$x_1", "tick2", "tick", "tick"]);
    // A word named only inside a longer one, or past a character outside ASCII, is not the word.
    let tmp = std_root(&[]);
    let (l, _) = load(
        tmp.path(),
        "function main() { const ticker = 1; const ttick = 2; const s = \"é\"; }\n",
        true,
        false,
    );
    assert_eq!(prelude(&l), ["core"]);
}

/// The on-use modules still pending after load `l`.
fn pending_of(l: &Loaded) -> Vec<&str> {
    (l.state.on_use.iter())
        .filter_map(|o| o.file.file_stem()?.to_str())
        .collect()
}

/// `std/prelude/on_use.velt` with the list of words: `clock` listed by its own source's hash with
/// the word `tock` (not what it adds), `wide` by another source's hash with `zzz`.
fn with_list() -> tempfile::TempDir {
    let clock = "export function tick(): i64 { return lateOne(); }\n";
    let list = crate::on_use::render_listed(&[
        ("clock.velt".into(), clock.into(), vec!["tock".into()]),
        (
            "wide.velt".into(),
            "an older wide".into(),
            vec!["zzz".into()],
        ),
    ]);
    let on_use =
        format!("// On use.\nimport \"./wide\";\nimport \"./clock\";\nimport \"./late\";\n{list}");
    let tmp = std_root(&[]);
    fs::write(tmp.path().join("prelude/on_use.velt"), on_use).unwrap();
    tmp
}

/// A module's words are taken from the list while its source hashes as listed (no parse of it),
/// and read off its parse when it does not: an edited std never loads by stale words.
#[test]
fn a_module_s_words_come_from_the_list_while_its_source_is_the_listed_one() {
    let tmp = with_list();
    let named = |src: &str| {
        let (l, _) = load(tmp.path(), src, true, false);
        prelude(&l)
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        named("function main() { tock(); }\n"),
        ["core", "clock", "late"],
        "the listed word"
    );
    assert_eq!(
        named("function main() { tick(); }\n"),
        ["core"],
        "not a word listed"
    );
    assert_eq!(
        named("function main() { const n: i64 = 1; n.widened(); }\n"),
        ["core", "wide"],
        "a stale line: the parse's words"
    );
    assert_eq!(
        named("function main() { zzz(); }\n"),
        ["core"],
        "nor its stale words"
    );
}

/// The list in std's `std/prelude/on_use.velt` is that of its modules as they are:
/// `VELT_BLESS=1` rewrites it.
#[test]
fn std_s_list_of_words_is_current() {
    let std = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std");
    let path = std.join(velt_common::std_modules::PRELUDE_ON_USE);
    let src = fs::read_to_string(&path).unwrap();
    let parser = crate::std_ast::StdParser::new(None);
    let mut modules = vec![];
    for m in velt_common::std_modules::prelude_order(&src).unwrap() {
        let file = format!("{}.velt", m.trim_start_matches("./"));
        let module_src = fs::read_to_string(std.join("prelude").join(&file)).unwrap();
        let module = parser
            .parse(crate::std_ast::NO_FILE, &module_src, false, true)
            .0;
        modules.push((file, module_src, crate::on_use::words_of(&module)));
    }
    let list = crate::on_use::render_listed(&modules);
    let kept: String = (src.lines())
        .filter(|l| !l.starts_with("// words "))
        .map(|l| format!("{l}\n"))
        .collect();
    let want = format!("{kept}{list}");
    if src == want {
        return;
    }
    if std::env::var_os("VELT_BLESS").is_some() {
        fs::write(&path, want).unwrap();
        return;
    }
    panic!(
        "the list of words in {} is stale: `VELT_BLESS=1 cargo test -p velt_loader on_use` \
         rewrites it",
        path.display()
    );
}

/// With the build cache, a std file's words found in code are kept: a second load finds the same
/// modules, and a std file edited since is scanned again (`clock` no longer names `late`).
#[test]
fn a_std_file_s_words_are_kept_by_its_contents() {
    let tmp = std_root(&[]);
    let cache_dir = tempfile::tempdir().unwrap();
    let cache = velt_build_cache::Cache::new(cache_dir.path(), u64::MAX);
    let named = |src: &str| {
        let opts = LoadOptions {
            std_root: Some(tmp.path().to_path_buf()),
            root_source: Some(src.to_string()),
            demand_std: true,
            refuse_out_of_rule: true,
            std_ast_cache: Some(crate::StdAstCache {
                cache: &cache,
                compiler: velt_build_cache::Key([7; 32]),
            }),
            ..Default::default()
        };
        let (mut sm, mut diags) = (SourceMap::default(), vec![]);
        let main = tmp.path().join("main.velt");
        let l = load_program(&mut sm, &main, opts, &mut diags).unwrap();
        assert!(diags.is_empty(), "{diags:?}");
        prelude(&l)
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>()
    };
    let tick = "function main() { tick(); }\n";
    let scanned = || crate::on_use::SCANNED.with(|n| n.replace(0));
    assert_eq!(named(tick), ["core", "clock", "late"]);
    assert!(scanned() > 1);
    assert_eq!(named(tick), ["core", "clock", "late"], "from the cache");
    assert_eq!(scanned(), 1, "only the program's module scanned");
    // The program's own code is scanned every time.
    assert_eq!(named("function main() { lateOne(); }\n"), ["core", "late"]);
    fs::write(
        tmp.path().join("prelude/clock.velt"),
        "export function tick(): i64 { return 2; }\n",
    )
    .unwrap();
    assert_eq!(
        named(tick),
        ["core", "clock"],
        "the edited file scanned again"
    );
}

/// The prelude modules a load of `src` over `std` loads with no build cache, and how many sources
/// it scanned for their words.
fn loaded_without_cache(std: &Path, src: &str) -> (Vec<String>, usize) {
    crate::on_use::SCANNED.with(|n| n.set(0));
    let (l, _) = load(std, src, true, false);
    let names = prelude(&l).iter().map(|s| s.to_string()).collect();
    (names, crate::on_use::SCANNED.with(|n| n.replace(0)))
}

/// With std's list of the words each file names (`on_use_named.rs`), a build with no cache scans
/// only the program's own modules, and loads what it loads without the list.
#[test]
fn a_std_file_s_listed_words_spare_its_scan() {
    let tmp = std_root(&[(
        "lang/hooks/uses_wide.velt",
        "export function w(n: i64): i64 { return n.widened(); }\n",
    )]);
    let tick = "function main() { tick(); }\n";
    let (without, scans) = loaded_without_cache(tmp.path(), tick);
    assert_eq!(without, ["core", "clock", "late"]);
    assert!(scans > 1, "{scans}");
    let r = crate::on_use_named::refresh(tmp.path(), true).unwrap();
    assert!(r.written && r.stale == r.files, "{r:?}");
    assert_eq!(
        crate::on_use_named::refresh(tmp.path(), true).unwrap(),
        crate::on_use_named::Refresh {
            files: r.files,
            stale: 0,
            written: false
        }
    );
    assert_eq!(loaded_without_cache(tmp.path(), tick), (without, 1));
}

/// Nothing depends on the list being current: an entry of a file edited since, a file the list
/// lacks, and a list made for other on-use words are scanned as without it.
#[test]
fn a_stale_or_missing_entry_of_std_s_list_is_scanned() {
    let tmp = std_root(&[]);
    let list = tmp.path().join(crate::on_use_named::NAMED_LIST);
    let tick = "function main() { tick(); }\n";
    crate::on_use_named::refresh(tmp.path(), true).unwrap();
    // `clock` edited since the list: it no longer names `late`.
    let clock = tmp.path().join("prelude/clock.velt");
    fs::write(&clock, "export function tick(): i64 { return 2; }\n").unwrap();
    let (names, scans) = loaded_without_cache(tmp.path(), tick);
    assert_eq!(names, ["core", "clock"]);
    assert_eq!(scans, 2, "the program and the edited file");
    // `clock` names `late` again, and the list has no line for it.
    fs::write(
        &clock,
        "export function tick(): i64 { return lateOne(); }\n",
    )
    .unwrap();
    let text = fs::read_to_string(&list).unwrap();
    let without_clock: String = (text.lines())
        .filter(|l| !l.starts_with("prelude/clock.velt "))
        .map(|l| format!("{l}\n"))
        .collect();
    assert_ne!(text, without_clock);
    fs::write(&list, &without_clock).unwrap();
    let (names, scans) = loaded_without_cache(tmp.path(), tick);
    assert_eq!(names, ["core", "clock", "late"]);
    assert_eq!(scans, 2, "the program and the file the list lacks");
    // A list made for other words: every file is scanned.
    crate::on_use_named::refresh(tmp.path(), true).unwrap();
    let text = fs::read_to_string(&list).unwrap();
    let other: String = (text.lines())
        .map(|l| match l.strip_prefix("words ") {
            Some(_) => "words 00\n".to_string(),
            None => format!("{l}\n"),
        })
        .collect();
    fs::write(&list, other).unwrap();
    let (names, scans) = loaded_without_cache(tmp.path(), tick);
    assert_eq!(names, ["core", "clock", "late"]);
    assert!(scans > 2, "{scans}");
}
