//! Reading the versions of one or more scopes (format.rs).

use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use rustc_hash::FxHashMap;

use super::format::{self, u32_at, u64_at, Counts, Header, Sections, HEADER, USE, VERSION};
use super::write::{Writer, EXTENSION};
use super::{Pass, Version, NOTE_EVERY};
use crate::{files, Key};

/// Reads of code closer together than this are one read.
const GAP: u64 = 64 << 10;

/// A version in a [`Kept`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VersionId {
    file: u32,
    version: u32,
}

/// The versions of some scopes, as they were when they were opened.
#[derive(Default)]
pub struct Kept {
    files: Vec<Opened>,
    /// Where each question's text is, by its number: one number in all the files.
    questions: Vec<(u32, u32)>,
}

/// One file: its head, and the file for the code.
pub(super) struct Opened {
    pub path: PathBuf,
    pub scope: Key,
    file: File,
    head: Vec<u8>,
    counts: Counts,
    at: Sections,
    code_start: u64,
    code_len: u64,
    /// The question's number, by pair.
    question: Vec<u32>,
    /// How many pairs the files before have.
    first_pair: usize,
}

impl Kept {
    /// The versions in the scopes' directories. All files are opened before one is read, so what a
    /// merge removes in between is still read whole. One that is not what its writer made is left
    /// out, and removed.
    pub(super) fn open(dirs: &[(PathBuf, Key)]) -> Kept {
        let mut opened = vec![];
        for (dir, scope) in dirs {
            for path in version_files(dir) {
                if let Ok(file) = File::open(&path) {
                    opened.push((path, *scope, file));
                }
            }
        }
        let mut kept = Kept::default();
        for (path, scope, file) in opened {
            if let Ok(meta) = file.metadata() {
                files::touch_if_old(&path, &meta);
            }
            match Opened::read(path.clone(), scope, file) {
                Ok(Some(file)) => kept.files.push(file),
                Ok(None) => drop(std::fs::remove_file(&path)),
                Err(_) => {}
            }
        }
        kept.number_questions();
        kept
    }

    /// Give each different question one number, whatever file it is in.
    fn number_questions(&mut self) {
        let mut numbers: FxHashMap<&[u8], u32> = FxHashMap::default();
        let mut questions = vec![];
        let mut by_file = vec![];
        for (f, file) in self.files.iter().enumerate() {
            let mut of_text = vec![u32::MAX; file.counts.texts as usize];
            let mut of_pair = Vec::with_capacity(file.counts.pairs as usize);
            for p in 0..file.counts.pairs {
                // A pair of texts that aren't there has no question, and fits nothing.
                let text = file.pair(p).map_or(u32::MAX, |(q, _)| q);
                let number = match (of_text.get(text as usize), file.text(text)) {
                    (Some(&n), _) if n != u32::MAX => n,
                    (Some(_), Some(bytes)) => {
                        let n = *numbers.entry(bytes).or_insert_with(|| {
                            questions.push((f as u32, text));
                            questions.len() as u32 - 1
                        });
                        of_text[text as usize] = n;
                        n
                    }
                    _ => u32::MAX,
                };
                of_pair.push(number);
            }
            by_file.push(of_pair);
        }
        let mut first = 0;
        for (file, question) in self.files.iter_mut().zip(by_file) {
            file.first_pair = first;
            first += question.len();
            file.question = question;
        }
        self.questions = questions;
    }

    pub fn is_empty(&self) -> bool {
        self.files.iter().all(|f| f.counts.versions == 0)
    }

    /// How many versions there are, of all functions.
    pub fn len(&self) -> usize {
        self.files.iter().map(|f| f.counts.versions as usize).sum()
    }

    /// How many different questions the versions asked.
    pub fn questions(&self) -> usize {
        self.questions.len()
    }

    /// The versions of `function`, file by file: the order says nothing.
    pub fn versions<'a>(&'a self, function: &'a [u8]) -> impl Iterator<Item = VersionId> + 'a {
        self.files.iter().enumerate().flat_map(move |(f, file)| {
            let (first, count) = file.function(function).unwrap_or_default();
            (first..first + count).map(move |version| VersionId {
                file: f as u32,
                version,
            })
        })
    }

