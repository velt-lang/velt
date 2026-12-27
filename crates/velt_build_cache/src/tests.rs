use std::time::{Duration, SystemTime};

use super::*;

fn small(i: u32) -> Vec<u8> {
    vec![i as u8; 100 + i as usize]
}

#[test]
fn stores_and_finds_small_and_large_entries() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = Cache::new(tmp.path(), DEFAULT_LIMIT);
    let key = Key::of(&[b"code", b"target"]);
    assert_eq!(cache.get_key("cl", &key), None);
    assert!(cache.put_key("cl", &key, b"compiled"));
    assert_eq!(cache.get_key("cl", &key).as_deref(), Some(&b"compiled"[..]));
    // Kinds are separate.
    assert_eq!(cache.get_key("llvm", &key), None);
    let large = vec![7; LARGE + 1];
    assert!(cache.put_key("llvm", &key, &large));
    assert_eq!(cache.get_key("llvm", &key), Some(large));
    assert_eq!(cache.written(), 8 + LARGE as u64 + 1);
    // Raw keys: a 32-byte one is used as it is, others hashed.
    cache.put("cl", b"short", b"y");
    assert_eq!(cache.get("cl", b"short").as_deref(), Some(&b"y"[..]));
    // Another process (a new `Cache`) sees them.
    let other = Cache::new(tmp.path(), DEFAULT_LIMIT);
    assert_eq!(other.get_key("cl", &key).as_deref(), Some(&b"compiled"[..]));
    assert_eq!(other.usage().entries, 3);
}

#[test]
fn small_entries_share_a_few_files() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = Cache::new(tmp.path(), DEFAULT_LIMIT);
    for i in 0..2000u32 {
        cache.put_key("cl", &Key::of(&[&i.to_le_bytes()]), &small(i % 200));
    }
    let files = files::files_under(tmp.path()).len();
    // 64 shards × (pack, index, lock) at most, the marker and the count.
    assert!(files <= 3 * pack::SHARDS + 2, "{files} files");
    let usage = cache.usage();
    assert_eq!(usage.entries, 2000);
    let data: u64 = (0..2000).map(|i| small(i % 200).len() as u64).sum();
    assert!(usage.bytes < data * 2, "{usage:?} for {data} bytes of data");
}

#[test]
fn writers_in_parallel_lose_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    std::thread::scope(|scope| {
        for t in 0..4u32 {
            let root = tmp.path();
            scope.spawn(move || {
                // One `Cache` per thread: as separate processes, they share only the files.
                let cache = Cache::new(root, DEFAULT_LIMIT);
                for i in 0..300u32 {
                    let n = t * 1000 + i;
                    cache.put_key("cl", &Key::of(&[&n.to_le_bytes()]), &small(n % 50));
                }
            });
        }
    });
    let cache = Cache::new(tmp.path(), DEFAULT_LIMIT);
    for t in 0..4u32 {
        for i in 0..300u32 {
            let n = t * 1000 + i;
            let found = cache.get_key("cl", &Key::of(&[&n.to_le_bytes()]));
            assert_eq!(found, Some(small(n % 50)), "entry {n}");
        }
    }
}

#[test]
fn a_damaged_pack_is_a_miss_not_wrong_code() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = Cache::new(tmp.path(), DEFAULT_LIMIT);
    let key = Key([3; 32]);
    cache.put_key("cl", &key, b"original value");
    let pack = tmp.path().join(LAYOUT).join("cl/03.pack");
    std::fs::write(&pack, b"different bytes").unwrap();
    assert_eq!(
        Cache::new(tmp.path(), DEFAULT_LIMIT).get_key("cl", &key),
        None
    );
    // A cut-off index record is ignored, and later appends still line up.
    let idx = tmp.path().join(LAYOUT).join("cl/03.idx");
    let mut bytes = std::fs::read(&idx).unwrap();
    bytes.extend_from_slice(&[1, 2, 3]);
    std::fs::write(&idx, bytes).unwrap();
    let fresh = Cache::new(tmp.path(), DEFAULT_LIMIT);
    // Same shard (first byte), another key.
    let mut other = [3; 32];
    other[1] = 9;
    let other = Key(other);
    fresh.put_key("cl", &other, b"next");
    assert_eq!(
        Cache::new(tmp.path(), DEFAULT_LIMIT)
            .get_key("cl", &other)
            .as_deref(),
        Some(&b"next"[..])
    );
}

