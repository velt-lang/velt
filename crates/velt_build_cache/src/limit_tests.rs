//! When the cache is collected, and that the builds sharing it keep it under its limit.

use std::time::Duration;

use super::*;
use crate::collect::GC_EVERY;

#[test]
fn collects_only_when_due() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = Cache::new(tmp.path(), DEFAULT_LIMIT);
    assert_eq!(cache.collect_garbage_if_due(), None, "nothing written");
    cache.put("k", b"a", b"1");
    assert_eq!(
        cache.collect_garbage_if_due(),
        None,
        "a new cache: the clock starts"
    );
    an_hour_later(tmp.path());
    cache.put("k", b"b", b"2");
    assert_eq!(cache.collect_garbage_if_due(), None, "far below the limit");
    a_day_later(tmp.path());
    cache.put("k", b"b2", b"2");
    assert!(cache.collect_garbage_if_due().is_some(), "a day later");
    cache.put("k", b"c", b"3");
    assert_eq!(cache.collect_garbage_if_due(), None, "collected recently");
}

/// A new cache's first build does not scan it, but removes the other layouts' directories; one
/// that outgrows the limit is collected at once.
#[test]
fn a_new_cache_is_not_scanned_but_old_layouts_go() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("v1/cl")).unwrap();
    std::fs::write(tmp.path().join("v1/cl/ab.pack"), b"old").unwrap();
    std::fs::write(tmp.path().join("v1/gc-stamp"), b"").unwrap();
    let cache = Cache::new(tmp.path(), DEFAULT_LIMIT);
    cache.put("k", b"a", b"1");
    assert_eq!(cache.collect_garbage_if_due(), None);
    assert!(!tmp.path().join("v1").exists());
    assert!(tmp.path().join(LAYOUT).join("gc-stamp").exists());
    let small = tempfile::tempdir().unwrap();
    let cache = Cache::new(small.path(), 40);
    cache.put("k", b"a", b"12345678");
    assert!(cache.collect_garbage_if_due().is_some(), "over the limit");
}

/// A large entry of 64 KiB: 17 blocks on disk with its header.
fn block(n: usize) -> Vec<u8> {
    let mut v = vec![7; 64 << 10];
    v[..8].copy_from_slice(&n.to_le_bytes());
    v
}

/// Several builds (each with a view of the cache of its own, as a process has) that each store a
/// small part of the limit don't take the cache past it (#5702): they count together.
#[test]
fn small_builds_together_stay_under_the_limit() {
    let tmp = tempfile::tempdir().unwrap();
    let limit = 4 << 20;
    let mut collected = 0;
    for n in 0..200 {
        let build = Cache::new(tmp.path(), limit);
        build.put("llvm", &n.to_string().into_bytes(), &block(n));
        collected += u32::from(build.collect_garbage_if_due().is_some());
        let used = build.usage().bytes;
        assert!(used <= limit, "{used} bytes after build {n}");
    }
    // Down to three quarters each time, so not at each build past the limit.
    assert!((1..40).contains(&collected), "{collected} collections");
}

/// The same with the builds at once: under the limit once all are done.
#[test]
fn builds_at_once_leave_the_cache_under_its_limit() {
    let tmp = tempfile::tempdir().unwrap();
    let limit = 4 << 20;
    std::thread::scope(|s| {
        for b in 0..8 {
            let root = tmp.path();
            s.spawn(move || {
                for n in 0..12 {
                    let build = Cache::new(root, limit);
                    for e in 0..3 {
                        let id = b * 1000 + n * 10 + e;
                        build.put("llvm", &id.to_string().into_bytes(), &block(id));
                    }
                    build.collect_garbage_if_due();
                }
            });
        }
    });
    let used = Cache::new(tmp.path(), limit).usage().bytes;
    assert!(used <= limit, "{used} bytes of {limit}");
}

thread_local! {
    /// What other builds store while this thread's next collection runs.
    static MEANWHILE: std::cell::Cell<Option<Box<dyn FnOnce()>>> = const { std::cell::Cell::new(None) };
}

