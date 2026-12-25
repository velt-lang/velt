//! Writing a file of versions (format.rs).

use std::fs::File;
use std::io::Write;
use std::path::Path;

use rustc_hash::{FxHashMap, FxHashSet};

use super::format::{self, Counts, Header};
use super::Version;
use crate::{files, Key};

/// Versions on their way into one file of a scope.
///
/// Many versions name the same texts and ask the same questions: whoever has them by number gives
/// each to the writer once ([`Writer::text`], [`Writer::pair`]) and versions by those numbers
/// ([`Writer::add_numbered`]).
#[derive(Default)]
pub struct Writer {
    texts: FxHashMap<Vec<u8>, u32>,
    /// A checksum of each text, which stands for it in the versions' identities.
    text_sums: Vec<[u8; 16]>,
    text_ends: Vec<u32>,
    text_bytes: Vec<u8>,
    pairs: FxHashMap<(u32, u32), u32>,
    pair_list: Vec<(u32, u32)>,
    pair_sums: Vec<[u8; 16]>,
    /// The versions of each function, by the function's text.
    functions: FxHashMap<u32, Vec<Written>>,
    ids: FxHashSet<[u8; 16]>,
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

/// A text a [`Writer`] has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Text(u32);

/// A question with its answer that a [`Writer`] has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Pair(u32);

/// A [`Version`] of one pass, by a [`Writer`]'s numbers.
#[derive(Clone, Copy, Debug)]
pub struct Numbered<'a> {
    pub function: Text,
    pub asked: &'a [Pair],
    pub told: &'a [Text],
    pub calls: &'a [Text],
    pub signature: Text,
    pub frame: Option<Text>,
    pub code: &'a [u8],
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
        code: ([u8; 16], usize),
    ) -> bool {
        let texts = |w: &mut Writer, all: &[&[u8]]| all.iter().map(|t| w.text(t)).collect();
        let calls: Vec<Text> = texts(self, &version.calls);
        let mut passes: Vec<(Vec<Pair>, Vec<Text>)> = vec![];
        for pass in &version.passes {
            let pair = |&(q, a): &(&[u8], &[u8])| {
                let (question, answer) = (self.text(q), self.text(a));
                self.pair(question, answer)
            };
            let asked = pass.asked.iter().map(pair).collect();
            passes.push((asked, texts(self, &pass.told)));
        }
        let passes: Vec<_> = passes.iter().map(|(a, t)| (&a[..], &t[..])).collect();
        let function = self.text(version.function);
        let signature = self.text(version.signature);
        let frame = version.frame.map(|f| self.text(f));
        self.put(function, &passes, &calls, (signature, frame), (code, used))
    }

    /// [`Self::add`] of a version by numbers.
    pub fn add_numbered(&mut self, v: &Numbered) {
        let code = (format::short_checksum(v.code), v.code.len());
        let now = crate::minutes(std::time::SystemTime::now());
        let outside = (v.signature, v.frame);
        let pass = [(v.asked, v.told)];
        if self.put(v.function, &pass, v.calls, outside, (code, now)) {
            self.code.extend_from_slice(v.code);
        }
    }

    fn put(
        &mut self,
        function: Text,
        passes: &[(&[Pair], &[Text])],
        calls: &[Text],
        (signature, frame): (Text, Option<Text>),
        ((sum, len), used): (([u8; 16], usize), u32),
    ) -> bool {
        let id = self.identity(function, passes);
        if !self.ids.insert(id) {
            return false;
        }
        let first = self.words.len();
        self.words.push(signature.0);
        self.words.push(frame.map_or(0, |f| f.0.saturating_add(1)));
        self.words.push(count(calls.len()));
        self.words.extend(calls.iter().map(|c| c.0));
        self.words.push(count(passes.len()));
        for (asked, told) in passes {
            self.words.push(count(asked.len()));
            self.words.extend(asked.iter().map(|p| p.0));
            self.words.push(count(told.len()));
            self.words.extend(told.iter().map(|t| t.0));
        }
        let written = Written {
            id,
            sum,
            code: (self.code_len, count(len)),
            words: (count(first), count(self.words.len() - first)),
            used,
        };
        self.code_len += len as u64;
        self.functions.entry(function.0).or_default().push(written);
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

    /// What makes a version the one it is: the function and what it asked, with the answers.
    fn identity(&self, function: Text, passes: &[(&[Pair], &[Text])]) -> [u8; 16] {
        let mut all = Vec::with_capacity(32 + 24 * passes.len());
        all.extend_from_slice(&self.text_sums[function.0 as usize]);
        for (asked, _) in passes {
            all.extend_from_slice(&(asked.len() as u64).to_le_bytes());
            for pair in *asked {
                all.extend_from_slice(&self.pair_sums[pair.0 as usize]);
            }
        }
        format::short_checksum(&all)
    }

    /// Note that a version of another file was used at `used` (`Kept::note_uses`).
    pub(super) fn used(&mut self, id: [u8; 16], used: u32) {
        self.uses.push((id, used));
    }

    /// `bytes`, by number.
    pub fn text(&mut self, bytes: &[u8]) -> Text {
        if let Some(&n) = self.texts.get(bytes) {
            return Text(n);
        }
        let n = count(self.text_ends.len());
        self.text_bytes.extend_from_slice(bytes);
        self.text_ends.push(count(self.text_bytes.len()));
        self.text_sums.push(format::short_checksum(bytes));
        self.texts.insert(bytes.to_vec(), n);
        Text(n)
    }

    /// The question `question` with its answer, by number.
    pub fn pair(&mut self, question: Text, answer: Text) -> Pair {
        let pair = (question.0, answer.0);
        if let Some(&n) = self.pairs.get(&pair) {
            return Pair(n);
        }
        let n = count(self.pair_list.len());
        self.pair_list.push(pair);
        let sums = [question, answer].map(|t| self.text_sums[t.0 as usize]);
        self.pair_sums.push(format::short_checksum(&sums.concat()));
        self.pairs.insert(pair, n);
        Pair(n)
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