/// A packed entry that fails its checksum is stored again by the next `put` (the reviewer's
/// repro: every 97th byte of the packs flipped left builds missing those entries forever).
#[test]
fn a_damaged_packed_entry_is_stored_again() {
    let tmp = tempfile::tempdir().unwrap();
    let key = Key([5; 32]);
    Cache::new(tmp.path(), DEFAULT_LIMIT).put_key("cl", &key, b"original value");
    let pack = tmp.path().join(LAYOUT).join("cl/05.pack");
    let mut bytes = std::fs::read(&pack).unwrap();
    bytes[3] ^= 0xff;
    std::fs::write(&pack, bytes).unwrap();
    let cache = Cache::new(tmp.path(), DEFAULT_LIMIT);
    assert_eq!(cache.get_key("cl", &key), None);
    assert!(cache.put_key("cl", &key, b"original value"));
    assert_eq!(
        cache.get_key("cl", &key).as_deref(),
        Some(&b"original value"[..])
    );
    let fresh = Cache::new(tmp.path(), DEFAULT_LIMIT);
    assert_eq!(
        fresh.get_key("cl", &key).as_deref(),
        Some(&b"original value"[..])
    );
}

/// A record claiming more than a packed value can hold (up to 4 GiB) is a miss, not an
/// allocation that aborts the build.
#[test]
fn a_damaged_record_length_is_a_miss() {
    let tmp = tempfile::tempdir().unwrap();
    let key = Key([6; 32]);
    Cache::new(tmp.path(), DEFAULT_LIMIT).put_key("cl", &key, b"value");
    let idx = tmp.path().join(LAYOUT).join("cl/06.idx");
    let mut bytes = std::fs::read(&idx).unwrap();
    bytes[40..44].copy_from_slice(&u32::MAX.to_le_bytes());
    std::fs::write(&idx, bytes).unwrap();
    assert_eq!(
        Cache::new(tmp.path(), DEFAULT_LIMIT).get_key("cl", &key),
        None
    );
}

/// An index record whose end a crash left zeroed (a power loss: writes are not synced) is a miss
/// that the next `put` stores again, not an empty value; one after a whole record of its key (a
/// touch) leaves that one standing. A value that is empty is still found.
#[test]
fn a_zeroed_record_is_a_miss_and_stored_again() {
    let tmp = tempfile::tempdir().unwrap();
    let key = Key([7; 32]);
    let idx = tmp.path().join(LAYOUT).join("cl/07.idx");
    let get = || Cache::new(tmp.path(), DEFAULT_LIMIT).get_key("cl", &key);
    for from in [32, 40] {
        Cache::new(tmp.path(), DEFAULT_LIMIT).replace_key("cl", &key, b"value");
        let whole = std::fs::read(&idx).unwrap();
        let mut torn = whole[whole.len() - pack::RECORD..].to_vec();
        torn[from..].fill(0);
        std::fs::write(&idx, &torn).unwrap();
        assert_eq!(get(), None, "zeroed from byte {from}");
        let cache = Cache::new(tmp.path(), DEFAULT_LIMIT);
        assert!(cache.put_key("cl", &key, b"value"));
        assert_eq!(get().as_deref(), Some(&b"value"[..]), "stored again");
        // A zeroed record after the whole one.
        let mut both = std::fs::read(&idx).unwrap();
        both.extend_from_slice(&torn);
        std::fs::write(&idx, both).unwrap();
        assert_eq!(get().as_deref(), Some(&b"value"[..]), "the whole record");
    }
    let empty = Key([8; 32]);
    Cache::new(tmp.path(), DEFAULT_LIMIT).put_key("cl", &empty, b"");
    let cache = Cache::new(tmp.path(), DEFAULT_LIMIT);
    assert_eq!(cache.get_key("cl", &empty).as_deref(), Some(&b""[..]));
}

/// A file entry a crash left empty beside a zeroed sidecar is a miss.
#[test]
fn an_empty_file_beside_a_zeroed_sidecar_is_a_miss() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("files");
    let key = Key([9; 32]);
    let src = tmp.path().join("src");
    std::fs::write(&src, b"object").unwrap();
    assert!(files::put_file(&dir, &key, &src).is_some());
    let path = files::path(&dir, &key);
    let side = files::sidecar(&path);
    assert_eq!(std::fs::read(&side).unwrap().len(), files::HEADER);
    std::fs::write(&path, b"").unwrap();
    std::fs::write(&side, [0; files::HEADER]).unwrap();
    assert_eq!(files::path_of(&dir, &key), None);
}

