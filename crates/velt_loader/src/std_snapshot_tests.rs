//! std's snapshot ([`super`]) over a test's own std root and build cache.

use std::path::Path;
use std::time::{Duration, SystemTime};

use velt_build_cache::{Cache, Key};
use velt_common::SourceMap;

use crate::{load_program, LoadOptions, Loaded, StdAstCache};

pub(super) const A: &str = "export function core(): i64 { return 1; }\n";
/// `A` edited without changing its length.
pub(super) const B: &str = "export function core(): i64 { return 2; }\n";

/// A std root whose prelude is `core.velt` (`src`), with a global module no program names,
/// its files' times a minute back.
pub(super) fn std_root(src: &str) -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let prelude = tmp.path().join("prelude");
    std::fs::create_dir_all(&prelude).unwrap();
    std::fs::write(prelude.join("index.velt"), "import \"./core\";\n").unwrap();
    write_back(&prelude.join("core.velt"), src, 60);
    std::fs::create_dir_all(prelude.join("global")).unwrap();
    let global = "export { Unused } from \"velt/unused\";\n";
    write_back(&prelude.join("global/unused.velt"), global, 60);
    tmp
}

/// Write `src` to `path` with a modification time `secs` seconds back (settled).
pub(super) fn write_back(path: &Path, src: &str, secs: u64) {
    std::fs::write(path, src).unwrap();
    let f = std::fs::File::options().write(true).open(path).unwrap();
    f.set_modified(SystemTime::now() - Duration::from_secs(secs))
        .unwrap();
}

/// Load an empty program over std root `std` with the build cache at `cache` (a cache of its own,
/// as another process has) and compiler `compiler`: the load, its source map, and how many std
/// files the snapshot served.
fn load(std: &Path, cache: &Path, compiler: u8) -> (Loaded, SourceMap, u32) {
    load_as(std, cache, compiler, compiler)
}