    /// All that is kept of `id` but its code (`Version::code` is empty).
    pub fn version(&self, id: VersionId) -> Option<Version<'_>> {
        self.files.get(id.file as usize)?.version(id.version)
    }

    /// The signature and the frame of `id`, and what it calls.
    pub fn outside(&self, id: VersionId) -> Option<Outside<'_>> {
        let file = self.files.get(id.file as usize)?;
        let (mut words, ..) = file.record(id.version)?;
        let signature = file.text(words.next()?)?;
        let frame = match words.next()? {
            0 => None,
            f => Some(file.text(f - 1)?),
        };
        let calls = words.list()?.map(|t| file.text(t));
        Some(Outside {
            signature,
            frame,
            calls: calls.collect::<Option<_>>()?,
        })
    }

    /// What `id` told in pass `pass`.
    pub fn told(&self, id: VersionId, pass: usize) -> Option<Vec<&[u8]>> {
        let file = self.files.get(id.file as usize)?;
        let (_, told) = file.pass(id.version, pass)?;
        told.map(|t| file.text(t)).collect()
    }

    /// How many passes `id` has.
    pub fn passes(&self, id: VersionId) -> Option<usize> {
        let file = self.files.get(id.file as usize)?;
        Some(file.record(id.version)?.1 as usize)
    }

    /// The code of `ids`, read now: what lies close together at once. It is checked when it is
    /// asked for ([`Codes::get`]).
    pub fn codes(&self, ids: &[VersionId]) -> Codes {
        let mut out = Codes {
            read: vec![],
            places: vec![None; ids.len()],
        };
        // (file, start, length, place in `out`)
        let mut wanted: Vec<(u32, u64, u32, usize)> = (ids.iter().enumerate())
            .filter_map(|(i, id)| {
                let (start, len) = self.files.get(id.file as usize)?.code_at(id.version)?;
                Some((id.file, start, len, i))
            })
            .collect();
        wanted.sort_unstable();
        let mut rest = wanted.as_slice();
        while let Some(&(file, start, ..)) = rest.first() {
            let mut end = start;
            let run = rest.iter().take_while(|w| {
                let near = w.0 == file && w.1 <= end.saturating_add(GAP);
                if near {
                    end = end.max(w.1 + u64::from(w.2));
                }
                near
            });
            let (run, after) = rest.split_at(run.count());
            rest = after;
            let file = &self.files[file as usize];
            let Some(bytes) = file.read_code(start, end) else {
                continue;
            };
            for &(_, at, len, i) in run {
                let from = (at - start) as usize;
                let place = |sum| (out.read.len(), from..from + len as usize, sum);
                out.places[i] = file.sum(ids[i].version).map(place);
            }
            out.read.push(bytes);
        }
        out
    }

    /// The code of `id` alone, checked, with its checksum.
    pub(super) fn code_of(&self, id: VersionId) -> Option<([u8; 16], Vec<u8>)> {
        let file = self.files.get(id.file as usize)?;
        let (start, len) = file.code_at(id.version)?;
        let code = file.read_code(start, start + u64::from(len))?;
        let sum = file.sum(id.version)?;
        (sum == format::short_checksum(&code)).then_some((sum, code))
    }

    pub(super) fn files(&self) -> &[Opened] {
        &self.files
    }

    /// The version's identity and when it was last used, for the merge and `note_uses`.
    pub(super) fn identity(&self, id: VersionId) -> Option<([u8; 16], u32)> {
        self.files.get(id.file as usize)?.identity(id.version)
    }

    /// The uses of `used` to write at `now`, by scope: those not noted for [`NOTE_EVERY`].
    pub(super) fn uses_to_note(&self, used: &[VersionId], now: u32) -> Vec<(Key, Writer)> {
        let mut noted: HashMap<[u8; 16], u32> = HashMap::new();
        for (id, time) in self.files.iter().flat_map(Opened::uses) {
            let last = noted.entry(id).or_default();
            *last = time.max(*last);
        }
        let mut out: Vec<(Key, Writer)> = vec![];
        for id in used {
            let Some((name, time)) = self.identity(*id) else {
                continue;
            };
            let last = time.max(noted.get(&name).copied().unwrap_or(0));
            if now.saturating_sub(last) <= NOTE_EVERY {
                continue;
            }
            let scope = self.files[id.file as usize].scope;
            let at = out.iter().position(|(s, _)| *s == scope);
            let at = at.unwrap_or_else(|| {
                out.push((scope, Writer::new()));
                out.len() - 1
            });
            out[at].1.used(name, now);
        }
        out
    }

    /// Every version, file by file.
    pub(super) fn all(&self) -> impl Iterator<Item = VersionId> + '_ {
        (self.files.iter().enumerate()).flat_map(|(f, file)| {
            (0..file.counts.versions).map(move |version| VersionId {
                file: f as u32,
                version,
            })
        })
    }
}