/// A large entry left empty (a power loss after the rename) or with a flipped byte is a miss,
/// is removed, and is stored again.
#[test]
fn a_damaged_large_entry_is_a_miss_and_stored_again() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = Cache::new(tmp.path(), DEFAULT_LIMIT);
    let value = vec![9; LARGE + 10];
    let (truncated, flipped) = (Key([1; 32]), Key([2; 32]));
    for key in [truncated, flipped] {
        assert!(cache.put_key("llvm", &key, &value));
    }
    let path = |key: &Key| files::path(&cache.large_dir("llvm"), key);
    std::fs::write(path(&truncated), b"").unwrap();
    let mut bytes = std::fs::read(path(&flipped)).unwrap();
    bytes[files::HEADER + 100] ^= 1;
    std::fs::write(path(&flipped), bytes).unwrap();
    for key in [truncated, flipped] {
        let cache = Cache::new(tmp.path(), DEFAULT_LIMIT);
        assert_eq!(cache.get_key("llvm", &key), None);
        assert!(cache.put_key("llvm", &key, &value));
        assert_eq!(cache.get_key("llvm", &key), Some(value.clone()));
    }
    // `put` replaces a damaged file it finds without a `get` before it, too.
    std::fs::write(path(&truncated), b"x").unwrap();
    assert!(cache.put_key("llvm", &truncated, &value));
    assert_eq!(cache.get_key("llvm", &truncated), Some(value));
}

/// Writes are not synced, so a power loss can leave a renamed file at its length with its bytes
/// zeroed (the data never reached the disk): large entries and file entries (the file, its
/// sidecar, or both) read so are misses, and are stored again.
#[test]
fn an_entry_zeroed_by_a_power_loss_is_a_miss() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = Cache::new(&tmp.path().join("cache"), DEFAULT_LIMIT);
    let zero = |path: &std::path::Path| {
        let len = std::fs::metadata(path).unwrap().len() as usize;
        std::fs::write(path, vec![0; len]).unwrap();
    };
    let value = vec![9; LARGE + 10];
    let large = Key([6; 32]);
    assert!(cache.put_key("llvm", &large, &value));
    zero(&files::path(&cache.large_dir("llvm"), &large));
    assert_eq!(cache.get_key("llvm", &large), None);
    assert!(cache.put_key("llvm", &large, &value));
    assert_eq!(cache.get_key("llvm", &large), Some(value));

    let src = tmp.path().join("std.o");
    std::fs::write(&src, vec![0x7f; 2 * LARGE]).unwrap();
    let key = Key([7; 32]);
    let path = files::path(&cache.files_dir("std"), &key);
    for damaged in [
        vec![path.clone()],
        vec![files::sidecar(&path)],
        vec![path.clone(), files::sidecar(&path)],
    ] {
        assert!(cache.put_file("std", &key, &src));
        for p in &damaged {
            zero(p);
        }
        assert_eq!(cache.path_of("std", &key), None, "{damaged:?}");
    }
    assert!(cache.put_file("std", &key, &src));
    assert_eq!(cache.path_of("std", &key), Some(path));
}

/// Set the time of use of every entry: packed ones through a record, large ones by their file.
fn age(cache: &Cache, kind: &str, key: &Key, hours_ago: u64) {
    let when = SystemTime::now() - Duration::from_secs(3600 * hours_ago);
    let large = files::path(&cache.large_dir(kind), key);
    if large.exists() {
        let f = std::fs::OpenOptions::new().write(true).open(large).unwrap();
        f.set_modified(when).unwrap();
    } else {
        cache.packs(kind).set_time(key, minutes(when));
    }
}

