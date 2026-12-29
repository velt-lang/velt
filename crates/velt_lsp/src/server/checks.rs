//! The checks run on a thread of their own, one after the other, so the server hears the client while
//! one runs: a newer text's grammar errors are said at once ([`super::marks`]), and what needs no
//! check is answered. A request that needs the document's check waits for it here. A check of files that
//! have changed since is told to stop (`velt_common::give_up`), so the newer text doesn't wait for it.
//! What a check reads is known when it has ended: a change that only may matter to it stops it once and
//! not where a request waits, so that a file that changes all the time doesn't keep it from its end. It
//! is looked at then whether it read that file.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender};
use lsp_server::{ErrorCode, Request, RequestId, Response};
use lsp_types::request::{
    CodeActionRequest, CodeLensRequest, Completion, DocumentHighlightRequest,
    DocumentSymbolRequest, Formatting, InlayHintRequest, Request as _,
    SemanticTokensFullDeltaRequest, SemanticTokensFullRequest, SemanticTokensRangeRequest,
    SignatureHelpRequest, WorkspaceSymbolRequest,
};
use lsp_types::Url;
use velt_common::give_up::{self, Token};
use velt_common::ice::caught;

use super::fresh::may_read;
use super::marks::Change;
use super::says_same::{all_along, Moved};
use super::{Server, BROKEN};
use crate::analysis::{self, Analysis};
use crate::line_index::LineIndex;
use crate::{diagnostics, documents, manifest, ProgramLoader};

/// One document to check, with all open documents' texts.
pub(crate) struct Job {
    uri: Url,
    /// Which text of it.
    edition: u64,
    /// The latest change of a file it sees ([`super::fresh`]).
    seen: u64,
    path: PathBuf,
    overlay: HashMap<PathBuf, String>,
    /// Folders or manifests changed since the last check: what is known of them is read again.
    packages_changed: bool,
    stop: Token,
}

/// A check that ended.
pub(crate) struct Checked {
    uri: Url,
    edition: u64,
    seen: u64,
    found: Found,
}

enum Found {
    Analysis(Box<Analysis>),
    /// It had an internal error.
    Crash,
    /// It was told to stop.
    GivenUp,
}

/// The check that runs: its document, and the latest change it sees.
struct Running {
    uri: Url,
    seen: u64,
    stop: Token,
    /// The number of the document's text, as long as that says the same as the one it began with.
    edition: u64,
    /// Files that changed since and that it may have read.
    unsure: Vec<PathBuf>,
    /// Those that say the same since.
    moved: Vec<Moved>,
}

/// A request that waits for the check of `uri`.
struct Waiting {
    uri: Url,
    req: Request,
    /// How many checks it waited for that were of older files when they ended.
    tries: u8,
}

/// So many checks a request waits for. It isn't answered then, never by older files.
const TRIES: u8 = 3;

/// The server's end of the checks' thread.
pub(super) struct Checks {
    jobs: Sender<Job>,
    pub(super) done: Receiver<Checked>,
    running: Option<Running>,
    /// Requests that wait for the check of a document, in their order.
    waiting: Vec<Waiting>,
    pub(super) packages_changed: bool,
    /// Documents whose check was stopped by a change that only may have mattered to it.
    stopped: HashSet<Url>,
}

/// The checks' thread: checks what comes until the server is gone.
pub(crate) fn work(loader: &dyn ProgramLoader, jobs: &Receiver<Job>, done: &Sender<Checked>) {
    // The packages' `tsCompat` folders.
    let mut folders = crate::lint::FolderCache::default();
    for job in jobs {
        if job.packages_changed {
            folders.clear();
        }
        let check = || analysis::analyze(loader, &job.path, &job.overlay, &mut folders);
        let found = match caught(|| give_up::until(&job.stop, check)) {
            Ok(Some(analysis)) => Found::Analysis(analysis.into()),
            Ok(None) => Found::GivenUp,
            Err(_) => Found::Crash,
        };
        let checked = Checked {
            uri: job.uri,
            edition: job.edition,
            seen: job.seen,
            found,
        };
        if done.send(checked).is_err() {
            return;
        }
    }
}

impl Checks {
    pub(super) fn new(jobs: Sender<Job>, done: Receiver<Checked>) -> Checks {
        Checks {
            jobs,
            done,
            running: None,
            waiting: vec![],
            packages_changed: false,
            stopped: HashSet::new(),
        }
    }

    /// The document whose check runs and wasn't told to stop, and the latest change it sees.
    fn of(&self) -> Option<(&Url, u64)> {
        let running = self.running.as_ref().filter(|r| !r.stop.is_given_up());
        running.map(|r| (&r.uri, r.seen))
    }