/// Called by a collection between what it removes and its look at what is left.
pub(crate) fn others_store() {
    if let Some(store) = MEANWHILE.take() {
        store();
    }
}

/// What another build stores while a collection runs is not what that collection had to leave: the
/// other build then collects, though it stored less than a quarter of the limit (#6230).
#[test]
fn what_is_stored_during_a_collection_is_not_what_it_left() {
    let tmp = tempfile::tempdir().unwrap();
    let limit = 1 << 20;
    let build = Cache::new(tmp.path(), limit);
    // 15 blocks take 1,044,480 bytes: just under the limit. The count is over it, as when an
    // entry was counted twice.
    for n in 0..15 {
        build.put("llvm", &n.to_string().into_bytes(), &block(n));
    }
    limit::add(&tmp.path().join(LAYOUT), 64 << 10);
    let other = std::rc::Rc::new(Cache::new(tmp.path(), limit));
    let stores = other.clone();
    MEANWHILE.set(Some(Box::new(move || {
        stores.put("llvm", b"other", &block(15));
    })));
    let (found, now) = build.collect_garbage_if_due().expect("counted over");
    assert!(found.bytes <= limit && now == found, "{found:?} {now:?}");
    assert!(other.collect_garbage_if_due().is_some(), "over the limit");
    let used = build.usage().bytes;
    assert!(used <= limit, "{used} bytes of {limit}");
}

/// A cache of a velt that kept no count is looked at once, by the next build that stores anything.
#[test]
fn a_cache_without_a_count_is_measured() {
    let tmp = tempfile::tempdir().unwrap();
    let limit = 1 << 20;
    let old = Cache::new(tmp.path(), limit);
    for n in 0..40 {
        old.put("llvm", &n.to_string().into_bytes(), &block(n));
    }
    // Nor a stamp, when it was only checked with.
    std::fs::remove_file(tmp.path().join(LAYOUT).join("size")).unwrap();
    let new = Cache::new(tmp.path(), limit);
    new.put("k", b"a", b"1");
    let (before, after) = new.collect_garbage_if_due().expect("measured");
    assert!(
        before.bytes > limit && after.bytes <= limit,
        "{before:?} {after:?}"
    );
    new.put("k", b"b", b"2");
    assert_eq!(new.collect_garbage_if_due(), None, "counted now");
}

/// The files a kind keeps itself count, and the oldest go as entries do.
#[test]
fn own_files_count_and_go_when_old() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = Cache::new(tmp.path(), DEFAULT_LIMIT);
    let dir = cache.own_dir_for_write("std-snapshot").unwrap();
    let hours = |n: u64| std::time::SystemTime::now() - Duration::from_secs(n * 3600);
    for (name, age) in [("old", 48), ("new", 1)] {
        std::fs::write(dir.join(name), vec![0; 1 << 20]).unwrap();
        let file = std::fs::File::options().write(true).open(dir.join(name));
        file.unwrap().set_modified(hours(age)).unwrap();
    }
    assert!(cache.usage().bytes >= 2 << 20);
    // Written by their user: the process that did counts them.
    assert_eq!(cache.own_grown(), 2 << 20);
    assert_eq!(cache.own_grown(), 0);
    let (_, after) = cache.collect_garbage(3 << 19);
    assert!(after.bytes <= 3 << 19, "{after:?}");
    assert!(!dir.join("old").exists() && dir.join("new").exists());
}

/// The file entry of `key`, last used `ago`.
fn used_ago(cache: &Cache, key: &Key, ago: Duration) {
    let side = files::sidecar(&files::path(&cache.files_dir("std"), key));
    let file = std::fs::File::options().write(true).open(side).unwrap();
    file.set_modified(SystemTime::now() - ago).unwrap();
}

