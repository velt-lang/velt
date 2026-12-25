//! Writing a file of versions (format.rs).

use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::path::Path;

use super::format::{self, Counts, Header};
use super::Version;
use crate::{files, Key};

/// Versions on their way into one file of a scope.
#[derive(Default)]
pub struct Writer {
    texts: HashMap<Vec<u8>, u32>,
    text_ends: Vec<u32>,
    text_bytes: Vec<u8>,
    pairs: HashMap<(u32, u32), u32>,
    pair_list: Vec<(u32, u32)>,
    /// The versions of each function, by the function's text.
    functions: HashMap<u32, Vec<Written>>,
    ids: std::collections::HashSet<[u8; 16]>,
    words: Vec<u32>,
    /// The code of the versions, one after the other; empty where whoever writes the file has it
    /// (`add_known`).
    code: Vec<u8>,
    /// The length of all versions' code.
    code_len: u64,
    uses: Vec<([u8; 16], u32)>,
    /// A number no longer fits: nothing is written.
    full: bool,
}

struct Written {
    id: [u8; 16],
    sum: [u8; 16],
    code: (u64, u32),
    words: (u32, u32),
    used: u32,
}

impl Writer {
    pub fn new() -> Writer {
        Writer::default()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty() && self.uses.is_empty()
    }

    /// Keep `version`, made now. One with the function and the answers of an earlier one is that
    /// one, and is left out.
    pub fn add(&mut self, version: &Version) {
        self.add_used(version, crate::minutes(std::time::SystemTime::now()));
    }

    /// [`Self::add`] of a version last used at `used` (minutes since 1970).
    pub(super) fn add_used(&mut self, version: &Version, used: u32) {
        let code = (format::short_checksum(version.code), version.code.len());
        if self.add_known(version, used, code) {
            self.code.extend_from_slice(version.code);
        }
    }

    /// [`Self::add_used`] of a version whose code (its checksum and length) comes when the file is
    /// written ([`Self::write_into`]), in the order the versions were added. Whether it is new.
    pub(super) fn add_known(
        &mut self,
        version: &Version,
        used: u32,
        (sum, len): ([u8; 16], usize),
    ) -> bool {
        let id = identity(version);
        if !self.ids.insert(id) {
            return false;
        }
        let function = self.text(version.function);
        let first = self.words.len();
        let mut words = vec![self.text(version.signature)];
        words.push(version.frame.map_or(0, |f| self.text(f).saturating_add(1)));
        words.push(count(version.calls.len()));
        words.extend(version.calls.iter().map(|c| self.text(c)));
        words.push(count(version.passes.len()));
        for pass in &version.passes {
            words.push(count(pass.asked.len()));
            words.extend(pass.asked.iter().map(|&(q, a)| self.pair(q, a)));
            words.push(count(pass.told.len()));
            words.extend(pass.told.iter().map(|t| self.text(t)));
        }
        self.words.extend_from_slice(&words);
        let written = Written {
            id,
            sum,
            code: (self.code_len, count(len)),
            words: (count(first), count(words.len())),
            used,
        };
        self.code_len += len as u64;
        self.functions.entry(function).or_default().push(written);
        self.full |= [
            self.words.len(),
            self.text_bytes.len(),
            len,
            self.text_ends.len(),
        ]
        .into_iter()
        .any(|n| n >= u32::MAX as usize);
        true
    }

    /// Note that a version of another file was used at `used` (`Kept::note_uses`).
    pub(super) fn used(&mut self, id: [u8; 16], used: u32) {
        self.uses.push((id, used));
    }

    fn text(&mut self, bytes: &[u8]) -> u32 {
        if let Some(&n) = self.texts.get(bytes) {
            return n;
        }
        let n = count(self.text_ends.len());
        self.text_bytes.extend_from_slice(bytes);
        self.text_ends.push(count(self.text_bytes.len()));
        self.texts.insert(bytes.to_vec(), n);
        n
    }

    fn pair(&mut self, question: &[u8], answer: &[u8]) -> u32 {
        let pair = (self.text(question), self.text(answer));
        let next = count(self.pair_list.len());
        *self.pairs.entry(pair).or_insert_with(|| {
            self.pair_list.push(pair);
            next
        })
    }

