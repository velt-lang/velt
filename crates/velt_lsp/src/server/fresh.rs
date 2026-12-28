//! Which analyses are of the files as they are now. An answer that looks into another file's module is
//! only as fresh as all the files the analysis read: every change of a file, by the client or on disk,
//! has a number, an analysis carries the one it began with, and each open document that of the latest
//! change that may matter to it. This is the one place that says so, and the only one that has the
//! analyses: what is asked of a document gets one that is up to date ([`Analyses::fresh`]), and what
//! looks into another document its module as its text is now ([`Server::current`]).

use std::collections::HashMap;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use lsp_types::Url;

use super::{Server, DEBOUNCE};
use crate::analysis::{self, Analysis};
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
            self.matters_to(&path, what, due + DEBOUNCE);
        }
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
        self.matters_to(path, what, Instant::now() + DEBOUNCE);
        self.end_stale();
    }

    /// Something every open document may depend on changed: a manifest, or a folder.
    pub(super) fn all_changed(&mut self) {
        self.analyses.latest += 1;
        self.matters_to(Path::new(""), What::Existence, Instant::now() + DEBOUNCE);
        self.end_stale();
    }

    /// Notes for each open document whether the latest change, of the file at `path`, may matter to it,
    /// and has those checked when `due`, or as soon as they are to be anyway.
    fn matters_to(&mut self, path: &Path, what: What, due: Instant) {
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
                self.pending.entry(uri).or_insert(due);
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

/// May the program of `analysis` have read the file at `path`? The same file may be written in two ways.
pub(super) fn may_read(analysis: &Analysis, path: &Path) -> bool {
    let name = |p: &Path| p.file_name().map(|n| n.to_ascii_lowercase());
    // A link may have another name than its file.
    let real = resolved(path);
    let names = [name(path), real.as_deref().and_then(name)];
    !analysis.loaded_whole
        || analysis.sm.files().any(|(_, f)| {
            // (The names first: few files have the same.)
            f.path == path
                || names.contains(&name(&f.path))
                    && match (&real, resolved(&f.path)) {
                        (Some(a), Some(b)) => *a == b,
                        _ => true,
                    }
        })
}

/// `path` without links; of a file that isn't on disk its folder's.
fn resolved(path: &Path) -> Option<PathBuf> {
    let folder = || Some(path.parent()?.canonicalize().ok()?.join(path.file_name()?));
    path.canonicalize().ok().or_else(folder)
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A change is told of by the link's name, and the program read the file it leads to.
    #[cfg(unix)]
    #[test]
    fn a_link_is_the_file_it_leads_to() {
        let dir = tempfile::tempdir().unwrap();
        let file = |name: &str| dir.path().join(name);
        for name in ["dep.velt", "other.velt"] {
            std::fs::write(file(name), "").unwrap();
        }
        std::os::unix::fs::symlink(file("dep.velt"), file("alias.velt")).unwrap();
        let mut analysis = analysis::parsed(&file("dep.velt"), "");
        analysis.loaded_whole = true;
        assert!(may_read(&analysis, &file("alias.velt")));
        assert!(may_read(&analysis, &file("dep.velt")));
        assert!(!may_read(&analysis, &file("other.velt")));
    }
}