thread_local! {
    /// How many toolchain entries the last [`load_as`] on this thread compared with the files'
    /// bytes.
    static BY_BYTES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// [`BY_BYTES`].
fn by_bytes() -> u32 {
    BY_BYTES.with(|n| n.get())
}

/// [`load`] by a compiler of version `version` ([`StdAstCache::version`]).
fn load_as(std: &Path, cache: &Path, compiler: u8, version: u8) -> (Loaded, SourceMap, u32) {
    load_with(std, cache, compiler, version, false)
}

/// [`load_as`], std's function bodies all parsed whole when `full` (`full_std_bodies`).
fn load_with(
    std: &Path,
    cache: &Path,
    compiler: u8,
    version: u8,
    full: bool,
) -> (Loaded, SourceMap, u32) {
    let cache = Cache::new(cache, u64::MAX);
    let opts = LoadOptions {
        std_root: Some(std.to_path_buf()),
        root_source: Some("function main() { core(); }\n".into()),
        std_ast_cache: Some(StdAstCache {
            cache: &cache,
            compiler: Key([compiler; 32]),
            version: Key([version; 32]),
        }),
        full_std_bodies: full,
        ..Default::default()
    };
    let (mut sm, mut diags) = (SourceMap::default(), vec![]);
    let mut loaded = load_program(&mut sm, &std.join("main.velt"), opts, &mut diags).unwrap();
    assert!(diags.is_empty(), "{diags:?}");
    let hits = loaded.state.snapshot.as_ref().map_or(0, |s| s.hits.get());
    let compared = (loaded.state.snapshot.as_ref()).map_or(0, |s| s.by_bytes.get());
    BY_BYTES.with(|n| n.set(compared));
    // Written when dropped, as at the end of a build.
    drop(loaded.state.snapshot.take());
    (loaded, sm, hits)
}

/// The prelude module `core`'s source and parse, as a fresh parse of that source gives it.
fn core(l: &Loaded, sm: &SourceMap) -> (String, String) {
    let m = (l.modules.iter())
        .find(|m| m.path == "std/prelude/core")
        .expect("core loaded");
    let src = sm.get(m.file).src.to_string();
    let fresh = velt_syntax::parse_file(m.file, &src).0;
    let got = velt_syntax::dump(&whole(m));
    assert_eq!(got, velt_syntax::dump(&fresh));
    (src, got)
}

/// `m`'s AST with the function bodies the load kept encoded (`velt_sema::lazy_bodies`) put back:
/// what the check reads of it.
pub(super) fn whole(m: &velt_sema::SourceModule) -> velt_syntax::ast::Module {
    let mut ast = (*m.ast).clone();
    for item in &mut ast.items {
        if let velt_syntax::ast::ItemKind::Function(f) = &mut item.kind {
            if let Some(kept) = m.lazy_bodies.at(f.body.span.lo) {
                f.body = velt_syntax::ast::Block::clone(&kept.block(m.file)).into();
            }
        }
    }
    ast
}

#[test]
fn a_later_load_reads_std_from_the_snapshot() {
    let (std, cache) = (std_root(A), tempfile::tempdir().unwrap());
    let (l, sm, hits) = load(std.path(), cache.path(), 1);
    assert_eq!(hits, 0);
    let (cold, _) = core(&l, &sm);
    let (l, sm, hits) = load(std.path(), cache.path(), 1);
    assert_eq!(hits, 2, "core and the global module from the snapshot");
    assert_eq!(core(&l, &sm).0, cold);
    assert_eq!(cold, A);
}

/// The function bodies a check decodes only when it reaches them are apart in the snapshot: a
/// load from it hands on the ones a parse keeps, as it keeps them, or puts them back for a load
/// that wants whole bodies.
#[test]
fn the_snapshot_keeps_the_bodies_a_check_decodes_on_demand_apart() {
    let src = "export function core(): i64 { return 1; }\n\
               export function later() { return 2; }\n\
               export function text(n: i64): string { return `${n + 1}`; }\n";
    let (std, cache) = (std_root(src), tempfile::tempdir().unwrap());
    let at = |full: bool, served: u32| {
        let (l, sm, hits) = load_with(std.path(), cache.path(), 1, 1, full);
        assert_eq!(hits, served);
        core(&l, &sm);
        let m = l.modules.iter().find(|m| m.path == "std/prelude/core");
        let m = m.expect("core loaded");
        (velt_syntax::dump(&m.ast), m.lazy_bodies.len())
    };
    let parsed = at(false, 0);
    assert_eq!(parsed.1, 2, "`later` has no written result type");
    assert_eq!(at(false, 2), parsed);
    let whole = at(true, 2);
    assert_eq!(whole.1, 0);
    assert_ne!(whole.0, parsed.0);
}

/// An edited std file is read again, with its time changed whether or not its size did, and its
/// new contents stored once its time is settled; an edit just made is read but not stored.
#[test]
fn an_edited_std_file_is_read_again() {
    let (std, cache) = (std_root(A), tempfile::tempdir().unwrap());
    let file = std.path().join("prelude/core.velt");
    load(std.path(), cache.path(), 1);
    write_back(&file, B, 30);
    // The global module still served, core read again.
    let (l, sm, hits) = load(std.path(), cache.path(), 1);
    assert_eq!(hits, 1);
    assert_eq!(core(&l, &sm).0, B);
    let (l, sm, hits) = load(std.path(), cache.path(), 1);
    assert_eq!((hits, core(&l, &sm).0.as_str()), (2, B));
    // Edited now: its time is not settled.
    std::fs::write(&file, A).unwrap();
    for _ in 0..2 {
        let (l, sm, hits) = load(std.path(), cache.path(), 1);
        assert_eq!((hits, core(&l, &sm).0.as_str()), (1, A));
    }
}

#[test]
fn another_compiler_or_a_damaged_snapshot_reads_the_disk() {
    let (std, cache) = (std_root(A), tempfile::tempdir().unwrap());
    load(std.path(), cache.path(), 1);
    // Another compiler: nothing served, and its own snapshot written over it.
    let (l, sm, hits) = load(std.path(), cache.path(), 2);
    assert_eq!((hits, core(&l, &sm).0.as_str()), (0, A));
    assert_eq!(load(std.path(), cache.path(), 2).2, 2);
    // Every byte of the file damaged in turn: never a wrong source, and the next load stores it
    // again.
    let own = Cache::new(cache.path(), u64::MAX).own_dir(super::KIND);
    let snap = std::fs::read_dir(&own)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| !p.file_name().unwrap().to_string_lossy().starts_with('.'))
        .expect("a snapshot");
    let good = std::fs::read(&snap).unwrap();
    for at in (0..good.len()).step_by(7) {
        let mut bad = good.clone();
        bad[at] ^= 0x5a;
        std::fs::write(&snap, &bad).unwrap();
        let (l, sm, _) = load(std.path(), cache.path(), 2);
        assert_eq!(core(&l, &sm).0, A, "byte {at}");
        assert_eq!(
            load(std.path(), cache.path(), 2).2,
            2,
            "byte {at}: stored again"
        );
    }
}

