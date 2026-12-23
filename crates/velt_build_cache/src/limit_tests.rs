//! When the cache is collected, and that the builds sharing it keep it under its limit.

use std::time::Duration;

use super::*;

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
    let stamp = tmp.path().join(LAYOUT).join("gc-stamp");
    let an_hour_ago = std::time::SystemTime::now() - GC_EVERY - Duration::from_secs(60);
    let age = |t| {
        std::fs::File::options()
            .write(true)
            .open(&stamp)
            .unwrap()
            .set_modified(t)
    };
    age(an_hour_ago).unwrap();
    cache.put("k", b"b", b"2");
    assert!(cache.collect_garbage_if_due().is_some(), "an hour later");
    cache.put("k", b"c", b"3");
    assert_eq!(cache.collect_garbage_if_due(), None, "collected recently");
}

/// A new cache's first build does not scan it, but removes the other layouts' directories; one
/// that outgrows the limit is collected at once.
#[test]
fn a_new_cache_is_not_scanned_but_old_layouts_go() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("v1/cl/ab")).unwrap();
    std::fs::write(tmp.path().join("v1/cl/ab/cd"), b"old").unwrap();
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
