use std::path::{Path, PathBuf};

use super::*;
use crate::pack::SHARDS;
use crate::{Cache, Key, DEFAULT_LIMIT};

fn key(i: u32) -> Key {
    Key::of(&[&i.to_le_bytes()])
}

fn value(i: u32) -> Vec<u8> {
    vec![i as u8; 50 + (i % 100) as usize]
}

fn indexes(root: &Path) -> Vec<PathBuf> {
    let dir = root.join(crate::LAYOUT).join("cl");
    (0..SHARDS)
        .map(|n| dir.join(format!("{n:02}.idx")))
        .filter(|p| p.exists())
        .collect()
}

/// A cache of `n` entries whose indexes garbage collection has sorted.
fn sorted_cache(root: &Path, n: u32) -> Cache {
    let cache = Cache::new(root, DEFAULT_LIMIT);
    for i in 0..n {
        assert!(cache.put_key("cl", &key(i), &value(i)));
    }
    cache.collect_garbage(DEFAULT_LIMIT);
    cache
}

#[test]
fn collection_sorts_each_index_and_a_reader_searches_it_in_place() {
    let tmp = tempfile::tempdir().unwrap();
    sorted_cache(tmp.path(), 2000);
    let paths = indexes(tmp.path());
    assert_eq!(paths.len(), SHARDS);
    for path in &paths {
        // The header, then the shard's records in the order of their keys, nothing after them.
        let index = Index::open(path);
        assert!(index.sorted_only(), "{path:?}");
        assert!(
            index.tail.is_empty(),
            "{path:?}: {} later records",
            index.tail.len()
        );
        let bytes = std::fs::read(path).unwrap();
        let records = bytes.as_chunks::<RECORD>().0;
        assert_eq!(records[0][..32], SORTED);
        assert_eq!(records.len() as u64, index.sorted + 1);
        assert!(records[1..].is_sorted_by_key(|r| <[u8; 32]>::try_from(&r[..32]).unwrap()));
    }
    // Another process finds every entry; a whole read of the index skips the header.
    let other = Cache::new(tmp.path(), DEFAULT_LIMIT);
    for i in 0..2000 {
        assert_eq!(other.get_key("cl", &key(i)), Some(value(i)), "entry {i}");
    }
    assert_eq!(other.get_key("cl", &key(5000)), None);
    assert_eq!(other.usage().entries, 2000);
    // A second collection leaves the sorted indexes as they are.
    let before: Vec<_> = paths.iter().map(|p| std::fs::read(p).unwrap()).collect();
    other.collect_garbage(DEFAULT_LIMIT);
    let after: Vec<_> = paths.iter().map(|p| std::fs::read(p).unwrap()).collect();
    assert!(before == after);
}

#[test]
fn entries_stored_after_a_sort_are_found_beside_it() {
    let tmp = tempfile::tempdir().unwrap();
    sorted_cache(tmp.path(), 500);
    let writer = Cache::new(tmp.path(), DEFAULT_LIMIT);
    for i in 500..600 {
        assert!(writer.put_key("cl", &key(i), &value(i)));
    }
    // A replacement of a sorted entry is a later record, which wins.
    assert!(writer.replace_key("cl", &key(7), b"seven again"));
    assert_eq!(
        writer.get_key("cl", &key(7)).as_deref(),
        Some(&b"seven again"[..])
    );
    let reader = Cache::new(tmp.path(), DEFAULT_LIMIT);
    for i in (0..600).filter(|&i| i != 7) {
        assert_eq!(reader.get_key("cl", &key(i)), Some(value(i)), "entry {i}");
    }
    assert_eq!(
        reader.get_key("cl", &key(7)).as_deref(),
        Some(&b"seven again"[..])
    );
    assert_eq!(reader.usage().entries, 600);
    // The next collection sorts the later records in.
    reader.collect_garbage(DEFAULT_LIMIT);
    assert!(indexes(tmp.path())
        .iter()
        .all(|p| Index::open(p).sorted_only()));
    let last = Cache::new(tmp.path(), DEFAULT_LIMIT);
    assert_eq!(
        last.get_key("cl", &key(7)).as_deref(),
        Some(&b"seven again"[..])
    );
    assert_eq!(last.get_key("cl", &key(599)), Some(value(599)));
}