/// A file the snapshot serves counts as read for the build stamp, as a read of the disk would.
#[test]
fn a_served_file_is_noted_as_read() {
    let (std, cache) = (std_root(A), tempfile::tempdir().unwrap());
    load(std.path(), cache.path(), 1);
    let ((_, _, hits), seen) = vpm::probe::record(|| load(std.path(), cache.path(), 1));
    assert_eq!(hits, 2);
    let file = vpm::relpath::absolute(&std.path().join("prelude/core.velt"));
    let read = seen.read.get(file.as_os_str()).expect("noted");
    assert_eq!(read.hash, vpm::probe::content_hash(A.as_bytes()));
    assert_eq!(read.stat, vpm::probe::stat(&file));
}

/// The version a toolchain's snapshot is written for in these tests.
const VERSION: u8 = 9;

/// An installed toolchain's layout: `<prefix>/std` as [`std_root`] makes it (its files' times
/// `secs` back), and `<prefix>/lib/std-snapshot` written from it for [`VERSION`].
fn installed(src: &str, secs: u64) -> (tempfile::TempDir, std::path::PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let std = tmp.path().join("std");
    let prelude = std.join("prelude");
    std::fs::create_dir_all(prelude.join("global")).unwrap();
    write_back(&prelude.join("index.velt"), "import \"./core\";\n", secs);
    write_back(&prelude.join("core.velt"), src, secs);
    let global = "export { Unused } from \"velt/unused\";\n";
    write_back(&prelude.join("global/unused.velt"), global, secs);
    write_back(&prelude.join("core.test.velt"), "not velt at all {", secs);
    let out = tmp.path().join("lib/std-snapshot");
    let written = super::write_shipped(&std, Key([VERSION; 32]), &out).unwrap();
    assert_eq!(written, 3, "the test file left out");
    (tmp, std)
}

/// Stubs may use an installed entry only after a fresh hash has matched. Just
/// reading the key doesn't put files that have no stubs into the local index.
#[test]
fn the_unit_key_can_confirm_a_shipped_stub() {
    let (tmp, std) = installed(A, 60);
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::new(dir.path(), u64::MAX);
    let ast = StdAstCache {
        cache: &cache,
        compiler: Key([1; 32]),
        version: Key([VERSION; 32]),
    };
    let snapshot = super::StdSnapshot::open(ast, &std).unwrap();
    let path = std.join("prelude/core.velt");
    let stat = vpm::probe::stat(&path).unwrap();
    let hash = vpm::probe::content_hash(A.as_bytes());
    let keys = crate::paths::FileKeys::default();
    let defer = |listed| snapshot.deferred_unparsed(&path, listed, &keys);
    assert!(defer(Some(stat)).is_none());
    snapshot.hashed(&path, stat, &vpm::probe::content_hash(B.as_bytes()));
    assert!(defer(Some(stat)).is_none());
    snapshot.hashed(&path, stat, &hash);
    assert!(snapshot.confirmed.borrow().is_empty());
    assert!(snapshot.served_hash(&path).is_none());
    assert!(defer(Some((stat.0, stat.1 + 1))).is_none());
    super::index::READS.with(|n| n.set(0));
    let (read, seen) = vpm::probe::record(|| defer(None).unwrap());
    assert_eq!(super::index::READS.with(|n| n.get()), 0);
    assert_eq!(snapshot.served_hash(&path), Some(hash.clone()));
    let file = vpm::relpath::absolute(&path);
    assert_eq!(seen.read[file.as_os_str()].hash, hash);
    assert_eq!(read().as_deref(), Ok(A));
    // No snapshot bytes needed on this first use, even after damage.
    let snap = tmp.path().join("lib/std-snapshot/std.snapshot");
    std::fs::write(&snap, b"cut").unwrap();
    assert_eq!(read().as_deref(), Ok(A));
    // An edit between confirmation and use, even with its size and time put back.
    let time = std::fs::metadata(&path).unwrap().modified().unwrap();
    write_back(&path, B, 30);
    assert!(defer(None).is_none());
    assert_eq!(read().unwrap_err(), super::deferred::CHANGED);
    let f = std::fs::File::options().write(true).open(&path).unwrap();
    f.set_modified(time).unwrap();
    assert_eq!(read().unwrap_err(), super::deferred::CHANGED);
}

