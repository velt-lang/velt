//! Shared primitives used by every compiler stage: source files, spans, diagnostics.
//! CONTRACT FILE — changes need maintainer review (docs/internals/contracts/README.md).

use std::fmt;
use std::hash::Hasher as _;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

pub mod behind;
pub mod chunks;
pub mod cpu_features;
mod deferred;
pub mod give_up;
pub mod half;
pub mod hook_demand;
pub mod hook_sig;
pub mod ice;
pub mod own_collections;
mod places;
pub mod pure_std;
mod room;
pub mod shown;
// Before `std_hooks`, whose table takes its paths from this one's macro.
#[macro_use]
pub mod std_modules;
pub mod std_hooks;
pub mod stop;
pub mod target;
mod u128_words;

/// Index into a [`SourceMap`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct FileId(pub u32);

/// Byte range `lo..hi` inside one file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Span {
    pub file: FileId,
    pub lo: u32,
    pub hi: u32,
}

impl Span {
    pub const DUMMY: Span = Span {
        file: FileId(0),
        lo: 0,
        hi: 0,
    };

    pub fn new(file: FileId, lo: u32, hi: u32) -> Self {
        Span { file, lo, hi }
    }

    /// Smallest span covering both (must be in the same file).
    pub fn to(self, other: Span) -> Span {
        Span {
            file: self.file,
            lo: self.lo.min(other.lo),
            hi: self.hi.max(other.hi),
        }
    }
}

pub use deferred::DeferredRead;
pub use room::{End, Room};
pub use u128_words::U128;

/// A source file: its path and its text. The text of a file added with
/// [`SourceMap::add_deferred`] is read on its first use ([`Self::text`]); its `src` is empty.
pub struct SourceFile {
    pub path: PathBuf,
    /// Shared by copies of the file ([`SourceFile::copy`]): a reload copies those of every file.
    pub src: Arc<String>,
    deferred: Option<Arc<deferred::Deferred>>,
    /// The spare blanks in `src` ([`SourceMap::add_with_room`]).
    room: Room,
    /// [`Self::written_hash`], once asked for; shared like `src`.
    hash: Arc<OnceLock<u64>>,
}

/// The hash of a file's text, by which a build tells later whether the file still holds it.
pub fn text_hash(text: &[u8]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    h.write(text);
    h.write_usize(text.len());
    h.finish()
}

impl SourceFile {
    pub fn new(path: impl Into<PathBuf>, src: impl Into<String>) -> SourceFile {
        SourceFile {
            path: path.into(),
            src: Arc::new(src.into()),
            deferred: None,
            room: Room::default(),
            hash: Arc::default(),
        }
    }

    /// The file's text: `src`, or for a file added with [`SourceMap::add_deferred`] its read,
    /// done on the first call (empty when the read failed: [`Self::deferred_error`]).
    pub fn text(&self) -> &str {
        match &self.deferred {
            None => &self.src,
            Some(d) => d.text().unwrap_or(""),
        }
    }

    /// Why the deferred read of this file's text failed, once [`Self::text`] read it.
    pub fn deferred_error(&self) -> Option<&str> {
        self.deferred.as_ref()?.error()
    }

    /// Was this file added with [`SourceMap::add_deferred`] (its text read on its first use)?
    pub fn is_deferred(&self) -> bool {
        self.deferred.is_some()
    }

    /// Is the text of this file read on its first use, and not yet read?
    pub fn is_unread(&self) -> bool {
        self.deferred.as_ref().is_some_and(|d| !d.is_read())
    }

    /// A copy of this file: one added deferred stays so, sharing its read with this one.
    pub fn copy(&self) -> SourceFile {
        SourceFile {
            path: self.path.clone(),
            src: self.src.clone(),
            deferred: self.deferred.clone(),
            room: self.room.clone(),
            hash: self.hash.clone(),
        }
    }

    /// The spare blanks in the file's text ([`SourceMap::add_with_room`]).
    pub fn room(&self) -> &Room {
        &self.room
    }