/// A build that was given a file's path links it later: until then no collection of another build
/// removes it, though the file was stored, and used before that, long ago.
#[test]
fn a_file_handed_out_is_not_collected() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = Cache::new(&tmp.path().join("cache"), DEFAULT_LIMIT);
    let src = tmp.path().join("std.o");
    std::fs::write(&src, block(0)).unwrap();
    let (used, unused) = (Key([1; 32]), Key([2; 32]));
    for key in [&used, &unused] {
        assert!(cache.put_file("std", key, &src));
        // Not yet an hour: what a time of use taken once an hour leaves as it is.
        used_ago(&cache, key, Duration::from_secs(59 * 60));
    }
    let path = cache.path_of("std", &used).unwrap();
    used_ago(&cache, &unused, Duration::from_secs(61 * 60));
    let side = std::fs::metadata(files::sidecar(&path)).unwrap();
    let since = side.modified().unwrap().elapsed().unwrap_or_default();
    assert!(since < Duration::from_secs(60 * 30), "marked: {since:?}");
    Cache::new(cache.root.as_path(), 0).collect_garbage(0);
    assert!(path.exists(), "a build has its path");
    assert_eq!(cache.path_of("std", &unused), None);
    used_ago(&cache, &used, Duration::from_secs(61 * 60));
    cache.collect_garbage(0);
    assert!(!path.exists(), "an hour later");
}

/// What builds may be using can take the cache past its limit: the collection that had to leave it
/// is not repeated by every build after it.
#[test]
fn files_in_use_past_the_limit_are_not_looked_at_by_each_build() {
    let tmp = tempfile::tempdir().unwrap();
    let limit = 256 << 10;
    let cache = Cache::new(&tmp.path().join("cache"), limit);
    let src = tmp.path().join("std.o");
    std::fs::write(&src, vec![7; 1 << 20]).unwrap();
    assert!(cache.put_file("std", &Key([1; 32]), &src));
    let (_, after) = cache.collect_garbage_if_due().expect("over the limit");
    assert!(after.bytes > limit);
    cache.put("k", b"a", b"1");
    assert_eq!(cache.collect_garbage_if_due(), None);
    cache.put("llvm", b"b", &block(1));
    cache.put("llvm", b"c", &block(2));
    assert!(cache.collect_garbage_if_due().is_some(), "a quarter more");
}

/// Where the count can't be kept, builds don't each look at the whole cache for want of it: the
/// hourly look stays.
#[test]
fn a_count_that_cannot_be_written_leaves_the_hourly_look() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = Cache::new(tmp.path(), DEFAULT_LIMIT);
    cache.put("k", b"a", b"1");
    let dir = tmp.path().join(LAYOUT);
    std::fs::remove_file(dir.join("size")).unwrap();
    std::fs::create_dir(dir.join("size")).unwrap();
    assert_eq!(cache.collect_garbage_if_due(), None);
    cache.put("k", b"b", b"2");
    assert_eq!(cache.collect_garbage_if_due(), None);
    let stamp = std::fs::File::options()
        .write(true)
        .open(dir.join("gc-stamp"));
    let time = SystemTime::now() - GC_EVERY - Duration::from_secs(60);
    stamp.unwrap().set_modified(time).unwrap();
    cache.put("k", b"c", b"3");
    assert!(cache.collect_garbage_if_due().is_some());
}

/// A file its kind keeps itself that is read each day outlives one written later and never read.
#[test]
fn own_files_in_use_stay() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = Cache::new(tmp.path(), DEFAULT_LIMIT);
    let dir = cache.own_dir_for_write("std-snapshot").unwrap();
    for (name, hours) in [("daily", 200), ("left", 48)] {
        std::fs::write(dir.join(name), vec![0; 1 << 20]).unwrap();
        let file = std::fs::File::options().write(true).open(dir.join(name));
        let time = SystemTime::now() - Duration::from_secs(hours * 3600);
        file.unwrap().set_modified(time).unwrap();
    }
    cache.used_own(&dir.join("daily"));
    cache.collect_garbage(3 << 19);
    assert!(dir.join("daily").exists() && !dir.join("left").exists());
}