#[test]
fn garbage_collection_removes_the_least_recently_used() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = Cache::new(tmp.path(), DEFAULT_LIMIT);
    let keys: Vec<Key> = (0..10u8).map(|i| Key::of(&[&[i]])).collect();
    for (i, key) in keys.iter().enumerate() {
        // Half small, half large; entry i was used 20 - i hours ago.
        let value = if i % 2 == 0 {
            vec![1; LARGE - 1]
        } else {
            vec![2; 4 * LARGE]
        };
        cache.put_key("k", key, &value);
        age(&cache, "k", key, 20 - i as u64);
    }
    let (before, after) = cache.collect_garbage(u64::MAX);
    assert_eq!(after, before, "under the limit: nothing removed");
    assert_eq!(before.entries, 10);
    let (_, after) = cache.collect_garbage(before.bytes / 2);
    assert!(
        after.bytes < before.bytes && after.entries < 10,
        "{after:?}"
    );
    let fresh = Cache::new(tmp.path(), DEFAULT_LIMIT);
    let left: Vec<bool> = keys
        .iter()
        .map(|k| fresh.get_key("k", k).is_some())
        .collect();
    let first_kept = left.iter().position(|&l| l).unwrap();
    assert!(
        first_kept > 0 && left[first_kept..].iter().all(|&l| l),
        "{left:?}"
    );

    // A hit marks an entry used (as the reads above did): it then outlives newer ones.
    for (i, key) in keys.iter().enumerate().skip(first_kept) {
        age(&fresh, "k", key, 20 - i as u64);
    }
    let oldest_kept = keys[first_kept];
    age(&fresh, "k", &oldest_kept, 30);
    assert!(fresh.get_key("k", &oldest_kept).is_some());
    let usage = fresh.usage();
    let (_, after) = fresh.collect_garbage(usage.bytes * 2 / 3);
    assert!(after.entries < usage.entries, "{after:?}");
    let fresh = Cache::new(tmp.path(), DEFAULT_LIMIT);
    assert!(fresh.get_key("k", &oldest_kept).is_some(), "used last");
    fresh.clear().unwrap();
    assert_eq!(fresh.usage().entries, 0);
}

#[test]
fn collection_removes_old_layouts() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("v1/cl")).unwrap();
    std::fs::write(tmp.path().join("v1/cl/ab.pack"), b"old").unwrap();
    std::fs::write(tmp.path().join("v1/gc-stamp"), STAMP).unwrap();
    let cache = Cache::new(tmp.path(), DEFAULT_LIMIT);
    cache.put("k", b"a", b"1");
    cache.collect_garbage(DEFAULT_LIMIT);
    assert!(!tmp.path().join("v1").exists());
    assert_eq!(cache.get("k", b"a").as_deref(), Some(&b"1"[..]));
}

/// `clear` and garbage collection touch only what the cache made: a directory without the
/// marker is refused whole, and other files beside the cache's are kept.
#[test]
fn clear_and_collection_remove_only_the_caches_own_files() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("cache");
    std::fs::create_dir_all(root.join("v1")).unwrap();
    std::fs::write(root.join("notes.txt"), b"mine").unwrap();
    std::fs::write(root.join("v1/x"), b"mine too").unwrap();
    let cache = Cache::new(&root, DEFAULT_LIMIT);
    assert!(cache.clear().is_err(), "no marker: not a cache");
    cache.collect_garbage(0);
    assert!(root.join("notes.txt").exists() && root.join("v1/x").exists());

    // A directory with other files in it is used, but never adopted.
    cache.put("k", b"a", b"1");
    assert_eq!(cache.get("k", b"a").as_deref(), Some(&b"1"[..]));
    assert!(!root.join(MARKER).exists());
    assert!(cache.clear().is_err());
    assert!(root.join("v1/x").exists());

    // Adopted, a root keeps what the cache did not make when it is cleared.
    let shared = tmp.path().join("shared");
    let cache = Cache::new(&shared, DEFAULT_LIMIT);
    cache.put("k", b"a", b"1");
    assert!(shared.join(MARKER).exists());
    std::fs::write(shared.join("notes.txt"), b"mine").unwrap();
    cache.clear().unwrap();
    assert_eq!(cache.get("k", b"a"), None);
    assert!(
        shared.join("notes.txt").exists(),
        "a file the cache did not make"
    );
    assert!(!shared.join(MARKER).exists() && !shared.join(LAYOUT).exists());
    // An empty root goes too.
    let alone = tmp.path().join("alone");
    let cache = Cache::new(&alone, DEFAULT_LIMIT);
    cache.put("k", b"a", b"1");
    cache.clear().unwrap();
    assert!(!alone.exists());
    cache.clear().unwrap();
}