    /// The file's text as it was written: [`Self::text`] without its room.
    pub fn written(&self) -> std::borrow::Cow<'_, str> {
        self.room.written(self.text())
    }

    /// [`text_hash`] of [`Self::written`], computed once for all copies of the file.
    pub fn written_hash(&self) -> u64 {
        *(self.hash).get_or_init(|| text_hash(self.written().as_bytes()))
    }

    /// Is `src` the file's text as it was written ([`Self::written`])?
    pub fn is_written(&self, src: &str) -> bool {
        self.room.is_written(self.text(), src)
    }
}

#[derive(Default)]
pub struct SourceMap {
    files: Vec<SourceFile>,
    missed: Vec<PathBuf>,
    /// See [`Self::as_in`].
    places: Option<places::Places>,
}

impl SourceMap {
    pub fn new() -> Self {
        Self::default()
    }

    /// Notes a file that an import names and that isn't there, so that who waits for a change can wait for it.
    pub fn miss(&mut self, path: impl Into<PathBuf>) {
        self.missed.push(path.into());
    }

    /// The files of [`Self::miss`].
    pub fn missed(&self) -> &[PathBuf] {
        &self.missed
    }

    pub fn add(&mut self, path: impl Into<PathBuf>, src: impl Into<String>) -> FileId {
        self.put(SourceFile::new(path, src))
    }

    /// `file` at the place it has ([`Self::as_in`]), or after the others.
    fn put(&mut self, file: SourceFile) -> FileId {
        if let Some(id) = (self.places.as_mut()).and_then(|p| p.take(&file.path)) {
            self.files[id.0 as usize] = file;
            return id;
        }
        self.files.push(file);
        FileId(self.files.len() as u32 - 1)
    }

    /// Add a file whose text `src` has the spare blanks `room` ([`Room::open`]): spans index
    /// `src`, and lines and columns ([`Self::line_col`]) are those of the text without them.
    pub fn add_with_room(
        &mut self,
        path: impl Into<PathBuf>,
        src: impl Into<String>,
        room: Room,
    ) -> FileId {
        let id = self.add(path, src);
        self.files[id.0 as usize].room = room;
        id
    }

    /// Add a file whose text `read` gives on its first use ([`SourceFile::text`]): a file that
    /// may never be shown (std's files a check by units has stubs of). A read that fails is told
    /// by [`Self::read_failures`].
    pub fn add_deferred(&mut self, path: impl Into<PathBuf>, read: DeferredRead) -> FileId {
        self.put(SourceFile {
            path: path.into(),
            src: Arc::default(),
            deferred: Some(Arc::new(deferred::Deferred::new(read))),
            room: Room::default(),
            hash: Arc::default(),
        })
    }

    /// Add a copy of `file` (of this map or another): one added deferred stays so, its text read
    /// once for both.
    pub fn add_file(&mut self, file: &SourceFile) -> FileId {
        self.put(file.copy())
    }

    /// Keep only the first `n` files (the ids of a load again start after them).
    pub fn truncate(&mut self, n: usize) {
        match &mut self.places {
            None => self.files.truncate(n),
            Some(places) => self.files.truncate(places.again(n)),
        }
    }

    pub fn get(&self, id: FileId) -> &SourceFile {
        &self.files[id.0 as usize]
    }

    pub fn files(&self) -> impl Iterator<Item = (FileId, &SourceFile)> {
        self.files
            .iter()
            .enumerate()
            .map(|(i, f)| (FileId(i as u32), f))
    }

    /// The files added deferred whose text was read and the read failed, with why.
    pub fn read_failures(&self) -> Vec<(FileId, String)> {
        self.files()
            .filter_map(|(id, f)| Some((id, f.deferred_error()?.to_string())))
            .collect()
    }