    /// The document `uri` has a new text, `edition`, that says the same: what the check that runs finds is
    /// moved along when it comes.
    pub(super) fn moved(&mut self, uri: &Url, edition: u64, moved: Moved) {
        if let Some(r) = &mut self.running {
            r.moved.push(moved);
            if r.uri == *uri {
                r.edition = edition;
            }
        }
    }

    /// Nobody waits for the check that runs any more: it ends as soon as it can.
    pub(super) fn give_up(&self) {
        if let Some(r) = &self.running {
            r.stop.give_up();
        }
    }
}

impl Server<'_> {
    /// When there is something to start: the next document that is due, and while a check runs only
    /// a manifest, which needs none.
    pub(super) fn next_due(&self) -> Option<Instant> {
        let idle = self.checks.running.is_none();
        let due = (self.pending.iter()).filter(|(uri, _)| idle || is_manifest(uri));
        due.map(|(_, due)| *due).min()
    }

    /// Starts the check of a document whose time has come, unless one runs: first one that a request
    /// waits for. Manifests are looked at here.
    pub(super) fn start_check(&mut self) {
        let now = Instant::now();
        let mut due: Vec<(bool, Instant, Url)> = (self.pending.iter())
            .filter(|(_, due)| **due <= now)
            .map(|(uri, due)| {
                let waited = self.is_waited_for(uri);
                (!waited, *due, uri.clone())
            })
            .collect();
        due.sort();
        for (_, _, uri) in due {
            if is_manifest(&uri) {
                if caught(|| self.refresh_manifest(&uri)).is_err() {
                    self.pending.remove(&uri);
                    eprintln!("velt-lsp: internal error while reading {uri}");
                }
                continue;
            }
            if self.checks.running.is_some() {
                continue;
            }
            self.pending.remove(&uri);
            let Some(doc) = self.docs.get(&uri) else {
                continue;
            };
            let job = Job {
                uri: uri.clone(),
                edition: doc.edition,
                seen: self.analyses.latest(),
                path: doc.path.clone(),
                overlay: self.docs.overlay(),
                packages_changed: std::mem::take(&mut self.checks.packages_changed),
                stop: Token::default(),
            };
            let (seen, edition, stop) = (job.seen, job.edition, job.stop.clone());
            if self.checks.jobs.send(job).is_ok() {
                self.checks.running = Some(Running {
                    uri,
                    seen,
                    stop,
                    edition,
                    unsure: vec![],
                    moved: vec![],
                });
            }
        }
    }

    /// A check ended: says what it found, if the text is still the document's, and answers who waited
    /// for it.
    pub(super) fn finish_check(&mut self, checked: Checked) {
        let run = self.checks.running.take();
        let Checked {
            uri,
            edition,
            seen,
            mut found,
        } = checked;
        let (unsure, moved, edition) = run.map_or((vec![], vec![], edition), |r| {
            (r.unsure, r.moved, r.edition)
        });
        let read_older = match &mut found {
            Found::Analysis(a) => unsure.iter().any(|p| may_read(a, p)) || !all_along(&moved, a),
            Found::Crash => false,
            Found::GivenUp => true,
        };
        if read_older || !self.analyses.is_fresh(&uri, seen) {
            // Of files as they were: nothing is said of it, and its document is checked again.
            // (Another text of it since is due already, or has a grammar error and waits to be asked about.)
            if self.docs.get(&uri).is_some_and(|d| d.edition == edition) {
                self.count_try(&uri);
                self.pending.entry(uri).or_insert_with(Instant::now);
            }
            return self.start_check();
        }
        self.checks.stopped.remove(&uri);
        // None of the changes since matters to it.
        let seen = self.analyses.latest();
        let doc = self.docs.get(&uri).filter(|d| d.edition == edition);
        if let Some(version) = doc.map(|d| d.version) {
            match found {
                Found::Analysis(analysis) => {
                    let slow = self.slow.found(&uri);
                    let diags = diagnostics::for_document(&analysis, slow, &|p| self.uri_of(p));
                    if analysis.loaded_cleanly {
                        self.slow.want(&uri);
                    }
                    self.analyses.keep(&uri, *analysis, seen);
                    self.publish(uri.clone(), diags, Some(version));
                }
                Found::Crash | Found::GivenUp => {
                    self.analyses.crashed(&uri);
                    eprintln!("velt-lsp: internal error while analyzing {uri}");
                }
            }
            if !self.pending.contains_key(&uri) {
                self.answer_waiting(&uri);
            }
        }
        self.start_check();
    }

    /// Answers `req` now, or once its document is checked where it needs that.
    pub(super) fn take_request(&mut self, req: Request) {
        let Some(uri) = self.waits_for(&req) else {
            return self.request(req);
        };
        if !self.is_being_checked(&uri) || self.pending.contains_key(&uri) {
            // Now, not when the client has been quiet for a while. But after each letter it asks some by
            // itself, and a text that doesn't parse is mostly on its way to one that does.
            let quiet = by_itself(&req.method) && self.is_broken(&uri);
            let due = Instant::now() + if quiet { BROKEN } else { Duration::ZERO };
            let known = self.pending.entry(uri.clone()).or_insert(due);
            *known = due.min(*known);
        }
        self.checks.waiting.push(Waiting { uri, req, tries: 0 });
        self.start_check();
    }

    /// Does a request wait for the check of `uri`?
    pub(super) fn is_waited_for(&self, uri: &Url) -> bool {
        self.checks.waiting.iter().any(|w| w.uri == *uri)
    }

    /// Does the text of `uri` have a grammar error?
    pub(super) fn is_broken(&self, uri: &Url) -> bool {
        self.shown.get(uri).is_some_and(|s| s.is_broken())
    }

    /// The open document whose check `req` needs and that isn't there yet.
    fn waits_for(&self, req: &Request) -> Option<Url> {
        if [Formatting::METHOD, WorkspaceSymbolRequest::METHOD].contains(&&*req.method) {
            return None;
        }
        let uri = &req.params["textDocument"]["uri"];
        // (`completionItem/resolve` names it in the item's data.)
        let uri = uri.as_str().or(req.params["data"]["uri"].as_str())?;
        let uri = Url::parse(uri).ok()?;
        self.docs.get(&uri)?;
        let fresh = self.analyses.fresh(&uri).is_some()
            && !self.pending.contains_key(&uri)
            && !self.is_being_checked(&uri);
        (!fresh && !is_manifest(&uri)).then_some(uri)
    }

    /// The server ends: whoever still waits is told.
    pub(super) fn end_waiting(&mut self) {
        for Waiting { req, .. } in std::mem::take(&mut self.checks.waiting) {
            let code = ErrorCode::ServerCancelled as i32;
            let why = "the server shuts down".to_string();
            self.send(Response::new_err(req.id, code, why).into());
        }
    }

    /// Is `uri` being checked with the files as they are now?
    pub(super) fn is_being_checked(&self, uri: &Url) -> bool {
        let running = self.checks.of();
        running.is_some_and(|(u, seen)| u == uri && self.analyses.is_fresh(uri, seen))
    }

    /// Ends what runs on files that have changed since: the check, whose document is among those to
    /// check again, and the generators' job, which the next analysis asks for again.
    pub(super) fn end_stale(&mut self) {
        if (self.checks.of()).is_some_and(|(uri, seen)| !self.analyses.is_fresh(uri, seen)) {
            self.checks.give_up();
        }
        self.slow
            .end_unless(|uri, seen| self.analyses.is_fresh(uri, seen));
    }

    /// The file at `path` has another text, which may matter to `uri`, whose check runs: is that to be
    /// looked at when the check ends, instead of stopping it?
    pub(super) fn looks_later(&mut self, uri: &Url, path: &Path) -> bool {
        if !self.is_being_checked(uri) {
            return false;
        }
        let waited = self.is_waited_for(uri);
        let later = waited || !self.checks.stopped.insert(uri.clone());
        if let Some(r) = self.checks.running.as_mut().filter(|_| later) {
            r.unsure.push(path.to_path_buf());
        }
        later
    }

    /// `uri` was closed: nobody asks what a check of it finds.
    pub(super) fn end_check_of(&mut self, uri: &Url) {
        self.checks.stopped.remove(uri);
        if self.checks.of().is_some_and(|(u, _)| u == uri) {
            self.checks.give_up();
        }
    }

    /// The client doesn't want the answer to request `id` any more.
    pub(super) fn cancel(&mut self, id: &RequestId) {
        let waits = |w: &Waiting| w.req.id == *id;
        if let Some(at) = self.checks.waiting.iter().position(waits) {
            self.checks.waiting.remove(at);
            let code = ErrorCode::RequestCanceled as i32;
            let why = "the client cancelled it".to_string();
            self.send(Response::new_err(id.clone(), code, why).into());
        }
    }

    /// Answers what waited for the check of `uri`.
    pub(super) fn answer_waiting(&mut self, uri: &Url) {
        let waiting = std::mem::take(&mut self.checks.waiting);
        let (now, later): (Vec<_>, _) = waiting.into_iter().partition(|w| w.uri == *uri);
        self.checks.waiting = later;
        for w in now {
            self.request(w.req);
        }
    }

    /// The text of `uri` was `old`: what was asked of it has no answer any more. But a completion or
    /// a signature asked for where the text is still the same is waited for on: a client that hears it
    /// is gone doesn't ask again for the word that is being typed.
    pub(super) fn drop_waiting(&mut self, uri: &Url, old: &str) {
        let Some(doc) = self.docs.get(uri) else {
            return;
        };
        let change = Change::new(old, &doc.text);
        let index = LineIndex::new(old);
        let stands = |req: &Request| {
            [Completion::METHOD, SignatureHelpRequest::METHOD].contains(&&*req.method)
                && serde_json::from_value(req.params["position"].clone())
                    .is_ok_and(|at| change.is_before(index.offset(at)))
        };
        let waiting = std::mem::take(&mut self.checks.waiting);
        let (left, gone): (Vec<_>, Vec<_>) =
            (waiting.into_iter()).partition(|w| w.uri != *uri || stands(&w.req));
        self.checks.waiting = left;
        self.answer_modified(gone, "the document changed before it was checked");
    }

    /// A check of `uri` was of older files when it ended, though its text is still the same: who waited
    /// for it often enough is told. A file that keeps changing would keep them waiting for ever.
    fn count_try(&mut self, uri: &Url) {
        let mut waiting = std::mem::take(&mut self.checks.waiting);
        for w in waiting.iter_mut().filter(|w| w.uri == *uri) {
            w.tries += 1;
        }
        let (gone, left): (Vec<_>, _) = waiting.into_iter().partition(|w| w.tries >= TRIES);
        self.checks.waiting = left;
        self.answer_modified(gone, "files it reads kept changing while it was checked");
    }

    /// Editors take this answer quietly, and may ask again.
    fn answer_modified(&self, gone: Vec<Waiting>, why: &str) {
        for Waiting { req, .. } in gone {
            let code = ErrorCode::ContentModified as i32;
            self.send(Response::new_err(req.id, code, why.to_string()).into());
        }
    }
}