/// File entries are plain files handed out by path, checked before that: a damaged one is a
/// miss and is stored again. Garbage collection counts and removes them like other entries.
#[test]
fn file_entries_are_handed_out_by_path() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = Cache::new(&tmp.path().join("cache"), DEFAULT_LIMIT);
    let src = tmp.path().join("std.o");
    let object = vec![0x7f; 3 * LARGE];
    std::fs::write(&src, &object).unwrap();
    let key = Key([4; 32]);
    assert_eq!(cache.path_of("std", &key), None);
    assert!(cache.put_file("std", &key, &src));
    let path = cache.path_of("std", &key).unwrap();
    assert_eq!(
        std::fs::read(&path).unwrap(),
        object,
        "the file as it was, no header"
    );
    assert_eq!(cache.usage().entries, 1);

    // Damaged: a miss, removed, then stored again.
    std::fs::write(&path, b"truncated").unwrap();
    assert_eq!(cache.path_of("std", &key), None);
    assert!(!path.exists());
    assert!(cache.put_file("std", &key, &src));
    assert_eq!(cache.path_of("std", &key), Some(path.clone()));

    // Removed: a miss, and the next store puts another file there (not the old one kept).
    assert!(cache.remove_file("std", &key));
    assert!(!path.exists(), "the file itself goes, not only its sidecar");
    assert_eq!(cache.path_of("std", &key), None);
    assert!(
        cache.remove_file("std", &key),
        "none to remove is none left"
    );
    let other = tmp.path().join("other.o");
    std::fs::write(&other, b"another object").unwrap();
    assert!(cache.put_file("std", &key, &other));
    assert_eq!(std::fs::read(&path).unwrap(), b"another object");
    assert!(cache.remove_file("std", &key));
    assert!(cache.put_file("std", &key, &src));

    // `touch` keeps a used file over an older one.
    let old = Key([5; 32]);
    assert!(cache.put_file("std", &old, &src));
    let long_ago = SystemTime::now() - Duration::from_secs(3600 * 30);
    for k in [key, old] {
        let p = files::sidecar(&files::path(&cache.files_dir("std"), &k));
        let f = std::fs::OpenOptions::new().write(true).open(p).unwrap();
        f.set_modified(long_ago).unwrap();
    }
    cache.touch("std", &key);
    let usage = cache.usage();
    // Room for one of the two entries.
    cache.collect_garbage(usage.bytes * 9 / 10);
    assert!(cache.path_of("std", &key).is_some(), "touched");
    assert_eq!(cache.path_of("std", &old), None, "used longest ago");
    assert!(!files::sidecar(&files::path(&cache.files_dir("std"), &old)).exists());
}

/// A file entry's own size and time stay as they were stored while it is used: a stamp that
/// names it as an input stays valid. The time of use is its sidecar's.
#[test]
fn using_a_file_entry_leaves_the_file_as_it_is() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = Cache::new(&tmp.path().join("cache"), DEFAULT_LIMIT);
    let src = tmp.path().join("member.o");
    std::fs::write(&src, vec![1; LARGE]).unwrap();
    let key = Key([6; 32]);
    assert!(cache.put_file("std", &key, &src));
    let path = cache.path_of("std", &key).unwrap();
    let long_ago = SystemTime::now() - Duration::from_secs(3600 * 30);
    for p in [path.clone(), files::sidecar(&path)] {
        let f = std::fs::OpenOptions::new().write(true).open(p).unwrap();
        f.set_modified(long_ago).unwrap();
    }
    assert!(cache.path_of("std", &key).is_some());
    cache.touch("std", &key);
    let time = |p: &std::path::Path| std::fs::metadata(p).unwrap().modified().unwrap();
    assert_eq!(time(&path), long_ago, "the file keeps its time");
    assert!(
        time(&files::sidecar(&path)) > long_ago,
        "its use is on the sidecar"
    );
}

/// A reader looking up entries while a writer stores them never removes one half-way through:
/// every entry stored is there afterwards.
#[test]
fn a_reader_during_a_store_does_not_undo_it() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("cache");
    let src = tmp.path().join("member.o");
    std::fs::write(&src, vec![7; 4 * LARGE]).unwrap();
    let keys: Vec<Key> = (0..200u32).map(|i| Key::of(&[&i.to_le_bytes()])).collect();
    let done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            // One `Cache` per thread: as separate processes, they share only the files.
            let cache = Cache::new(&root, DEFAULT_LIMIT);
            for key in &keys {
                assert!(cache.put_file("std", key, &src));
            }
            done.store(true, Ordering::Relaxed);
        });
        scope.spawn(|| {
            let cache = Cache::new(&root, DEFAULT_LIMIT);
            while !done.load(Ordering::Relaxed) {
                for key in &keys {
                    if let Some(p) = cache.path_of("std", key) {
                        assert_eq!(std::fs::read(p).unwrap().len(), 4 * LARGE);
                    }
                }
            }
        });
    });
    let cache = Cache::new(&root, DEFAULT_LIMIT);
    let missing = keys
        .iter()
        .filter(|k| cache.path_of("std", k).is_none())
        .count();
    assert_eq!(missing, 0, "entries undone by the reader");
}

