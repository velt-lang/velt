//! Which analyses are of the files as they are now. An answer that looks into another file's module is
//! only as fresh as all the files the analysis read: every change of a file, by the client or on disk,
//! has a number, an analysis carries the one it began with, and each open document that of the latest
//! change that may matter to it. This is the one place that says so, and the only one that has the
//! analyses: what is asked of a document gets one that is up to date ([`Analyses::fresh`]), and what
//! looks into another document its module as its text is now ([`Server::current`]).

use std::collections::HashMap;
use std::ops::Deref;
use std::path::Path;
use std::time::{Duration, Instant};

use lsp_types::Url;

use super::{Server, DEBOUNCE};
use crate::analysis::{self, resolved, Analysis};
use crate::{documents, manifest};

/// The changes so far, and the latest analysis of each open document.
#[derive(Default)]
pub(super) struct Analyses {
    /// Each with the latest change when it began. One that is no longer up to date stays until the next:
    /// what it read says what may matter to the document.
    kept: HashMap<Url, (Analysis, u64)>,
    /// The latest change's number.
    latest: u64,
    /// The latest that may matter to each open document.
    matters: HashMap<Url, u64>,
}

/// A document's module as its text is now: the root of an analysis that is up to date, or of the text's
/// own parse, which has no types and no other modules.
pub(super) enum Current<'a> {
    Checked(&'a Analysis),
    Parsed(Box<Analysis>),
}

impl Deref for Current<'_> {
    type Target = Analysis;

    fn deref(&self) -> &Analysis {
        match self {
            Current::Checked(analysis) => analysis,
            Current::Parsed(analysis) => analysis,
        }
    }
}

impl Analyses {
    /// What a check that begins now has seen.
    pub(super) fn latest(&self) -> u64 {
        self.latest
    }

    /// Is what began with change `seen` of the files that matter to `uri` as they are now?
    pub(super) fn is_fresh(&self, uri: &Url, seen: u64) -> bool {
        self.matters.get(uri).is_none_or(|m| *m <= seen)
    }

    /// The analysis of `uri`, if it is of the files as they are now.
    pub(super) fn fresh(&self, uri: &Url) -> Option<&Analysis> {
        let (analysis, seen) = self.kept.get(uri)?;
        self.is_fresh(uri, *seen).then_some(analysis)
    }

    /// [`Self::fresh`], to move it to a text that says the same ([`super::says_same`]).
    pub(super) fn fresh_mut(&mut self, uri: &Url) -> Option<&mut Analysis> {
        self.fresh(uri)?;
        self.kept.get_mut(uri).map(|(analysis, _)| analysis)
    }

    /// `analysis`, which began with change `seen`, is the latest of `uri`.
    pub(super) fn keep(&mut self, uri: &Url, analysis: Analysis, seen: u64) {
        self.kept.insert(uri.clone(), (analysis, seen));
    }

    /// The check of `uri` crashed: it has no analysis.
    pub(super) fn crashed(&mut self, uri: &Url) {
        self.kept.remove(uri);
    }

    /// `uri` was closed.
    pub(super) fn forget(&mut self, uri: &Url) {
        self.kept.remove(uri);
        self.matters.remove(uri);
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
        self.analyses.latest += 1;
        let latest = self.analyses.latest;
        self.analyses.matters.insert(uri.clone(), latest);
        self.pending.insert(uri.clone(), due);
        if let Some(what) = what {
            self.matters_to(&path, what, Some(due + DEBOUNCE));
        }
        self.end_stale();
    }

    /// The document `uri` has a new text with a grammar error, which has been said. No check is made of it,
    /// nor of who reads it, until one is asked for ([`Server::take_request`]).
    pub(super) fn broken(&mut self, uri: &Url) {
        self.analyses.latest += 1;
        let latest = self.analyses.latest;
        self.analyses.matters.insert(uri.clone(), latest);
        self.pending.remove(uri);
        if self.is_waited_for(uri) {
            self.pending.insert(uri.clone(), Instant::now());
        }
        self.matters_to(&documents::uri_to_path(uri), What::Text, None);
        self.end_stale();
    }

