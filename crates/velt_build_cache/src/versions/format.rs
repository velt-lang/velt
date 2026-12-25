//! A file of versions. All numbers are little-endian; `u32` unless noted.
//!
//! - Header, [`HEADER`] bytes: [`MAGIC`]; the scope's key (32); the head's length and the code's
//!   (`u64` each); how many texts, bytes of texts, pairs, functions, versions, words and uses
//!   there are; BLAKE3 (32) of everything before it and of the head.
//! - Head, its sections in this order:
//!   - texts: where each ends (from the first's start), then their bytes. Every name, question,
//!     answer and fact is here once and is named by its number.
//!   - pairs: (question, answer), each once.
//!   - functions: (name, first version, how many), sorted by the names' bytes.
//!   - versions, [`VERSION`] bytes each: its identity (16), its code's checksum (16), its code's
//!     start (`u64`) and length, its first word, how many words, and when it was last used
//!     (minutes since 1970).
//!   - words: each version's record. Its signature, its frame + 1 or 0, calls (count, texts),
//!     how many passes, and for each: asked (count, pairs), told (count, texts).
//!   - uses, [`USE`] bytes each: the identity of a version of another file (16) and when it was
//!     used.
//! - The code of each version, one after the other.
//!
//! A reader takes nothing for granted: a number that points nowhere is `None`, whatever the
//! checksum says.

use crate::Key;

/// Changes with the format.
pub(super) const MAGIC: [u8; 8] = *b"veltfnv1";
pub(super) const HEADER: usize = SUMMED + 32;
/// The header without its checksum.
const SUMMED: usize = 8 + 32 + 16 + 4 * COUNTS;
const COUNTS: usize = 7;
pub(super) const VERSION: usize = 16 + 16 + 8 + 4 * 4;
pub(super) const USE: usize = 16 + 4;

/// The sections' sizes, as the header has them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Counts {
    pub texts: u32,
    pub text_bytes: u32,
    pub pairs: u32,
    pub functions: u32,
    pub versions: u32,
    pub words: u32,
    pub uses: u32,
}

/// Where each section of a head starts.
#[derive(Clone, Copy, Debug)]
pub(super) struct Sections {
    pub text_ends: usize,
    pub text_bytes: usize,
    pub pairs: usize,
    pub functions: usize,
    pub versions: usize,
    pub words: usize,
    pub uses: usize,
}

impl Counts {
    fn all(&self) -> [u32; COUNTS] {
        let c = self;
        [
            c.texts,
            c.text_bytes,
            c.pairs,
            c.functions,
            c.versions,
            c.words,
            c.uses,
        ]
    }

    /// The sections, and the length of the head they make (in `u64`, so that no count overflows).
    pub fn sections(&self) -> Option<(Sections, u64)> {
        let mut at = 0u64;
        let mut section = |count: u32, size: usize| {
            let start = at;
            at += u64::from(count) * size as u64;
            usize::try_from(start).ok()
        };
        let sections = Sections {
            text_ends: section(self.texts, 4)?,
            text_bytes: section(self.text_bytes, 1)?,
            pairs: section(self.pairs, 8)?,
            functions: section(self.functions, 12)?,
            versions: section(self.versions, VERSION)?,
            words: section(self.words, 4)?,
            uses: section(self.uses, USE)?,
        };
        Some((sections, at))
    }
}

/// What a header says, once it is a header of this format.
pub(super) struct Header {
    pub scope: [u8; 32],
    pub head: u64,
    pub code: u64,
    pub counts: Counts,
}

impl Header {
    /// The header's bytes, for `head`.
    pub fn encode(&self, head: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER);
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&self.scope);
        out.extend_from_slice(&self.head.to_le_bytes());
        out.extend_from_slice(&self.code.to_le_bytes());
        for n in self.counts.all() {
            out.extend_from_slice(&n.to_le_bytes());
        }
        let sum = checksum(&[&out, head]);
        out.extend_from_slice(&sum);
        out
    }

    pub fn decode(bytes: &[u8]) -> Option<Header> {
        if bytes.len() < HEADER || bytes[..8] != MAGIC {
            return None;
        }
        let mut n = [0; COUNTS];
        for (i, n) in n.iter_mut().enumerate() {
            *n = u32_at(bytes, 56 + 4 * i)?;
        }
        let [texts, text_bytes, pairs, functions, versions, words, uses] = n;
        Some(Header {
            scope: bytes.get(8..40)?.try_into().ok()?,
            head: u64_at(bytes, 40)?,
            code: u64_at(bytes, 48)?,
            counts: Counts {
                texts,
                text_bytes,
                pairs,
                functions,
                versions,
                words,
                uses,
            },
        })
    }

    /// Is `head` the one that `bytes`, this header, was written with?
    pub fn is_of(bytes: &[u8], head: &[u8]) -> bool {
        let summed = bytes.get(..SUMMED);
        summed.is_some_and(|b| bytes.get(SUMMED..HEADER) == Some(&checksum(&[b, head])))
    }
}

fn checksum(parts: &[&[u8]]) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    for p in parts {
        h.update(p);
    }
    *h.finalize().as_bytes()
}

/// The first half of BLAKE3 of `bytes`: a version's code's checksum.
pub(super) fn short_checksum(bytes: &[u8]) -> [u8; 16] {
    first_half(blake3::hash(bytes).as_bytes())
}

pub(super) fn first_half(hash: &[u8; 32]) -> [u8; 16] {
    let mut out = [0; 16];
    out.copy_from_slice(&hash[..16]);
    out
}

pub(super) fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let b = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(b.try_into().ok()?))
}

pub(super) fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    let b = bytes.get(at..at.checked_add(8)?)?;
    Some(u64::from_le_bytes(b.try_into().ok()?))
}

/// The directory of `scope` below the kind's own files.
pub(super) fn scope_dir(own: &std::path::Path, scope: &Key) -> std::path::PathBuf {
    own.join(scope.hex())
}