/// A first load over an installed std takes its files from the toolchain's snapshot, by their
/// contents (the times differ from the packaged ones), and the cache's snapshot keeps them as
/// entries that point into the toolchain's (no copy of a source), so a later load serves them
/// by size and time without reading a file; without the toolchain's snapshot it reads the disk.
#[test]
fn a_toolchain_s_snapshot_serves_a_first_load() {
    let (tmp, std) = installed(A, 60);
    let cache = tempfile::tempdir().unwrap();
    let (l, sm, hits) = load_as(&std, cache.path(), 1, VERSION);
    assert_eq!(
        (hits, by_bytes()),
        (2, 2),
        "core and the global module from the toolchain's snapshot"
    );
    assert_eq!(core(&l, &sm).0, A);
    let own = only_file(&Cache::new(cache.path(), u64::MAX).own_dir("std-snapshot"));
    let own = std::fs::read(own).unwrap();
    assert!(
        !own.windows(A.len()).any(|w| w == A.as_bytes()),
        "the cache's snapshot copied a source"
    );
    let (l, sm, hits) = load_as(&std, cache.path(), 1, VERSION);
    assert_eq!(
        (hits, by_bytes(), core(&l, &sm).0.as_str()),
        (2, 0, A),
        "from the cache's own, by size and time"
    );
    std::fs::remove_file(tmp.path().join("lib/std-snapshot/std.snapshot")).unwrap();
    let (l, sm, hits) = load_as(&std, cache.path(), 1, VERSION);
    assert_eq!((hits, core(&l, &sm).0.as_str()), (0, A), "from disk");
}

/// The cache's entries that point into a toolchain snapshot are served from that one only: a
/// toolchain snapshot written again (another layout: its offsets moved) is taken by contents,
/// as at a first load, and the cache's entries then point into it.
#[test]
fn a_rewritten_toolchain_snapshot_is_used_by_its_own_entries() {
    let (tmp, std) = installed(A, 60);
    let cache = tempfile::tempdir().unwrap();
    assert_eq!(load_as(&std, cache.path(), 1, VERSION).2, 2);
    // A file that sorts first moves every other entry's offset.
    write_back(&std.join("aaa.velt"), "export const X = 1;\n", 60);
    let out = tmp.path().join("lib/std-snapshot");
    super::write_shipped(&std, Key([VERSION; 32]), &out).unwrap();
    let (l, sm, hits) = load_as(&std, cache.path(), 1, VERSION);
    assert_eq!(
        (hits, by_bytes(), core(&l, &sm).0.as_str()),
        (2, 2, A),
        "by contents from the rewritten one"
    );
    let (_, _, hits) = load_as(&std, cache.path(), 1, VERSION);
    assert_eq!((hits, by_bytes()), (2, 0), "then by size and time");
}

/// The one file in `dir`.
fn only_file(dir: &Path) -> std::path::PathBuf {
    let files: Vec<_> = (std::fs::read_dir(dir).unwrap().flatten())
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect();
    assert_eq!(files.len(), 1, "{files:?}");
    files.into_iter().next().unwrap()
}