/// The code of some versions ([`Kept::codes`]).
pub struct Codes {
    read: Vec<Vec<u8>>,
    /// By version.
    places: Vec<Option<Place>>,
}

/// Where a version's code is: which of `Codes::read`, where in it, and the checksum it should have.
type Place = (usize, std::ops::Range<usize>, [u8; 16]);

impl Codes {
    /// The code of the `i`-th version asked for, `None` when it isn't what was written. Checked at
    /// every call, so that the threads that use the code share that work.
    pub fn get(&self, i: usize) -> Option<&[u8]> {
        let (read, at, sum) = self.places.get(i)?.as_ref()?;
        let code = self.read.get(*read)?.get(at.clone())?;
        (*sum == format::short_checksum(code)).then_some(code)
    }
}

/// The version files in `dir`, those last used first (opening an old one marks it used).
pub(super) fn version_files(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<_> = (files::files_in(dir).into_iter())
        .filter(|p| p.extension().is_some_and(|e| e == EXTENSION))
        .map(|p| {
            let time = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
            (std::cmp::Reverse(time), p)
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, p)| p).collect()
}

impl Opened {
    /// `Ok(None)`: not a whole file of `scope`. An error reading it says nothing of the file.
    fn read(path: PathBuf, scope: Key, mut file: File) -> std::io::Result<Option<Opened>> {
        let len = file.metadata()?.len();
        let mut header = vec![];
        (&mut file).take(HEADER as u64).read_to_end(&mut header)?;
        let Some(h) = Header::decode(&header) else {
            return Ok(None);
        };
        let Some((at, head_len)) = h.counts.sections() else {
            return Ok(None);
        };
        let code_start = head_len.saturating_add(HEADER as u64);
        // The lengths are compared with the file's before anything of their size is read.
        if h.scope != scope.0 || h.head != head_len || code_start.checked_add(h.code) != Some(len) {
            return Ok(None);
        }
        let mut head = Vec::with_capacity(usize::try_from(head_len).unwrap_or(0));
        (&mut file).take(head_len).read_to_end(&mut head)?;
        if head.len() as u64 != head_len || !Header::is_of(&header, &head) {
            return Ok(None);
        }
        Ok(Some(Opened {
            path,
            scope,
            file,
            head,
            counts: h.counts,
            at,
            code_start,
            code_len: h.code,
            question: vec![],
            first_pair: 0,
        }))
    }

    fn text(&self, n: u32) -> Option<&[u8]> {
        if n >= self.counts.texts {
            return None;
        }
        let end = |n: u32| u32_at(&self.head, self.at.text_ends + 4 * n as usize);
        let start = match n {
            0 => 0,
            n => end(n - 1)?,
        };
        let texts = self.head.get(self.at.text_bytes..self.at.pairs)?;
        texts.get(start as usize..end(n)? as usize)
    }

    fn pair(&self, n: u32) -> Option<(u32, u32)> {
        let at = self.at.pairs + 8 * n as usize;
        let read = |at| u32_at(&self.head, at);
        (n < self.counts.pairs).then_some((read(at)?, read(at + 4)?))
    }

    /// The first version of `name` and how many it has.
    fn function(&self, name: &[u8]) -> Option<(u32, u32)> {
        let (mut low, mut high) = (0, self.counts.functions);
        while low < high {
            let mid = low + (high - low) / 2;
            let at = self.at.functions + 12 * mid as usize;
            match self.text(u32_at(&self.head, at)?)?.cmp(name) {
                std::cmp::Ordering::Less => low = mid + 1,
                std::cmp::Ordering::Greater => high = mid,
                std::cmp::Ordering::Equal => {
                    let (first, count) = (u32_at(&self.head, at + 4)?, u32_at(&self.head, at + 8)?);
                    let end = first.checked_add(count)?;
                    return (end <= self.counts.versions).then_some((first, count));
                }
            }
        }
        None
    }

    /// Version `n`'s entry in the table.
    fn entry(&self, n: u32) -> Option<&[u8]> {
        if n >= self.counts.versions {
            return None;
        }
        let at = self.at.versions + VERSION * n as usize;
        self.head.get(at..at + VERSION)
    }

    fn identity(&self, n: u32) -> Option<([u8; 16], u32)> {
        let e = self.entry(n)?;
        Some((e[..16].try_into().ok()?, u32_at(e, 52)?))
    }

