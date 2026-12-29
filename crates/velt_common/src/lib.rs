//! Shared primitives used by every compiler stage: source files, spans, diagnostics.
//! CONTRACT FILE — changes need maintainer review (docs/internals/contracts/README.md).

use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

pub mod chunks;
pub mod cpu_features;
mod deferred;
pub mod give_up;
pub mod half;
pub mod hook_demand;
pub mod hook_sig;
pub mod ice;
pub mod own_collections;
pub mod pure_std;
mod room;
pub mod shown;
// Before `std_hooks`, whose table takes its paths from this one's macro.
#[macro_use]
pub mod std_modules;
pub mod std_hooks;
pub mod stop;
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
pub use room::Room;
pub use u128_words::U128;

/// A source file: its path and its text. The text of a file added with
/// [`SourceMap::add_deferred`] is read on its first use ([`Self::text`]); its `src` is empty.
pub struct SourceFile {
    pub path: PathBuf,
    /// The text as it was written, without the room. Shared by copies of the file
    /// ([`SourceFile::copy`]): a reload copies those of every file.
    pub src: Arc<String>,
    deferred: Option<Arc<deferred::Deferred>>,
    /// The spare blanks in its text ([`SourceMap::add_with_room`]).
    room: Room,
    /// The text with them, once it was asked for: some ten times as long as the text.
    roomy: OnceLock<Arc<String>>,
    /// That of a copy which has it: held once, however many are asked for it.
    made: Arc<Mutex<Weak<String>>>,
}

impl SourceFile {
    pub fn new(path: impl Into<PathBuf>, src: impl Into<String>) -> SourceFile {
        SourceFile {
            path: path.into(),
            src: Arc::new(src.into()),
            deferred: None,
            room: Room::default(),
            roomy: OnceLock::new(),
            made: Arc::default(),
        }
    }

    /// The file's text, which spans index: `src` with its room, or for a file added with [`SourceMap::add_deferred`] its read,
    /// done on the first call (empty when the read failed: [`Self::deferred_error`]).
    pub fn text(&self) -> &str {
        match &self.deferred {
            None if self.room.is_empty() => &self.src,
            None => self.roomy.get_or_init(|| self.make_room()),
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

    /// A copy of this file: one added deferred stays so, sharing its read with this one, and one with
    /// room takes or makes its text when it is asked for. So the files `velt dev` keeps between saves,
    /// copies of the build's, hold no blanks.
    pub fn copy(&self) -> SourceFile {
        SourceFile {
            path: self.path.clone(),
            src: self.src.clone(),
            deferred: self.deferred.clone(),
            room: self.room.clone(),
            roomy: OnceLock::new(),
            made: self.made.clone(),
        }
    }

    /// [`Self::text`] for one look at it: a text made for that isn't kept.
    pub fn text_once(&self) -> std::borrow::Cow<'_, str> {
        let held = self.deferred.is_some() || self.room.is_empty() || self.has_room_made();
        match held {
            true => std::borrow::Cow::Borrowed(self.text()),
            false => std::borrow::Cow::Owned(self.room.fill(&self.src)),
        }
    }

    /// The text with its blanks: that of a copy which holds it, else made.
    fn make_room(&self) -> Arc<String> {
        let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        made.upgrade().unwrap_or_else(|| {
            let text = Arc::new(self.room.fill(&self.src));
            *made = Arc::downgrade(&text);
            text
        })
    }

    /// Does the file hold its text with the blanks, as it was asked for ([`Self::text`])?
    pub fn has_room_made(&self) -> bool {
        self.roomy.get().is_some()
    }

    /// The spare blanks in the file's text ([`SourceMap::add_with_room`]).
    pub fn room(&self) -> &Room {
        &self.room
    }

    /// The file's text as it was written: [`Self::text`] without its room.
    pub fn written(&self) -> std::borrow::Cow<'_, str> {
        match &self.deferred {
            None => std::borrow::Cow::Borrowed(&self.src),
            Some(_) => self.room.written(self.text()),
        }
    }

    /// Is `src` the file's text as it was written ([`Self::written`])?
    pub fn is_written(&self, src: &str) -> bool {
        match &self.deferred {
            None => *self.src == src,
            Some(_) => self.room.is_written(self.text(), src),
        }
    }
}

#[derive(Default)]
pub struct SourceMap {
    files: Vec<SourceFile>,
}

impl SourceMap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, path: impl Into<PathBuf>, src: impl Into<String>) -> FileId {
        self.files.push(SourceFile::new(path, src));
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
        let src = src.into();
        let id = self.add(path, room.written(&src).into_owned());
        let file = &mut self.files[id.0 as usize];
        file.room = room;
        let src = Arc::new(src);
        file.made = Arc::new(Mutex::new(Arc::downgrade(&src)));
        file.roomy = src.into();
        id
    }

    /// Add a file whose text `read` gives on its first use ([`SourceFile::text`]): a file that
    /// may never be shown (std's files a check by units has stubs of). A read that fails is told
    /// by [`Self::read_failures`].
    pub fn add_deferred(&mut self, path: impl Into<PathBuf>, read: DeferredRead) -> FileId {
        self.files.push(SourceFile {
            path: path.into(),
            src: Arc::default(),
            deferred: Some(Arc::new(deferred::Deferred::new(read))),
            room: Room::default(),
            roomy: OnceLock::new(),
            made: Arc::default(),
        });
        FileId(self.files.len() as u32 - 1)
    }

    /// Add a copy of `file` (of this map or another): one added deferred stays so, its text read
    /// once for both.
    pub fn add_file(&mut self, file: &SourceFile) -> FileId {
        self.files.push(file.copy());
        FileId(self.files.len() as u32 - 1)
    }

    /// Keep only the first `n` files (the ids of a load again start after them).
    pub fn truncate(&mut self, n: usize) {
        self.files.truncate(n);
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