#[test]
fn a_sorted_index_cut_short_still_finds_the_rest() {
    let tmp = tempfile::tempdir().unwrap();
    sorted_cache(tmp.path(), 1000);
    // The header counts one record more than the file holds (a crash cut the last one).
    let path = &indexes(tmp.path())[3];
    let bytes = std::fs::read(path).unwrap();
    let records = bytes.len() / RECORD;
    assert!(records > 3, "{records} records");
    let cut = &bytes[..(records - 1) * RECORD + RECORD / 2];
    std::fs::write(path, cut).unwrap();
    let lost = <[u8; 32]>::try_from(&bytes[(records - 1) * RECORD..][..32]).unwrap();
    let index = Index::open(path);
    assert_eq!(index.sorted, records as u64 - 2);
    let kept = <[u8; 32]>::try_from(&bytes[RECORD..][..32]).unwrap();
    assert!(index.get(&kept).is_some());
    assert_eq!(index.get(&lost), None);
    // Every other entry of the cache is still there.
    let other = Cache::new(tmp.path(), DEFAULT_LIMIT);
    let found = (0..1000)
        .filter(|&i| other.get_key("cl", &key(i)).is_some())
        .count();
    assert_eq!(found, 999);
}

#[test]
fn a_record_after_the_sorted_ones_hides_or_keeps_them_by_offset() {
    let at = |offset| Entry {
        offset,
        len: 5,
        check: 1,
        time: 0,
    };
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("00.idx");
    let (a, b) = ([1; 32], [2; 32]);
    let mut idx = sorted(&mut [(b, at(100)), (a, at(10))]);
    // A later record of `a` above its sorted one (a replacement) wins; one of `b` below it (a
    // stale reader's use of a value replaced since) does not.
    encode(&mut idx, &a, &at(200));
    encode(&mut idx, &b, &at(50));
    std::fs::write(&path, &idx).unwrap();
    let index = Index::open(&path);
    assert_eq!(index.sorted, 2);
    assert!(!index.sorted_only());
    assert_eq!(index.get(&a), Some(at(200)));
    assert_eq!(index.get(&b), Some(at(100)));
    assert_eq!(read_index(&path).unwrap().len(), 2);
    // A removal after the sorted record hides it.
    let gone = Entry {
        offset: 300,
        len: GONE,
        check: 0,
        time: 0,
    };
    encode(&mut idx, &a, &gone);
    std::fs::write(&path, &idx).unwrap();
    assert_eq!(Index::open(&path).get(&a), None);
    assert_eq!(read_index(&path).unwrap().len(), 1);
}

#[test]
fn a_sorted_entry_replaced_by_a_large_one_is_not_read_back_in_this_process() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = sorted_cache(tmp.path(), 200);
    // A large value is a file entry: the packed one is removed (`Index::forget` hides the
    // sorted record), and the file is read back, not the stale packed value. Several keys, so
    // that some sorted records point past the start of their pack.
    let large = vec![9u8; crate::LARGE + 10];
    for i in 0..40 {
        // Read once, so this process's index is open with the sorted record in it.
        assert_eq!(cache.get_key("cl", &key(i)), Some(value(i)));
        assert!(cache.replace_key("cl", &key(i), &large));
        let got = cache.get_key("cl", &key(i));
        assert_eq!(got, Some(large.clone()), "entry {i}, this process");
    }
    let other = Cache::new(tmp.path(), DEFAULT_LIMIT);
    for i in 0..40 {
        let got = other.get_key("cl", &key(i));
        assert_eq!(got, Some(large.clone()), "entry {i}, another process");
    }
}

#[test]
fn an_index_of_no_entries_is_not_rewritten_by_each_collection() {
    let tmp = tempfile::tempdir().unwrap();
    let cache = sorted_cache(tmp.path(), 300);
    // A cutoff in the future removes every entry: each index is a header alone.
    let packs = cache.packs("cl");
    for n in 0..SHARDS {
        packs.compact(n, u32::MAX).unwrap();
    }
    let path = &indexes(tmp.path())[0];
    assert_eq!(std::fs::metadata(path).unwrap().len(), RECORD as u64);
    for n in 0..SHARDS {
        assert!(!packs.compact(n, 0).unwrap(), "shard {n} rewritten again");
    }
}