/// A file edited since packaging (its size kept), or a toolchain snapshot of another version:
/// read from disk.
#[test]
fn an_edited_installed_file_or_another_version_reads_the_disk() {
    let (_tmp, std) = installed(A, 60);
    write_back(&std.join("prelude/core.velt"), B, 60);
    let (l, sm, hits) = load_as(&std, tempfile::tempdir().unwrap().path(), 1, VERSION);
    assert_eq!(
        (hits, core(&l, &sm).0.as_str()),
        (1, B),
        "only the global module"
    );
    let (l, sm, hits) = load_as(&std, tempfile::tempdir().unwrap().path(), 1, VERSION + 1);
    assert_eq!((hits, core(&l, &sm).0.as_str()), (0, B));
}

/// The snapshot is written once, when the load's state is dropped (the build is done loading),
/// with what the load and each `load_more` of the check read: not rewritten after each of them.
#[test]
fn the_snapshot_is_written_once_with_what_every_load_read() {
    let std = std_root(A);
    std::fs::create_dir_all(std.path().join("lang/hooks")).unwrap();
    write_back(
        &std.path().join("lang/hooks/extra.velt"),
        "export function extra(): i64 { return 3; }\n",
        60,
    );
    let cache_dir = tempfile::tempdir().unwrap();
    let cache = Cache::new(cache_dir.path(), u64::MAX);
    let snapshots = || {
        std::fs::read_dir(cache.own_dir("std-snapshot"))
            .map_or(0, |d| d.flatten().filter(|e| e.path().is_file()).count())
    };
    let run = |hits_before_more: u32| -> u32 {
        let opts = || LoadOptions {
            std_root: Some(std.path().to_path_buf()),
            root_source: Some("function main() { core(); }\n".into()),
            std_ast_cache: Some(StdAstCache {
                cache: &cache,
                compiler: Key([1; 32]),
                version: Key([1; 32]),
            }),
            demand_std: true,
            ..Default::default()
        };
        let (mut sm, mut diags) = (SourceMap::default(), vec![]);
        let mut l =
            load_program(&mut sm, &std.path().join("main.velt"), opts(), &mut diags).unwrap();
        let hits = l.state.snapshot.as_ref().map_or(0, |s| s.hits.get());
        assert_eq!(hits, hits_before_more);
        let demanded = ["std/lang/hooks/extra".to_string()];
        let batch = crate::load_more(
            &mut sm,
            &mut l.state,
            &l.modules,
            &demanded,
            &opts(),
            &mut diags,
        );
        assert_eq!(batch.modules.len(), 1, "{diags:?}");
        let hits = l.state.snapshot.as_ref().map_or(0, |s| s.hits.get());
        assert_eq!(
            snapshots(),
            usize::from(hits_before_more > 0),
            "not written before the drop"
        );
        drop(l);
        assert_eq!(snapshots(), 1);
        hits
    };
    assert_eq!(run(0), 0);
    // The next build's loads find all three files: core, the global module and the demanded one.
    assert_eq!(run(2), 3);
}

/// Files installed just now are served from the toolchain's snapshot, but the cache's keeps
/// them only once their times are settled (as it keeps files read from disk).
#[test]
fn files_installed_just_now_are_not_kept_yet() {
    let (tmp, std) = installed(A, 0);
    let cache = tempfile::tempdir().unwrap();
    assert_eq!(load_as(&std, cache.path(), 1, VERSION).2, 2);
    std::fs::remove_file(tmp.path().join("lib/std-snapshot/std.snapshot")).unwrap();
    assert_eq!(load_as(&std, cache.path(), 1, VERSION).2, 0);
}

/// A load marks the cache's snapshot used: else a collection takes the one in daily use, written once
/// long ago, for the oldest.
#[test]
fn a_load_marks_its_snapshot_used() {
    let (_tmp, std) = installed(A, 60);
    let cache = tempfile::tempdir().unwrap();
    load_as(&std, cache.path(), 1, VERSION);
    let own = only_file(&Cache::new(cache.path(), u64::MAX).own_dir(super::KIND));
    let week_ago = SystemTime::now() - Duration::from_secs(7 * 24 * 3600);
    let file = std::fs::File::options().write(true).open(&own).unwrap();
    file.set_modified(week_ago).unwrap();
    drop(file);
    load_as(&std, cache.path(), 1, VERSION);
    let used = std::fs::metadata(&own).unwrap().modified().unwrap();
    assert!(used > week_ago);
}