    fn sum(&self, n: u32) -> Option<[u8; 16]> {
        self.entry(n)?[16..32].try_into().ok()
    }

    /// Where version `n`'s code is, inside the code's bytes.
    fn code_at(&self, n: u32) -> Option<(u64, u32)> {
        let e = self.entry(n)?;
        let (start, len) = (u64_at(e, 32)?, u32_at(e, 40)?);
        let end = start.checked_add(u64::from(len))?;
        (end <= self.code_len).then_some((start, len))
    }

    fn read_code(&self, start: u64, end: u64) -> Option<Vec<u8>> {
        let mut out = vec![0; usize::try_from(end - start).ok()?];
        read_exact_at(&self.file, &mut out, self.code_start + start).ok()?;
        Some(out)
    }

    /// Version `n`'s words up to its passes, how many passes it has, and the words after.
    fn record(&self, n: u32) -> Option<(Words<'_>, u32, Words<'_>)> {
        let e = self.entry(n)?;
        let first = u32_at(e, 44)?;
        let end = first.checked_add(u32_at(e, 48)?)?;
        if end > self.counts.words {
            return None;
        }
        let at = |n: u32| self.at.words + 4 * n as usize;
        let start = Words(self.head.get(at(first)..at(end))?);
        let mut words = start;
        words.pass_over(2)?;
        let calls = words.next()?;
        words.pass_over(calls)?;
        let passes = words.next()?;
        Some((start, passes, words))
    }

    /// The pairs version `n` asked in pass `pass`, and the texts it told.
    fn pass(&self, n: u32, pass: usize) -> Option<(Words<'_>, Words<'_>)> {
        let (_, passes, mut words) = self.record(n)?;
        if pass >= passes as usize {
            return None;
        }
        for _ in 0..pass {
            words.list()?;
            words.list()?;
        }
        Some((words.list()?, words.list()?))
    }

    fn version(&self, n: u32) -> Option<Version<'_>> {
        let (mut words, passes, _) = self.record(n)?;
        let function = self.name_of(n)?;
        let signature = self.text(words.next()?)?;
        let frame = match words.next()? {
            0 => None,
            f => Some(self.text(f - 1)?),
        };
        let texts = |w: Words<'_>| w.map(|t| self.text(t)).collect::<Option<Vec<_>>>();
        let calls = texts(words.list()?)?;
        let pass = |p: u32| {
            let (asked, told) = self.pass(n, p as usize)?;
            let asked = asked.map(|p| {
                let (q, a) = self.pair(p)?;
                Some((self.text(q)?, self.text(a)?))
            });
            Some(Pass {
                asked: asked.collect::<Option<_>>()?,
                told: texts(told)?,
            })
        };
        Some(Version {
            function,
            passes: (0..passes).map(pass).collect::<Option<_>>()?,
            calls,
            signature,
            frame,
            code: &[],
        })
    }

    /// The function version `n` is of.
    fn name_of(&self, n: u32) -> Option<&[u8]> {
        let (mut low, mut high) = (0, self.counts.functions);
        // The last function whose first version is at or before `n`.
        while low < high {
            let mid = low + (high - low) / 2;
            match u32_at(&self.head, self.at.functions + 12 * mid as usize + 4)? <= n {
                true => low = mid + 1,
                false => high = mid,
            }
        }
        let at = self.at.functions + 12 * low.checked_sub(1)? as usize;
        self.text(u32_at(&self.head, at)?)
    }

    /// The versions of other files this one notes a use of.
    pub(super) fn uses(&self) -> impl Iterator<Item = ([u8; 16], u32)> + '_ {
        let all = self.head.get(self.at.uses..).unwrap_or_default();
        (all.as_chunks::<USE>().0.iter())
            .filter_map(|u| Some((u[..16].try_into().ok()?, u32_at(u, 16)?)))
    }
}

/// `out.len()` bytes at `at`, wherever the file's own position is: several threads read one file.
#[cfg(unix)]
fn read_exact_at(file: &File, out: &mut [u8], at: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, out, at)
}