    /// The file's header and head. `None` when it is too large for the format.
    pub(super) fn encode(&self, scope: &Key) -> Option<Vec<u8>> {
        if self.full {
            return None;
        }
        let mut functions: Vec<(&[u8], u32, &Vec<Written>)> = (self.texts.iter())
            .filter_map(|(name, n)| Some((name.as_slice(), *n, self.functions.get(n)?)))
            .collect();
        functions.sort_unstable_by_key(|f| f.0);
        let counts = Counts {
            texts: count(self.text_ends.len()),
            text_bytes: count(self.text_bytes.len()),
            pairs: count(self.pair_list.len()),
            functions: count(functions.len()),
            versions: count(self.ids.len()),
            words: count(self.words.len()),
            uses: count(self.uses.len()),
        };
        let (_, len) = counts.sections()?;
        let mut head = Vec::with_capacity(usize::try_from(len).ok()?);
        let mut put = |n: u32| head.extend_from_slice(&n.to_le_bytes());
        self.text_ends.iter().for_each(|&n| put(n));
        head.extend_from_slice(&self.text_bytes);
        let mut put = |n: u32| head.extend_from_slice(&n.to_le_bytes());
        for &(q, a) in &self.pair_list {
            put(q);
            put(a);
        }
        let mut first = 0;
        for (_, name, versions) in &functions {
            put(*name);
            put(first);
            put(count(versions.len()));
            first += count(versions.len());
        }
        for v in functions.iter().flat_map(|f| f.2) {
            head.extend_from_slice(&v.id);
            head.extend_from_slice(&v.sum);
            head.extend_from_slice(&v.code.0.to_le_bytes());
            for n in [v.code.1, v.words.0, v.words.1, v.used] {
                head.extend_from_slice(&n.to_le_bytes());
            }
        }
        for n in &self.words {
            head.extend_from_slice(&n.to_le_bytes());
        }
        for (id, used) in &self.uses {
            head.extend_from_slice(id);
            head.extend_from_slice(&used.to_le_bytes());
        }
        debug_assert_eq!(head.len() as u64, len);
        let header = Header {
            scope: scope.0,
            head: len,
            code: self.code_len,
            counts,
        };
        let mut out = header.encode(&head);
        out.extend_from_slice(&head);
        Some(out)
    }

    /// The versions' code, where [`Self::add`] took it.
    #[cfg(test)]
    pub(super) fn code(&self) -> &[u8] {
        &self.code
    }

    /// [`Self::write_with`] of the code the versions were added with.
    pub(super) fn write_into(&self, dir: &Path, scope: &Key) -> Option<String> {
        self.write_with(dir, scope, |f| f.write_all(&self.code))
    }

    /// Write the file into the scope's directory `dir`, beside and renamed; `code` writes the
    /// versions' code. Its name is a hash of its head, which has the code's checksums, so builds
    /// that made the same write one file. Gives the name; `None` when there was nothing to write or
    /// it could not be written.
    pub(super) fn write_with(
        &self,
        dir: &Path,
        scope: &Key,
        code: impl FnOnce(&mut File) -> std::io::Result<()>,
    ) -> Option<String> {
        if self.is_empty() {
            return None;
        }
        let head = self.encode(scope)?;
        let name = format!("{}.{EXTENSION}", Key::of(&[&head]).hex());
        files::write_atomically_with(&dir.join(&name), |f| {
            f.write_all(&head)?;
            code(f)
        })
        .ok()?;
        Some(name)
    }
}

pub(super) const EXTENSION: &str = "fnv";

/// A count in the file; one that doesn't fit is noticed at the end of `add_used`.
fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// What makes a version the one it is: the function and what it asked, with the answers.
fn identity(version: &Version) -> [u8; 16] {
    let mut h = blake3::Hasher::new();
    let mut part = |bytes: &[u8]| {
        h.update(&(bytes.len() as u64).to_le_bytes());
        h.update(bytes);
    };
    part(version.function);
    for pass in &version.passes {
        part(&(pass.asked.len() as u64).to_le_bytes());
        for (question, answer) in &pass.asked {
            part(question);
            part(answer);
        }
    }
    format::first_half(h.finalize().as_bytes())
}