/// Whether a file's time is settled is decided when the load reads the file, not when the snapshot
/// is written at the build's end: a time that settles in between says nothing of a write in the
/// same tick after the read. Nothing of such a file is kept, nor its time noted for the stamp.
#[test]
fn a_time_is_settled_when_the_file_is_read() {
    let (_tmp, std) = installed(A, 60);
    let cache_dir = tempfile::tempdir().unwrap();
    let cache = Cache::new(cache_dir.path(), u64::MAX);
    let ast_cache = StdAstCache {
        cache: &cache,
        compiler: Key([1; 32]),
        version: Key([VERSION; 32]),
    };
    let (core, unused) = ("prelude/core.velt", "prelude/global/unused.velt");
    // Not settled now, however long this test takes.
    let later = SystemTime::now() + Duration::from_secs(3600);
    let f = std::fs::File::options().write(true).open(std.join(core));
    f.unwrap().set_modified(later).unwrap();
    let snapshot = super::StdSnapshot::open(ast_cache, &std).unwrap();
    let ((), seen) = vpm::probe::record(|| {
        assert_eq!(snapshot.read(&std.join(core)).as_deref(), Some(A));
        assert!(snapshot.read(&std.join(unused)).is_some());
    });
    let confirmed = |rel: &str| snapshot.confirmed.borrow().contains_key(rel);
    assert!(confirmed(unused), "settled when read");
    assert!(!confirmed(core), "kept though not settled when read");
    let noted = |rel: &str| {
        let abs = vpm::relpath::absolute(&std.join(rel)).into_os_string();
        seen.read[&abs].stat
    };
    assert!(noted(unused).is_some());
    assert_eq!(noted(core), None, "noted with a time that may not change");
    // A file it lacks (here of other contents), read from disk.
    for (rel, age) in [(core, None), (unused, Some(60))] {
        std::fs::write(std.join(rel), B).unwrap();
        let time = age.map_or(later, |s| SystemTime::now() - Duration::from_secs(s));
        let f = std::fs::File::options().write(true).open(std.join(rel));
        f.unwrap().set_modified(time).unwrap();
        assert_eq!(snapshot.read(&std.join(rel)), None);
    }
    let missed = |rel: &str| snapshot.missed.borrow().contains_key(rel);
    assert!(missed(unused), "settled when read");
    assert!(!missed(core), "kept though not settled when read");
}

/// A file the toolchain's snapshot served is kept with whether its key is plain (its real path
/// the root's joined with its own) as the load resolved it: the save resolves no path again.
#[cfg(unix)]
#[test]
fn a_served_file_keeps_its_key_as_the_load_resolved_it() {
    let (tmp, std) = installed(A, 60);
    // The global module through a link to a file outside the std root: not a plain key.
    let global = std.join("prelude/global/unused.velt");
    let src = std::fs::read_to_string(&global).unwrap();
    let elsewhere = tmp.path().join("elsewhere.velt");
    write_back(&elsewhere, &src, 60);
    std::fs::remove_file(&global).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &global).unwrap();
    let cache_dir = tempfile::tempdir().unwrap();
    let cache = Cache::new(cache_dir.path(), u64::MAX);
    let ast_cache = StdAstCache {
        cache: &cache,
        compiler: Key([1; 32]),
        version: Key([VERSION; 32]),
    };
    let opts = LoadOptions {
        std_root: Some(std.clone()),
        root_source: Some("function main() { core(); }\n".into()),
        std_ast_cache: Some(ast_cache),
        ..Default::default()
    };
    let (mut sm, mut diags) = (SourceMap::default(), vec![]);
    let mut loaded = load_program(&mut sm, &std.join("main.velt"), opts, &mut diags).unwrap();
    assert!(diags.is_empty(), "{diags:?}");
    let snapshot = loaded.state.snapshot.take().unwrap();
    assert_eq!(snapshot.hits.get(), 2);
    let before = crate::paths::RESOLVED.with(|n| n.get());
    drop(snapshot);
    assert_eq!(
        crate::paths::RESOLVED.with(|n| n.get()),
        before,
        "the save resolved a path"
    );
    let own = super::StdSnapshot::open(ast_cache, &std).unwrap();
    let plain = |rel: &str| {
        let entry = &own.entries[rel];
        assert!(!entry.shipped, "{rel} is the cache's own");
        entry.plain_key
    };
    assert!(plain("prelude/core.velt"));
    assert!(
        !plain("prelude/global/unused.velt"),
        "reached through a link"
    );
}