#[cfg(windows)]
fn read_exact_at(file: &File, mut out: &mut [u8], mut at: u64) -> std::io::Result<()> {
    while !out.is_empty() {
        match std::os::windows::fs::FileExt::seek_read(file, out, at) {
            Ok(0) => return Err(std::io::ErrorKind::UnexpectedEof.into()),
            Ok(n) => {
                out = &mut out[n..];
                at += n as u64;
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Numbers in the head.
#[derive(Clone, Copy)]
struct Words<'a>(&'a [u8]);

impl<'a> Words<'a> {
    fn pass_over(&mut self, n: u32) -> Option<()> {
        self.0 = self.0.get((n as usize).checked_mul(4)?..)?;
        Some(())
    }

    /// The next number is how many there are in a list: that list.
    fn list(&mut self) -> Option<Words<'a>> {
        let n = self.next()? as usize;
        let list = self.0.get(..n.checked_mul(4)?)?;
        self.0 = &self.0[list.len()..];
        Some(Words(list))
    }
}

impl Iterator for Words<'_> {
    type Item = u32;

    fn next(&mut self) -> Option<u32> {
        let n = u32_at(self.0, 0)?;
        self.0 = &self.0[4..];
        Some(n)
    }
}

/// This program's answers in one pass, each question asked when a version first needs it, and once.
pub struct Answers {
    /// By question: the answer, once there was one. A question without one is asked again: it can
    /// make sense where another version asks it, after other answers.
    answers: Vec<Option<Box<[u8]>>>,
    /// By pair: whether its answer is this program's, once compared.
    same: Vec<Option<bool>>,
}

impl Answers {
    /// Of the versions `kept`, which every call is given.
    pub fn new(kept: &Kept) -> Answers {
        Answers {
            answers: vec![None; kept.questions.len()],
            same: vec![None; kept.files.iter().map(|f| f.question.len()).sum()],
        }
    }

    /// Does this program give all the answers `id` has for pass `pass`? They are compared in the
    /// order the function asked, and none after the first that differs: the function would not have
    /// asked it here, and working out an answer can add to the program. `ask` answers a question;
    /// `None` when it can't, which fits no version.
    pub fn fits(
        &mut self,
        kept: &Kept,
        id: VersionId,
        pass: usize,
        mut ask: impl FnMut(&[u8]) -> Option<Vec<u8>>,
    ) -> bool {
        let mut at = 0;
        loop {
            match self.step(kept, id, pass, &mut at) {
                Step::Same => return true,
                Step::Other => return false,
                Step::Ask(number, question) => match ask(question) {
                    Some(answer) => self.answered(number, answer),
                    None => return false,
                },
            }
        }
    }

    /// [`Self::fits`] a question at a time, for one whose answer takes looking for other versions:
    /// goes on from the `at`-th question (0 at first) to the next that has no answer yet.
    pub fn step<'k>(
        &mut self,
        kept: &'k Kept,
        id: VersionId,
        pass: usize,
        at: &mut usize,
    ) -> Step<'k> {
        let Some(file) = kept.files.get(id.file as usize) else {
            return Step::Other;
        };
        let Some((asked, _)) = file.pass(id.version, pass) else {
            return Step::Other;
        };
        for pair in asked.skip(*at) {
            let place = file.first_pair + pair as usize;
            if pair >= file.counts.pairs {
                return Step::Other;
            }
            let same = match self.same[place] {
                Some(same) => same,
                None => {
                    let Some((question, answer)) = file.pair(pair) else {
                        return Step::Other;
                    };
                    let number = file.question[pair as usize];
                    let (Some(question), Some(answer)) = (file.text(question), file.text(answer))
                    else {
                        return Step::Other;
                    };
                    match self.answers.get(number as usize) {
                        Some(Some(known)) => {
                            let same = **known == *answer;
                            self.same[place] = Some(same);
                            same
                        }
                        Some(None) => return Step::Ask(number, question),
                        None => return Step::Other,
                    }
                }
            };
            if !same {
                return Step::Other;
            }
            *at += 1;
        }
        Step::Same
    }

    /// The answer to the question that [`Self::step`] gave `number` for.
    pub fn answered(&mut self, number: u32, answer: Vec<u8>) {
        if let Some(place) = self.answers.get_mut(number as usize) {
            *place = Some(answer.into_boxed_slice());
        }
    }
}

/// What others go by of a version ([`Kept::outside`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outside<'k> {
    pub signature: &'k [u8],
    /// Of an `async` function.
    pub frame: Option<&'k [u8]>,
    pub calls: Vec<&'k [u8]>,
}

/// What [`Answers::step`] came to.
pub enum Step<'k> {
    /// All the answers are this program's.
    Same,
    /// One isn't, or the version is no whole one.
    Other,
    /// This question has to be answered first, under this number.
    Ask(u32, &'k [u8]),
}