    /// The file at `path` changed on disk, or a document that stood for it was closed.
    pub(super) fn file_changed(&mut self, path: &Path, what: What) {
        let is_open = |u: &Url| self.docs.get(u).is_some_and(|d| d.path == path);
        if self.docs.uris().iter().any(is_open) {
            // The client's text counts.
            return;
        }
        self.analyses.latest += 1;
        self.matters_to(path, what, Some(Instant::now() + DEBOUNCE));
        self.end_stale();
    }

    /// Something every open document may depend on changed: a manifest, or a folder.
    pub(super) fn all_changed(&mut self) {
        self.analyses.latest += 1;
        self.matters_to(
            Path::new(""),
            What::Existence,
            Some(Instant::now() + DEBOUNCE),
        );
        self.end_stale();
    }

    /// Notes for each open document whether the latest change, of the file at `path`, may matter to it,
    /// and has those checked when `due` (`None`: when they are asked about), or as soon as they are to be
    /// anyway.
    fn matters_to(&mut self, path: &Path, what: What, due: Option<Instant>) {
        for uri in self.docs.uris() {
            let known = self.analyses.fresh(&uri);
            let may = match known {
                // It may have looked for it and not found it.
                Some(a) => what == What::Existence || may_read(a, path),
                // What the check that runs, or is to come, reads isn't known.
                None => what == What::Existence || !self.looks_later(&uri, path),
            };
            if may {
                let latest = self.analyses.latest;
                self.analyses.matters.insert(uri.clone(), latest);
                // (One with a grammar error is checked when it is asked about.)
                if let Some(due) = due.filter(|_| !self.is_broken(&uri)) {
                    self.pending.entry(uri).or_insert(due);
                }
            }
        }
    }

    /// The module of the open document `uri` as its text is now (`None` for a package manifest): how one
    /// document looks into another.
    pub(super) fn current(&self, uri: &Url) -> Option<Current<'_>> {
        if let Some(analysis) = self.analyses.fresh(uri) {
            return Some(Current::Checked(analysis));
        }
        let doc = self.docs.get(uri)?;
        if manifest::is_manifest(&doc.path) {
            return None;
        }
        let mut parsed = analysis::parsed(&doc.path, &doc.text);
        // Which its text doesn't say.
        parsed.modules[0].is_std =
            (self.analyses.kept.get(uri)).is_some_and(|(a, _)| a.is_std(a.root));
        Some(Current::Parsed(Box::new(parsed)))
    }
}

/// May the program of `analysis` have read the file at `path`? Either may have come to it through a link,
/// or spelled it otherwise.
pub(super) fn may_read(analysis: &Analysis, path: &Path) -> bool {
    let is = |p: &Path| analysis.sm.files().any(|(_, f)| f.path == p);
    let name = |p: &Path| p.file_name().map(|n| n.to_ascii_lowercase());
    !analysis.loaded_whole
        || is(path)
        || match resolved(path) {
            Some(real) => is(&real) || analysis.linked().contains(&real),
            // Nothing is known of its folder: by its name alone.
            None => (analysis.sm.files()).any(|(_, f)| name(&f.path) == name(path)),
        }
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// A change is told of by any name the file has, and the program may have read it by any other.
    #[test]
    fn a_link_is_the_file_it_leads_to() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str| dir.path().join(name);
        for name in ["dep.velt", "other.velt"] {
            std::fs::write(file(name), "").unwrap();
        }
        for name in ["alias.velt", "second.velt"] {
            std::os::unix::fs::symlink(file("dep.velt"), file(name)).unwrap();
        }
        for read in ["dep.velt", "alias.velt", "second.velt"] {
            let mut analysis = analysis::parsed(&file(read), "");
            analysis.loaded_whole = true;
            for changed in ["dep.velt", "alias.velt", "second.velt"] {
                assert!(may_read(&analysis, &file(changed)), "{read}, {changed}");
            }
            assert!(!may_read(&analysis, &file("other.velt")), "{read}");
        }
    }
}