/// Storing into a shard while another thread rewrites it (garbage collection) must not deadlock:
/// both take the shard's mutex and its file lock, in the same order (#2028).
#[test]
fn storing_while_collecting_does_not_deadlock() {
    let tmp = tempfile::tempdir().unwrap();
    let packs = std::sync::Arc::new(pack::Packs::new(tmp.path().join("cl")));
    // Every key in shard 0.
    let key = |i: u32| {
        let mut k = Key::of(&[&i.to_le_bytes()]).0;
        k[0] = 0;
        Key(k)
    };
    packs.put(&key(0), b"first", false);
    let (done, finished) = std::sync::mpsc::channel();
    let putter = {
        let (packs, done) = (std::sync::Arc::clone(&packs), done.clone());
        std::thread::spawn(move || {
            for i in 1..500 {
                packs.put(&key(i), &small(i % 50), false);
            }
            let _ = done.send(());
        })
    };
    let collector = {
        let packs = std::sync::Arc::clone(&packs);
        std::thread::spawn(move || {
            // A cutoff in the future drops every entry: each call rewrites the shard.
            for _ in 0..500 {
                let _ = packs.compact(0, u32::MAX);
            }
            let _ = done.send(());
        })
    };
    for _ in 0..2 {
        // timing: a bounded wait, so that a deadlock fails the test instead of hanging it.
        finished
            .recv_timeout(Duration::from_secs(30))
            .expect("storing and collecting deadlocked");
    }
    putter.join().unwrap();
    collector.join().unwrap();
}

#[test]
fn keys_tell_parts_apart() {
    assert_ne!(Key::of(&[b"ab", b"c"]), Key::of(&[b"a", b"bc"]));
    assert_eq!(Key::of(&[b"a"]), Key::of(&[b"a"]));
    assert_eq!(Key([0xab; 32]).hex().len(), 64);
}

#[test]
fn sizes() {
    assert_eq!(parse_size("500M"), Some(500 << 20));
    assert_eq!(parse_size("2G"), Some(2 << 30));
    assert_eq!(parse_size("1.5gb"), Some(3 << 29));
    assert_eq!(parse_size("1024"), Some(1024));
    assert_eq!(parse_size("0"), Some(0));
    assert_eq!(parse_size("lots"), None);
    assert_eq!(parse_size("-1G"), None);
}

/// `replace_key` puts a new value in place of the old one, also when it moves between the packs
/// and the large files, and another process (a new `Cache`) sees only the new one.
#[test]
fn replaced_entries_are_read_back_new() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = Cache::new(tmp.path(), DEFAULT_LIMIT);
    let key = Key::of(&[b"offer"]);
    let large = vec![5; LARGE + 3];
    assert!(cache.put_key("offer", &key, b"first"));
    // `put_key` keeps what is there; `replace_key` does not.
    assert!(cache.put_key("offer", &key, b"other"));
    assert_eq!(cache.get_key("offer", &key).as_deref(), Some(&b"first"[..]));
    assert!(cache.replace_key("offer", &key, b"second"));
    assert_eq!(
        cache.get_key("offer", &key).as_deref(),
        Some(&b"second"[..])
    );
    let other = Cache::new(tmp.path(), DEFAULT_LIMIT);
    assert_eq!(
        other.get_key("offer", &key).as_deref(),
        Some(&b"second"[..])
    );
    // Small to large and back.
    assert!(cache.replace_key("offer", &key, &large));
    assert_eq!(cache.get_key("offer", &key), Some(large.clone()));
    let other = Cache::new(tmp.path(), DEFAULT_LIMIT);
    assert_eq!(other.get_key("offer", &key), Some(large));
    assert_eq!(other.usage().entries, 1);
    assert!(cache.replace_key("offer", &key, b"third"));
    let other = Cache::new(tmp.path(), DEFAULT_LIMIT);
    assert_eq!(other.get_key("offer", &key).as_deref(), Some(&b"third"[..]));
    assert_eq!(other.usage().entries, 1);
    // Garbage collection keeps the last value.
    other.collect_garbage(DEFAULT_LIMIT);
    let other = Cache::new(tmp.path(), DEFAULT_LIMIT);
    assert_eq!(other.get_key("offer", &key).as_deref(), Some(&b"third"[..]));
}