/// A build looks at none of the entries of a cache under its limit, however many there are, also
/// when the last collection was more than an hour ago: a filled cache made a check a tenth slower
/// each hour. Once a day it looks at each file once.
#[test]
fn a_full_cache_costs_no_look_at_its_entries() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = Cache::new(tmp.path(), DEFAULT_LIMIT);
    let object = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(object.path(), b"an object").unwrap();
    for n in 0..50u8 {
        assert!(cache.put_file("stdfn", &Key([n; 32]), object.path()));
        cache.put("llvm", &[n], &block(n.into()));
    }
    let looked = |cache: &Cache| cache.looked_at.swap(0, Ordering::Relaxed);
    cache.collect_garbage_if_due();
    assert_eq!(looked(&cache), 0, "a new cache");
    for _ in 0..3 {
        an_hour_later(tmp.path());
        let build = Cache::new(tmp.path(), DEFAULT_LIMIT);
        build.put("cl", b"small", b"1");
        assert_eq!(build.collect_garbage_if_due(), None);
        assert_eq!(looked(&build), 0, "an hour later");
    }
    a_day_later(tmp.path());
    let build = Cache::new(tmp.path(), DEFAULT_LIMIT);
    build.put("cl", b"other", b"1");
    let (before, after) = build.collect_garbage_if_due().expect("a day later");
    assert_eq!(looked(&build), 100, "each file once");
    assert!(before.entries == 102 && after.entries == 102, "{before:?}");
}

/// What the one look a day finds is what is there: entries nobody counted, as a killed build
/// leaves them, bring the cache under its limit then.
#[test]
fn entries_nobody_counted_are_found_within_a_day() {
    let tmp = tempfile::tempdir().unwrap();
    let limit = 1 << 20;
    let cache = Cache::new(tmp.path(), limit);
    cache.put("cl", b"first", b"1");
    cache.collect_garbage_if_due();
    let killed = Cache::new(tmp.path(), limit);
    for n in 0..40u8 {
        killed.put("llvm", &[n], &block(n.into()));
    }
    an_hour_later(tmp.path());
    cache.put("cl", b"second", b"1");
    assert_eq!(cache.collect_garbage_if_due(), None);
    a_day_later(tmp.path());
    cache.put("cl", b"third", b"1");
    let (before, after) = cache.collect_garbage_if_due().expect("a day later");
    assert!(
        before.bytes > limit && after.bytes <= limit,
        "{before:?} {after:?}"
    );
    assert_eq!(after, cache.usage());
}

/// A build that is killed while it measures a cache without a count leaves the count it started: nobody
/// has looked at the entries, so the next hourly look is at each.
#[test]
fn a_measuring_that_was_killed_is_done_an_hour_later() {
    let tmp = tempfile::tempdir().unwrap();
    let limit = 1 << 20;
    let cache = Cache::new(tmp.path(), limit);
    for n in 0..40u8 {
        cache.put("llvm", &[n], &block(n.into()));
    }
    let dir = tmp.path().join(LAYOUT);
    std::fs::write(dir.join("gc-stamp"), STAMP).unwrap();
    std::fs::remove_file(dir.join("size")).unwrap();
    assert!(limit::start(&dir, false), "and then it is killed");
    an_hour_later(tmp.path());
    let next = Cache::new(tmp.path(), limit);
    next.put("cl", b"a", b"1");
    let (_, after) = next.collect_garbage_if_due().expect("looks at them");
    assert!(after.bytes <= limit, "{after:?}");
}

/// A collection that had to leave the cache over its limit (files in use) looks again an hour later.
#[test]
fn a_cache_left_over_its_limit_is_looked_at_each_hour() {
    let tmp = tempfile::tempdir().unwrap();
    let limit = 1 << 20;
    let cache = Cache::new(tmp.path(), limit);
    let object = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(object.path(), block(1)).unwrap();
    for n in 0..20u8 {
        assert!(cache.put_file("stdfn", &Key([n; 32]), object.path()));
        assert!(cache.path_of("stdfn", &Key([n; 32])).is_some());
    }
    let (_, after) = cache.collect_garbage_if_due().expect("over the limit");
    assert!(after.bytes > limit, "they are in use: {after:?}");
    cache.put("cl", b"a", b"1");
    assert_eq!(cache.collect_garbage_if_due(), None, "just looked");
    an_hour_later(tmp.path());
    cache.put("cl", b"b", b"1");
    assert!(cache.collect_garbage_if_due().is_some());
}

