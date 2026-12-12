//! A shard's index (`<nn>.idx`, pack.rs) as a reader finds its entries, at a cost that does not
//! grow with the cache.
//!
//! Garbage collection writes an index sorted: a header record, then one record per entry, in the
//! order of their keys. Records appended after it (values stored or used since) follow, in the
//! order they were written. A reader reads the index once (one read of the file, as before), puts
//! the later records in a map (`Index::tail`), and finds a key's sorted record by a binary search
//! of the bytes read: a build that reads a few hundred entries from a cache of hundreds of
//! thousands compares a few thousand keys, instead of hashing every record into a map.
//!
//! The header is a record of the length that removes an entry, under a key no digest has, so a
//! `velt` that reads the whole index (one before the sorted index, or `read_index` here) skips it;
//! an index without it (written by such a `velt`) is all later records.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::path::Path;

use crate::pack::{Entry, GONE, RECORD};
use crate::LARGE;

/// The header's key.
pub(crate) const SORTED: [u8; 32] = *b"velt build cache: sorted index\0\0";

/// Entries by key. Keys are digests already: hashed by a few multiplications, not SipHash.
pub(crate) type Entries = HashMap<[u8; 32], Entry, BuildHasherDefault<KeyHasher>>;

/// The hasher of [`Entries`]: the key's four words mixed (the first byte is the shard's).
#[derive(Default)]
pub(crate) struct KeyHasher(u64);

impl Hasher for KeyHasher {
    fn write(&mut self, bytes: &[u8]) {
        for w in bytes.chunks(8) {
            let mut word = [0; 8];
            word[..w.len()].copy_from_slice(w);
            let w = u64::from_le_bytes(word);
            self.0 = (self.0.rotate_left(5) ^ w).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
        }
    }

    /// The length a slice's hash starts with: always 32 here.
    fn write_usize(&mut self, _: usize) {}

    fn finish(&self) -> u64 {
        self.0
    }
}

/// A shard's index as this process knows it.
#[derive(Default)]
pub(crate) struct Index {
    /// The header and the sorted records, as read (empty without a header).
    bytes: Vec<u8>,
    /// Sorted records after the header (record 0); none without a header.
    sorted: u64,
    /// The last of the records after the sorted ones, by key (removals too: they hide a sorted
    /// record), and what this process stored, used or forgot since.
    tail: Entries,
    /// The file was all sorted records when read (garbage collection need not sort it).
    sorted_only: bool,
}

impl Index {
    /// The index at `path` as it is now (later appends by other processes are not seen: misses).
    pub(crate) fn open(path: &Path) -> Index {
        let Ok(mut bytes) = std::fs::read(path) else {
            return Index::default();
        };
        let records = (bytes.len() / RECORD) as u64;
        let header = records > 0 && bytes[..32] == SORTED;
        let (start, sorted) = match header {
            true => (1, decode(first(&bytes)).offset.min(records - 1)),
            false => (0, 0),
        };
        let from = ((start + sorted) as usize) * RECORD;
        let mut tail = Entries::default();
        fold(&mut tail, &bytes[from..]);
        bytes.truncate(from);
        Index {
            bytes,
            sorted,
            sorted_only: header && from as u64 == records * RECORD as u64,
            tail,
        }
    }

    /// `key`'s entry, if it has one.
    pub(crate) fn get(&self, key: &[u8; 32]) -> Option<Entry> {
        let later = self.tail.get(key).copied();
        let entry = match (later, self.find_sorted(key)) {
            // A record below the sorted one is a stale reader's touch of a value replaced since.
            (Some(l), Some(s)) if s.offset > l.offset => s,
            (Some(l), _) => l,
            (None, s) => s?,
        };
        // Removed entries, and damaged records: packed values are under `LARGE` bytes.
        ((entry.len as usize) < LARGE).then_some(entry)
    }

    /// Record `entry` as `key`'s: this process stored or used it.
    pub(crate) fn insert(&mut self, key: [u8; 32], entry: Entry) {
        self.tail.insert(key, entry);
    }