/// A path below the std root is read off its bytes: the root as spelled, a separator, then names
/// none `.`, `..` or empty; anything else is not one (read from disk).
#[test]
fn a_path_below_the_std_root_is_read_off_its_bytes() {
    let root = Path::new("/s/std");
    let rel = |p: &str| super::rel_below(root, Path::new(p));
    assert_eq!(rel("/s/std/lang/a.velt").as_deref(), Some("lang/a.velt"));
    assert_eq!(rel("/s/std/a.velt").as_deref(), Some("a.velt"));
    assert_eq!(
        rel("/s/stdx/a.velt"),
        None,
        "another directory sharing the prefix"
    );
    assert_eq!(rel("/s/std"), None);
    assert_eq!(rel("/s/std/"), None);
    assert_eq!(rel("/s/std/lang/../a.velt"), None);
    assert_eq!(rel("/s/std/./a.velt"), None);
    assert_eq!(rel("/s/std/lang//a.velt"), None);
    assert_eq!(rel("/other/a.velt"), None);
    let slash = Path::new("/s/std/");
    assert_eq!(
        super::rel_below(slash, Path::new("/s/std/a.velt")).as_deref(),
        Some("a.velt")
    );
}

/// A load by skeletons ([`LoadOptions::std_skeletons`]) has a served file's skeleton and source,
/// from the cache's snapshot and the toolchain's, and the parse of a file no snapshot has.
#[test]
fn a_load_by_skeletons_takes_them_from_the_snapshot() {
    let src = "export class C { m(): i64 { return 1; } }\n\
               export function core(): i64 { return 1; }\n";
    for shipped in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let std = tmp.path().join("std");
        let made = std_root(src);
        std::fs::rename(made.path(), &std).unwrap();
        let cache = tempfile::tempdir().unwrap();
        let load = || {
            let cache = Cache::new(cache.path(), u64::MAX);
            let opts = LoadOptions {
                std_root: Some(std.clone()),
                root_source: Some("function main() { core(); }\n".into()),
                std_ast_cache: Some(StdAstCache {
                    cache: &cache,
                    compiler: Key([1; 32]),
                    version: Key([1; 32]),
                }),
                std_skeletons: true,
                ..Default::default()
            };
            let (mut sm, mut diags) = (SourceMap::default(), vec![]);
            let mut l = load_program(&mut sm, &std.join("main.velt"), opts, &mut diags).unwrap();
            assert!(diags.is_empty(), "{diags:?}");
            drop(l.state.snapshot.take());
            let core = (l.modules.iter()).find(|m| m.path == "std/prelude/core");
            let core = core.expect("core loaded");
            assert_eq!(sm.get(core.file).text(), src);
            let parse = velt_syntax::parse_file(core.file, src).0;
            let skeleton = crate::std_skeleton::skeleton(&parse);
            let got = whole(core);
            let [got, parse, skeleton] = [&got, &parse, &skeleton].map(velt_syntax::dump);
            assert_ne!(parse, skeleton);
            assert!(got == parse || got == skeleton, "{got}");
            got == skeleton
        };
        if shipped {
            let out = tmp.path().join("lib/std-snapshot");
            super::write_shipped(&std, Key([1; 32]), &out).unwrap();
        } else {
            assert!(!load(), "no snapshot yet: parsed");
        }
        assert!(load(), "the toolchain's or the cache's: {shipped}");
        assert!(load(), "from the cache's own: {shipped}");
    }
}