/// Does a client ask this after each edit, without its user?
fn by_itself(method: &str) -> bool {
    [
        CodeActionRequest::METHOD,
        CodeLensRequest::METHOD,
        DocumentHighlightRequest::METHOD,
        DocumentSymbolRequest::METHOD,
        InlayHintRequest::METHOD,
        SemanticTokensFullDeltaRequest::METHOD,
        SemanticTokensFullRequest::METHOD,
        SemanticTokensRangeRequest::METHOD,
    ]
    .contains(&method)
}

fn is_manifest(uri: &Url) -> bool {
    manifest::is_manifest(&documents::uri_to_path(uri))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use lsp_server::{Connection, Notification};
    use serde_json::json;
    use velt_common::{Diagnostic, Diagnostics, SourceMap, Span};

    use super::*;
    use crate::LoadedProgram;

    struct NoLoader;

    impl ProgramLoader for NoLoader {
        fn load(
            &self,
            _: &Path,
            _: &HashMap<PathBuf, String>,
            _: &mut SourceMap,
            _: &mut Diagnostics,
        ) -> Result<LoadedProgram, String> {
            unreachable!("the test makes the checks")
        }
    }

    /// A check may have passed its last place to stop when a file it read changes.
    #[test]
    fn a_check_that_ended_before_it_heard_is_not_shown() {
        let (connection, client) = Connection::memory();
        let (jobs, held) = crossbeam_channel::unbounded();
        let (_done, results) = crossbeam_channel::unbounded();
        let mut server = Server::for_tests(&connection, &NoLoader, Checks::new(jobs, results));
        let path = std::env::temp_dir().join("late_stop.velt");
        let uri = Url::from_file_path(&path).unwrap();
        let text = "function main() {}";
        server.docs.open(uri.clone(), text.into(), 1);
        server.pending.insert(uri.clone(), Instant::now());
        server.start_check();
        let job: Job = held.try_recv().unwrap();
        let ended = |job: Job| {
            let mut analysis = analysis::parsed(&path, text);
            let span = Span::new(analysis.file(), 0, 8);
            analysis
                .diagnostics
                .push(Diagnostic::error("of then", span));
            Checked {
                uri: job.uri,
                edition: job.edition,
                seen: job.seen,
                found: Found::Analysis(analysis.into()),
            }
        };
        let checked = ended(job);
        // A file that wasn't there is now.
        let made = Url::from_file_path(std::env::temp_dir().join("late_made.velt")).unwrap();
        let params = json!({ "changes": [{ "uri": made, "type": 1 }] });
        let method = "workspace/didChangeWatchedFiles";
        server.notification(Notification::new(method.into(), params));
        server.finish_check(checked);
        assert!(client.receiver.try_recv().is_err(), "it was shown");
        assert!(server.analyses.fresh(&uri).is_none());
        // It is checked again, and that is shown.
        server.pending.insert(uri.clone(), Instant::now());
        server.start_check();
        server.finish_check(ended(held.try_recv().unwrap()));
        assert!(client.receiver.try_recv().is_ok());
        assert!(server.analyses.fresh(&uri).is_some());
    }
}