/// A process that saw no entry still removes the one another process stored since, when its
/// replacement goes to the large files: a later reader gets the new value, not the packed one.
#[test]
fn a_replacement_removes_a_packed_value_this_process_never_saw() {
    let tmp = tempfile::tempdir().unwrap();
    let key = Key::of(&[b"offer"]);
    let large = vec![5; LARGE + 3];
    let a = Cache::new(tmp.path(), DEFAULT_LIMIT);
    assert_eq!(a.get_key("offer", &key), None);
    let b = Cache::new(tmp.path(), DEFAULT_LIMIT);
    assert!(b.replace_key("offer", &key, b"small"));
    assert!(a.replace_key("offer", &key, &large));
    let reader = Cache::new(tmp.path(), DEFAULT_LIMIT);
    assert_eq!(reader.get_key("offer", &key), Some(large));
}

/// A process whose index predates a replacement reads the old value and records its use: that
/// record does not bring the old value back for later readers.
#[test]
fn a_stale_reader_s_use_does_not_bring_a_replaced_value_back() {
    let tmp = tempfile::tempdir().unwrap();
    let key = Key::of(&[b"offer"]);
    // Another key in the same shard, to read the shard's index without reading `key`.
    let other = (0u32..)
        .map(|i| Key::of(&[&i.to_le_bytes()]))
        .find(|k| k.0[0] == key.0[0] && *k != key)
        .unwrap();
    let w = Cache::new(tmp.path(), DEFAULT_LIMIT);
    assert!(w.put_key("offer", &key, b"old"));
    age(&w, "offer", &key, 48);
    let stale = Cache::new(tmp.path(), DEFAULT_LIMIT);
    assert_eq!(stale.get_key("offer", &other), None);
    let w2 = Cache::new(tmp.path(), DEFAULT_LIMIT);
    assert!(w2.replace_key("offer", &key, b"new"));
    // Its own view is old; what it records must not be.
    assert_eq!(stale.get_key("offer", &key).as_deref(), Some(&b"old"[..]));
    let reader = Cache::new(tmp.path(), DEFAULT_LIMIT);
    assert_eq!(reader.get_key("offer", &key).as_deref(), Some(&b"new"[..]));
}

/// Entries stored during a batch are this process's at once and written when the last open
/// batch ends; a store with no batch open is written at once.
#[test]
fn a_batch_s_entries_are_written_when_the_last_batch_ends() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = Cache::new(tmp.path(), DEFAULT_LIMIT);
    let keys: Vec<Key> = (0..300u32).map(|i| Key::of(&[&i.to_le_bytes()])).collect();
    let outer = cache.batch();
    let inner = cache.batch();
    for (i, k) in keys.iter().enumerate() {
        assert!(cache.put_key("cl", k, &small(i as u32 % 50)));
        // Another kind: its shards are written with the first's, on the same threads.
        assert!(cache.put_key("std-ast", k, &small(i as u32 % 7)));
    }
    // A large entry is written at once.
    let large = vec![9; LARGE + 1];
    assert!(cache.put_key("cl", &Key::of(&[b"large"]), &large));
    for (i, k) in keys.iter().enumerate() {
        assert_eq!(cache.get_key("cl", k), Some(small(i as u32 % 50)));
    }
    let other = || Cache::new(tmp.path(), DEFAULT_LIMIT);
    assert_eq!(other().get_key("cl", &keys[0]), None);
    assert_eq!(other().get_key("cl", &Key::of(&[b"large"])), Some(large));
    drop(inner);
    assert_eq!(
        other().get_key("cl", &keys[0]),
        None,
        "another batch is open"
    );
    drop(outer);
    let reader = other();
    for (i, k) in keys.iter().enumerate() {
        assert_eq!(
            reader.get_key("cl", k),
            Some(small(i as u32 % 50)),
            "key {i}"
        );
        assert_eq!(
            reader.get_key("std-ast", k),
            Some(small(i as u32 % 7)),
            "key {i}"
        );
    }
    // No batch: at once.
    assert!(cache.put_key("cl", &Key::of(&[b"after"]), b"x"));
    assert_eq!(
        other().get_key("cl", &Key::of(&[b"after"])).as_deref(),
        Some(&b"x"[..])
    );
}