    /// Forget `key`'s entry (its value failed its check, or it was removed).
    pub(crate) fn forget(&mut self, key: [u8; 32]) {
        let gone = Entry {
            offset: u64::MAX,
            len: GONE,
            check: 0,
            time: 0,
        };
        self.tail.insert(key, gone);
    }

    /// Whether the file was all sorted records when read.
    pub(crate) fn sorted_only(&self) -> bool {
        self.sorted_only
    }

    /// The sorted record of `key`, by a binary search of the bytes read.
    fn find_sorted(&self, key: &[u8; 32]) -> Option<Entry> {
        let records = self.bytes.get(RECORD..)?.as_chunks::<RECORD>().0;
        let records = &records[..(self.sorted as usize).min(records.len())];
        let i = records.binary_search_by(|r| r[..32].cmp(key)).ok()?;
        Some(decode(&records[i]))
    }
}

/// An index sorted by key: the header, then `entries`'s records in the order of their keys.
pub(crate) fn sorted(entries: &mut [([u8; 32], Entry)]) -> Vec<u8> {
    entries.sort_unstable_by_key(|(key, _)| *key);
    let mut out = Vec::with_capacity((entries.len() + 1) * RECORD);
    let header = Entry {
        offset: entries.len() as u64,
        len: GONE,
        check: 0,
        time: 0,
    };
    encode(&mut out, &SORTED, &header);
    for (key, e) in entries.iter() {
        encode(&mut out, key, e);
    }
    out
}

/// The entries of an index file (the last record of each key), `None` if it cannot be read.
pub(crate) fn read_index(path: &Path) -> Option<Entries> {
    let bytes = std::fs::read(path).ok()?;
    let mut entries = Entries::with_capacity_and_hasher(bytes.len() / RECORD, Default::default());
    fold(&mut entries, &bytes);
    // Removed entries (and the header), and damaged records: packed values are under `LARGE`
    // bytes.
    entries.retain(|_, e| (e.len as usize) < LARGE);
    Some(entries)
}

/// Add `bytes`'s records to `entries`, in order: a key's last record wins, unless it is below
/// the one before.
fn fold(entries: &mut Entries, bytes: &[u8]) {
    for r in bytes.as_chunks::<RECORD>().0 {
        let entry = decode(r);
        // Zeroed past its key by a crash (writes are not synced): no record, and the key's
        // earlier one stands. No value has check 0 and length 0 ([`crate::checksum`]).
        if entry.len == 0 && entry.check == 0 {
            continue;
        }
        let mut key = [0; 32];
        key.copy_from_slice(&r[..32]);
        // Values are appended, so a record below its key's last one is a stale reader's touch
        // of a value replaced since (until garbage collection rewrites the shard).
        match entries.entry(key) {
            std::collections::hash_map::Entry::Occupied(mut o) => {
                if entry.offset >= o.get().offset {
                    o.insert(entry);
                }
            }
            std::collections::hash_map::Entry::Vacant(v) => {
                v.insert(entry);
            }
        }
    }
}

/// The first record of `bytes` (at least one record long).
fn first(bytes: &[u8]) -> &[u8; RECORD] {
    bytes
        .as_chunks::<RECORD>()
        .0
        .first()
        .unwrap_or(&[0; RECORD])
}

fn decode(r: &[u8; RECORD]) -> Entry {
    let word = |at: usize| u64::from_le_bytes(r[at..at + 8].try_into().unwrap_or_default());
    let half = |at: usize| u32::from_le_bytes(r[at..at + 4].try_into().unwrap_or_default());
    Entry {
        offset: word(32),
        len: half(40),
        check: word(44),
        time: half(52),
    }
}

pub(crate) fn encode(out: &mut Vec<u8>, key: &[u8; 32], e: &Entry) {
    out.extend_from_slice(key);
    out.extend_from_slice(&e.offset.to_le_bytes());
    out.extend_from_slice(&e.len.to_le_bytes());
    out.extend_from_slice(&e.check.to_le_bytes());
    out.extend_from_slice(&e.time.to_le_bytes());
}

#[cfg(test)]
#[path = "index_tests.rs"]
mod tests;