/// Makes the cache at `root` look as if every entry was looked at more than a day ago.
fn a_day_later(root: &Path) {
    let count = root.join(LAYOUT).join("size");
    let text = std::fs::read_to_string(&count).unwrap();
    let numbers: Vec<&str> = text.split_whitespace().collect();
    // Without the third number, as a velt from before it writes the count.
    std::fs::write(count, format!("{} {}\n", numbers[0], numbers[1])).unwrap();
    an_hour_later(root);
}

/// Makes the cache at `root` look as if its last collection was long ago.
fn an_hour_later(root: &Path) {
    let stamp = std::fs::File::options()
        .write(true)
        .open(root.join(LAYOUT).join("gc-stamp"));
    let time = SystemTime::now() - GC_EVERY - Duration::from_secs(60);
    stamp.unwrap().set_modified(time).unwrap();
}

/// A host's directory is named by a hash.
fn host_name(name: &str) -> String {
    hex(&Key::of(&[name.as_bytes()]).0[..16])
}

/// A generator host of `bytes` bytes in the cache at `root`, last used `hours` ago.
fn host(root: &Path, name: &str, bytes: usize, hours: u64) -> PathBuf {
    let dir = root.join(HOSTS).join(host_name(name));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("host"), vec![1; bytes]).unwrap();
    let lock = std::fs::File::create(dir.join(HOST_LOCK)).unwrap();
    let time = SystemTime::now() - Duration::from_secs(3600 * hours);
    lock.set_modified(time).unwrap();
    dir
}

/// A cleared cache is one again at the next build, though a generator's host is built before
/// anything is stored, or a file manager has looked at it (#7130).
#[test]
fn a_cleared_cache_is_kept_under_its_limit_again() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("cache");
    let cache = Cache::new(&root, DEFAULT_LIMIT);
    cache.put("k", b"a", b"1");
    host(&root, "a", 10, 0);
    cache.clear().unwrap();
    assert!(!root.exists(), "nothing of the cache is left");

    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join(".DS_Store"), b"").unwrap();
    host(&root, "b", 10, 0);
    let limit = 1 << 20;
    for n in 0..40 {
        // Each a build of its own.
        let build = Cache::new(&root, limit);
        build.put("k", &[n], &block(n.into()));
        build.collect_garbage_if_due();
    }
    assert!(root.join(MARKER).exists());
    let used = Cache::new(&root, limit).usage().bytes;
    assert!(used <= limit, "{used} bytes");
}

/// A cache that a `clear` of an earlier version left unmarked, far over its limit with a count of
/// nothing: it is taken for one again and collected at the next hourly look, every kind of file in
/// it.
#[test]
fn an_unmarked_cache_with_a_wrong_count_comes_under_its_limit() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("cache");
    let limit = 1 << 20;
    let old = Cache::new(&root, u64::MAX);
    for n in 0..20u8 {
        old.put("cl", &[n], &[n; 1000]);
        old.put("llvm", &[n], &block(n.into()));
        old.put("generated-offer", &[n], &block(n.into()));
        let own = old.own_dir_for_write("std-snapshot").unwrap();
        std::fs::write(own.join(n.to_string()), block(n.into())).unwrap();
    }
    host(&root, "a", 1 << 20, 0);
    old.collect_garbage_if_due();
    std::fs::remove_file(root.join(MARKER)).unwrap();
    std::fs::write(root.join(LAYOUT).join("size"), "0 0\n").unwrap();
    std::fs::create_dir_all(root.join("v4/cl")).unwrap();
    std::fs::write(root.join("v4/cl/00.pack"), block(0)).unwrap();
    std::fs::write(root.join("v4/gc-stamp"), STAMP).unwrap();
    an_hour_later(&root);
    host(&root, "a", 1 << 20, 48);
    let cache = Cache::new(&root, limit);
    assert!(cache.usage().bytes > 4 * limit);
    cache.put("cl", b"new", b"1");
    let (_, after) = cache.collect_garbage_if_due().expect("collected");
    assert!(after.bytes <= limit, "{} bytes", after.bytes);
    assert!(!root.join("v4").exists(), "the old layout goes");
}