/// A replacement (small, or large, which removes the packed value) or garbage collection during a batch comes after the batch's
/// values of the shard: the last word is theirs, and nothing the batch held is lost.
#[test]
fn a_batch_keeps_the_order_of_replacements_removals_and_collection() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = Cache::new(tmp.path(), DEFAULT_LIMIT);
    let (a, b) = (Key::of(&[b"a"]), Key::of(&[b"b"]));
    // In `a`'s shard, which the collection rewrites (`a`'s replaced value is wasted space).
    let c = (0u32..)
        .map(|i| Key::of(&[&i.to_le_bytes()]))
        .find(|k| k.0[0] == a.0[0])
        .unwrap();
    let batch = cache.batch();
    assert!(cache.put_key("offer", &a, b"stored"));
    assert!(cache.replace_key("offer", &a, b"replaced"));
    assert!(cache.put_key("offer", &b, b"stored"));
    // To the large files: the packed value is removed.
    let large = vec![4; LARGE + 1];
    assert!(cache.replace_key("offer", &b, &large));
    assert!(cache.put_key("offer", &c, b"kept"));
    cache.collect_garbage(DEFAULT_LIMIT);
    drop(batch);
    let reader = Cache::new(tmp.path(), DEFAULT_LIMIT);
    assert_eq!(
        reader.get_key("offer", &a).as_deref(),
        Some(&b"replaced"[..])
    );
    assert_eq!(reader.get_key("offer", &b), Some(large));
    assert_eq!(reader.get_key("offer", &c).as_deref(), Some(&b"kept"[..]));
}

/// Many file entries asked for at once are what each is by itself: there, not there, or damaged,
/// which goes; and one not used for a while is marked used.
#[test]
fn file_entries_are_handed_out_together() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = Cache::new(&tmp.path().join("cache"), DEFAULT_LIMIT);
    let src = tmp.path().join("std.o");
    std::fs::write(&src, b"object bytes").unwrap();
    let keys: Vec<Key> = (1..=5).map(|n| Key([n; 32])).collect();
    let [good, old, damaged, gone] = [0, 1, 2, 4].map(|i| {
        assert!(cache.put_file("std", &keys[i], &src));
        files::path(&cache.files_dir("std"), &keys[i])
    });
    let hour = Duration::from_secs(60 * 60);
    let side = std::fs::File::options()
        .write(true)
        .open(files::sidecar(&old))
        .unwrap();
    side.set_modified(SystemTime::now() - hour).unwrap();
    drop(side);
    std::fs::write(&damaged, b"object bytez").unwrap();
    let looked = keys.iter().map(|k| cache.look("std", k)).collect();
    // Collected between the two halves.
    std::fs::remove_file(&gone).unwrap();
    let paths = cache.paths_of("std", &keys, looked);
    // That one was found fresh, so it was in nobody's way: its user finds it gone.
    let want = [Some(good), Some(old.clone()), None, None, Some(gone)];
    assert_eq!(paths, want);
    assert!(!damaged.exists());
    let used = std::fs::metadata(files::sidecar(&old)).and_then(|m| m.modified());
    assert!(used.unwrap().elapsed().unwrap() < hour / 2);
}

/// An entry that isn't there is a miss at once, without the lock: a build asks for two thousand such
/// std functions, and took the lock for each.
#[test]
fn asking_for_file_entries_that_are_not_there_takes_no_lock() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = Cache::new(&tmp.path().join("cache"), DEFAULT_LIMIT);
    let src = tmp.path().join("std.o");
    std::fs::write(&src, b"object bytes").unwrap();
    let keys: Vec<Key> = (1..=3).map(|n| Key([n; 32])).collect();
    assert!(cache.put_file("std", &keys[0], &src));
    // Taking the lock makes its file.
    let lock = cache.files_dir("std").with_extension("lock");
    std::fs::remove_file(&lock).unwrap();
    let looked = keys.iter().map(|k| cache.look("std", k)).collect();
    let there = files::path(&cache.files_dir("std"), &keys[0]);
    assert_eq!(
        cache.paths_of("std", &keys, looked),
        [Some(there), None, None]
    );
    assert_eq!(cache.path_of("std", &keys[1]), None);
    assert!(!lock.exists());
    // One with half its files is looked at under it, and goes.
    let half = files::path(&cache.files_dir("std"), &keys[2]);
    std::fs::create_dir_all(half.parent().unwrap()).unwrap();
    std::fs::write(files::sidecar(&half), b"no object").unwrap();
    assert_eq!(cache.path_of("std", &keys[2]), None);
    assert!(lock.exists() && !files::sidecar(&half).exists());
}