    /// 1-based (line, column) for a byte offset, in the text as written ([`SourceFile::written`]).
    pub fn line_col(&self, id: FileId, offset: u32) -> (usize, usize) {
        let file = self.get(id);
        let src = file.text();
        let off = (offset as usize).min(src.len());
        let before = &src[..off];
        let line = before.matches('\n').count() + 1;
        let start = before.rfind('\n').map_or(0, |nl| nl + 1);
        let room = file.room.within(start as u32, off as u32) as usize;
        (line, off - start - room + 1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Note,
}

#[derive(Clone, Debug)]
pub struct Label {
    pub span: Span,
    pub message: String,
}

/// Whether a [`Fix`] keeps the program's behaviour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Applicability {
    /// The program behaves the same after the fix: `velt check --fix` applies it, and editors
    /// include it in "fix all".
    Safe,
    /// The fix may change what the program does (a value's type, sharing, overflow): offered,
    /// applied only by `velt check --fix=review` or by hand.
    Review,
    /// Right only under a condition the compiler cannot prove (that an object outlives
    /// another): shown (not preferred in editors), but no `velt check --fix` mode applies it.
    Manual,
}

/// A machine-applicable change that resolves a [`Diagnostic`]: replacements of source ranges
/// (in one file or several: a rename), applied together or not at all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fix {
    /// What the fix does, for an editor's menu (``replace with `number` ``).
    pub title: String,
    /// The replacements, as (range, new text); ranges don't overlap.
    pub edits: Vec<(Span, String)>,
    /// Whether it keeps the program's behaviour.
    pub applicability: Applicability,
}

impl Fix {
    /// A fix of one replacement.
    pub fn replace(
        title: impl Into<String>,
        span: Span,
        text: impl Into<String>,
        applicability: Applicability,
    ) -> Self {
        Fix {
            title: title.into(),
            edits: vec![(span, text.into())],
            applicability,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub severity: Severity,
    pub message: String,
    /// First label is the primary location.
    pub labels: Vec<Label>,
    pub notes: Vec<String>,
    /// The lint rule that reported it (`perf/number-double`, `ts-compat/bool-type`); `None`
    /// for the compiler's own diagnostics.
    /// (A `Box<str>`: diagnostics travel in `Result`s, which should stay small.)
    pub code: Option<Box<str>>,
    /// Machine-applicable fixes, the preferred one first.
    pub fixes: Vec<Fix>,
}

impl Diagnostic {
    pub fn error(message: impl Into<String>, span: Span) -> Self {
        Diagnostic {
            severity: Severity::Error,
            message: message.into(),
            labels: vec![Label {
                span,
                message: String::new(),
            }],
            notes: vec![],
            code: None,
            fixes: vec![],
        }
    }

    /// A warning at `span`.
    pub fn warning(message: impl Into<String>, span: Span) -> Self {
        Diagnostic {
            severity: Severity::Warning,
            ..Diagnostic::error(message, span)
        }
    }

    /// This diagnostic with the lint code `code`.
    pub fn with_code(mut self, code: impl Into<String>) -> Self {
        self.code = Some(code.into().into_boxed_str());
        self
    }

    /// This diagnostic with `fix` after its other fixes.
    pub fn with_fix(mut self, fix: Fix) -> Self {
        self.fixes.push(fix);
        self
    }

    pub fn with_label(mut self, span: Span, message: impl Into<String>) -> Self {
        self.labels.push(Label {
            span,
            message: message.into(),
        });
        self
    }

    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.notes.push(note.into());
        self
    }

    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }

    /// Plain-text rendering: `path:line:col: error: message` plus notes.
    pub fn render(&self, sm: &SourceMap) -> String {
        let sev = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
            Severity::Note => "note",
        };
        let mut out = match self.labels.first() {
            Some(l) if (l.span.file.0 as usize) < sm.files.len() => {
                let (line, col) = sm.line_col(l.span.file, l.span.lo);
                format!(
                    "{}:{}:{}: {}: {}",
                    shown::shown(&sm.get(l.span.file).path),
                    line,
                    col,
                    sev,
                    self.message
                )
            }
            _ => format!("{}: {}", sev, self.message),
        };
        for l in self.labels.iter().skip(1).filter(|l| !l.message.is_empty()) {
            if (l.span.file.0 as usize) < sm.files.len() {
                let (line, col) = sm.line_col(l.span.file, l.span.lo);
                out.push_str(&format!(
                    "\n  --> {}:{}:{}: {}",
                    shown::shown(&sm.get(l.span.file).path),
                    line,
                    col,
                    l.message
                ));
            }
        }
        for n in &self.notes {
            out.push_str(&format!("\n  = note: {}", n));
        }
        out
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

pub type Diagnostics = Vec<Diagnostic>;