/// A user's directory that `$VELT_BUILD_CACHE` names loses nothing, whatever its files are called:
/// builds past the limit, an hourly look and a `clear`.
#[test]
fn a_users_directory_loses_nothing() {
    for files in [
        &["v1/app", "v2/app", ".DS_Store"][..],
        &["v1/app", "desktop.ini"],
        &["units/book.txt", "v3/x"],
        &["generate-host/mine/file", "v2/x"],
        &["v1/app", "v2/app"],
        &["v1/app", "README.md"],
        &["v5/app"],
        &["v4/cl/00.pack"],
        &["v4/gc-stamp", "v4/notes/a.txt"],
        &["warm/socks.txt"],
        &["warm/hooks/fish.txt"],
        &["CACHEDIR.TAG", "v5/app", "debug/app"],
    ] {
        let tmp = tempfile::tempdir().unwrap();
        for f in files {
            let path = tmp.path().join(f);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"mine").unwrap();
        }
        for n in 0..3u8 {
            let cache = Cache::new(tmp.path(), 1000);
            cache.put("k", &[n], &block(n.into()));
            assert_eq!(cache.collect_garbage_if_due(), None, "{files:?}");
            // Said once.
            assert_eq!(cache.is_unkept(), n == 0, "{files:?}");
        }
        assert!(Cache::new(tmp.path(), 1000).clear().is_err(), "{files:?}");
        for f in files {
            assert!(tmp.path().join(f).exists(), "{f} of {files:?}");
        }
    }
}

/// Nor does what a user puts beside a cache that has its marker.
#[test]
fn a_users_files_beside_a_cache_stay() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = Cache::new(tmp.path(), 1000);
    cache.put("k", b"a", &block(0));
    let mine = [
        "v1/app",
        "v7/app",
        "warm/socks.txt",
        "generate-host/mine/file",
    ];
    for f in mine {
        let path = tmp.path().join(f);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"mine").unwrap();
    }
    // Long unused. (A directory's time can't be set everywhere: then this asks less.)
    let long_ago = SystemTime::now() - Duration::from_secs(3600 * 900);
    if let Ok(dir) = std::fs::File::open(tmp.path().join("generate-host/mine")) {
        let _ = dir.set_modified(long_ago);
    }
    cache.collect_garbage(0);
    cache.clear().unwrap();
    assert!(!tmp.path().join(LAYOUT).exists());
    for f in mine {
        assert!(tmp.path().join(f).exists(), "{f}");
    }
}

/// Velt's own place is the cache's whatever is in it.
#[test]
fn the_cache_at_home_needs_no_proof() {
    let tmp = tempfile::tempdir().unwrap();
    for f in ["v4/cl/ab/cd", "units/a", "generate-host/x/host"] {
        let path = tmp.path().join(f);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"old").unwrap();
    }
    let cache = Cache::new(tmp.path(), 1000).at_home();
    cache.put("k", b"a", &block(0));
    assert!(cache.collect_garbage_if_due().is_some());
    assert!(!cache.is_unkept());
    assert!(!tmp.path().join("v4").exists());
}

