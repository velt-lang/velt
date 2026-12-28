//! Which analyses are of the files as they are now. An answer that looks into another file's module is
//! only as fresh as all the files the analysis read: every change of a file, by the client or on disk,
//! has a number, an analysis carries the one it began with, and each open document that of the latest
//! change that may matter to it. This is the one place that says so.

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use lsp_types::Url;
use velt_common::SourceMap;

use super::{Server, DEBOUNCE};
use crate::{documents, manifest};

/// The changes so far.
#[derive(Default)]
pub(super) struct Changes {
    /// The latest one's number.
    latest: u64,
    /// The latest that may matter to each open document.
    matters: HashMap<Url, u64>,
    /// The latest when each document's analysis began.
    seen: HashMap<Url, u64>,
}

impl Changes {
    /// What a check that begins now has seen.
    pub(super) fn latest(&self) -> u64 {
        self.latest
    }

    /// Is what began with change `seen` of the files that matter to `uri` as they are now?
    pub(super) fn is_fresh(&self, uri: &Url, seen: u64) -> bool {
        self.matters.get(uri).is_none_or(|m| *m <= seen)
    }
}

/// What may have changed for those who read a file.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum What {
    /// Its text.
    Text,
    /// It is there now, or no longer: also who looked for it and didn't find it, or found another in its
    /// place, may read something else.
    Existence,
}

impl Server<'_> {
    /// The document `uri` has a new text, to be checked after `delay`; so are those it may matter to.
    pub(super) fn text_changed(&mut self, uri: &Url, what: Option<What>, delay: Duration) {
        let due = Instant::now() + delay;
        let path = documents::uri_to_path(uri);
        self.changes.latest += 1;
        self.changes
            .matters
            .insert(uri.clone(), self.changes.latest);
        self.pending.insert(uri.clone(), due);
        if let Some(what) = what {
            self.matters_to(&path, what, due + DEBOUNCE);
        }
    }

    /// The file at `path` changed on disk, or a document that stood for it was closed.
    pub(super) fn file_changed(&mut self, path: &Path, what: What) {
        let is_open = |u: &Url| self.docs.get(u).is_some_and(|d| d.path == path);
        if self.docs.uris().iter().any(is_open) {
            // The client's text counts.
            return;
        }
        self.changes.latest += 1;
        self.matters_to(path, what, Instant::now() + DEBOUNCE);
    }

    /// Something every open document may depend on changed: a manifest, or a folder.
    pub(super) fn all_changed(&mut self) {
        self.changes.latest += 1;
        self.matters_to(Path::new(""), What::Existence, Instant::now() + DEBOUNCE);
    }

    /// Notes for each open document whether the latest change, of the file at `path`, may matter to it,
    /// and has those checked when `due`, or as soon as they are to be anyway.
    fn matters_to(&mut self, path: &Path, what: What, due: Instant) {
        for uri in self.docs.uris() {
            let known = self.analyses.get(&uri).filter(|_| self.is_checked(&uri));
            let may = match known {
                // It didn't find something, which may be this.
                Some(a) => what == What::Existence || !a.loaded_cleanly || reads(&a.sm, path),
                // What the check that runs, or is to come, reads isn't known.
                None => true,
            };
            if may {
                self.changes
                    .matters
                    .insert(uri.clone(), self.changes.latest);
                self.pending.entry(uri).or_insert(due);
            }
        }
    }

    /// The analysis of `uri` that is kept from now on began with change `seen`.
    pub(super) fn note_seen(&mut self, uri: &Url, seen: u64) {
        self.changes.seen.insert(uri.clone(), seen);
    }

    /// `uri` was closed.
    pub(super) fn forget_changes(&mut self, uri: &Url) {
        self.changes.matters.remove(uri);
        self.changes.seen.remove(uri);
    }

    /// Is the analysis of `uri` of the files as they are now? (An older one stays until the next, for
    /// what asks for no more.)
    pub(super) fn is_checked(&self, uri: &Url) -> bool {
        let seen = self.changes.seen.get(uri);
        self.analyses.contains_key(uri) && seen.is_some_and(|s| self.changes.is_fresh(uri, *s))
    }
}

/// Did a program read the file at `path`? By its name alone: the same file may be written in two ways.
fn reads(sm: &SourceMap, path: &Path) -> bool {
    let name = path.file_name();
    sm.files().any(|(_, f)| f.path.file_name() == name)
}

/// How the text a document has, or had, differs from the file at `path`: what that is to who reads the
/// file instead (`None`: nothing).
pub(super) fn beside_disk(path: &Path, text: &str) -> Option<What> {
    if manifest::is_manifest(path) {
        // It decides about other files.
        return Some(What::Existence);
    }
    match std::fs::read_to_string(path) {
        Ok(on_disk) => (on_disk != text).then_some(What::Text),
        Err(_) => Some(What::Existence),
    }
}