/// A `clear` leaves nothing of what warm-ups and hook modules write, also in a directory a user
/// named, which has to be known by its contents.
#[test]
fn a_clear_leaves_nothing_of_a_warm_up() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("cache");
    let cache = Cache::new(&root, DEFAULT_LIMIT);
    cache.put("k", b"a", b"1");
    let key = Key([0xab; 32]);
    let hooks = hooks_dir(&root);
    let files = [
        warm_marker(&root, &key, Warmed::Code),
        warm_marker(&root, &key, Warmed::Objects),
        warm_marker(&root, &key, Warmed::All),
        warm_marker(&root, &key, Warmed::Objects).with_extension("lock"),
        warm_out(&root).join("a.velt"),
        hook_manifest(&hooks, &key),
        hook_manifest(&hooks, &key).with_extension("lock"),
        hooks_swept(&hooks),
    ];
    for f in &files {
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(f, b"").unwrap();
    }
    // Unmarked, it is known again.
    std::fs::remove_file(root.join(MARKER)).unwrap();
    let cache = Cache::new(&root, DEFAULT_LIMIT);
    cache.put("k", b"b", b"1");
    assert!(root.join(MARKER).exists());
    cache.clear().unwrap();
    assert!(!root.exists());
}

/// What every kind of writer stores is in the count: it says no less than the directory takes, but
/// for the partly used blocks of the packs and their indexes.
#[test]
fn every_writer_counts() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("cache");
    let src = tmp.path().join("std.o");
    std::fs::write(&src, block(7)).unwrap();
    // Each a build of its own.
    type Write = fn(&Cache, u8, &Path);
    let writers: [(&str, Write); 6] = [
        ("small", |c, n, _| c.put("small", &[n], &vec![n; 12_000])),
        ("large", |c, n, _| c.put("large", &[n], &block(n.into()))),
        ("replaced", |c, n, _| {
            assert!(c.replace_key("replaced", &Key([n; 32]), &block(n.into())));
        }),
        ("file", |c, n, src| {
            assert!(c.put_file("file", &Key([n; 32]), src));
        }),
        ("own", |c, n, _| {
            let dir = c.own_dir_for_write("own-files").unwrap();
            std::fs::write(dir.join(n.to_string()), block(n.into())).unwrap();
        }),
        ("host", |c, n, _| {
            let dir = c.root.join(HOSTS).join(host_name(&n.to_string()));
            let before = Cache::host_bytes(&dir);
            host(&c.root, &n.to_string(), 64 << 10, 0);
            c.host_built(&dir, before);
        }),
    ];
    let mut counted = 0;
    let mut taken = 0;
    for (what, write) in writers {
        for n in 0..8u8 {
            let build = Cache::new(&root, u64::MAX);
            write(&build, n, &src);
            build.collect_garbage_if_due();
        }
        let text = std::fs::read_to_string(root.join(LAYOUT).join("size")).unwrap();
        let count: u64 = text.split_whitespace().next().unwrap().parse().unwrap();
        let usage = Cache::new(&root, u64::MAX).usage().bytes;
        let (more, took) = (count - counted, usage - taken);
        assert!(more * 10 >= took * 6, "{what}: {more} counted of {took}");
        (counted, taken) = (count, usage);
    }
}

/// Hosts go by their last use, as entries do; not one that runs, nor one just used.
#[test]
fn generator_hosts_are_collected_by_their_last_use() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = Cache::new(tmp.path(), 3 << 20);
    cache.put("k", b"a", b"1");
    let [old, running, week, now] = [("old", 900), ("running", 800), ("week", 168), ("now", 0)]
        .map(|(name, hours)| host(tmp.path(), name, 1 << 20, hours));
    let lock = std::fs::File::open(running.join(HOST_LOCK)).unwrap();
    lock.lock_shared().unwrap();
    let (before, _) = cache.collect_garbage(3 << 20);
    assert!(before.bytes > 4 << 20, "hosts count: {}", before.bytes);
    assert!(!old.exists(), "used least recently");
    assert!(running.exists() && now.exists());
    assert!(week.exists(), "the rest fits");
    cache.collect_garbage(0);
    assert!(!week.exists());
    assert!(running.exists(), "it runs");
    assert!(now.exists(), "just used");
}
