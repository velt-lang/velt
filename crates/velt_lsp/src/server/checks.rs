//! The checks run on a thread of their own, one after the other, so the server hears the client while
//! one runs: a newer text's grammar errors are said at once ([`super::marks`]), and what needs no
//! check is answered. A request that needs the document's check waits for it here. A check of files that
//! have changed since is told to stop (`velt_common::give_up`), so the newer text doesn't wait for it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;

use crossbeam_channel::{Receiver, Sender};
use lsp_server::{ErrorCode, Request, RequestId, Response};
use lsp_types::request::{
    Completion, Formatting, Request as _, SignatureHelpRequest, WorkspaceSymbolRequest,
};
use lsp_types::Url;
use velt_common::give_up::{self, Token};
use velt_common::ice::caught;

use super::marks::Change;
use super::Server;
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
}

/// The server's end of the checks' thread.
pub(super) struct Checks {
    jobs: Sender<Job>,
    pub(super) done: Receiver<Checked>,
    running: Option<Running>,
    /// Requests that wait for the check of a document, in their order.
    waiting: Vec<(Url, Request)>,
    pub(super) packages_changed: bool,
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
        }
    }

    /// The document whose check runs and wasn't told to stop, and the latest change it sees.
    fn of(&self) -> Option<(&Url, u64)> {
        let running = self.running.as_ref().filter(|r| !r.stop.is_given_up());
        running.map(|r| (&r.uri, r.seen))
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
                let waited = self.checks.waiting.iter().any(|(u, _)| u == uri);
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
            let (seen, stop) = (job.seen, job.stop.clone());
            if self.checks.jobs.send(job).is_ok() {
                self.checks.running = Some(Running { uri, seen, stop });
            }
        }
    }

    /// A check ended: says what it found, if the text is still the document's, and answers who waited
    /// for it.
    pub(super) fn finish_check(&mut self, checked: Checked) {
        self.checks.running = None;
        let Checked {
            uri,
            edition,
            seen,
            found,
        } = checked;
        if matches!(found, Found::GivenUp) {
            // Who told it to stop had the document put back among those to check.
            return self.start_check();
        }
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
            // Not where another file changed meanwhile that it may read, and it is to be checked again: it
            // is shown as it is till then, but an answer is of the files as they are.
            if self.analyses.is_fresh(&uri, seen) && !self.pending.contains_key(&uri) {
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
            // Now, not when the client has been quiet for a while.
            self.pending.insert(uri.clone(), Instant::now());
        }
        self.checks.waiting.push((uri, req));
        self.start_check();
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
        for (_, req) in std::mem::take(&mut self.checks.waiting) {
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

    /// `uri` was closed: nobody asks what a check of it finds.
    pub(super) fn end_check_of(&self, uri: &Url) {
        if self.checks.of().is_some_and(|(u, _)| u == uri) {
            self.checks.give_up();
        }
    }

    /// The client doesn't want the answer to request `id` any more.
    pub(super) fn cancel(&mut self, id: &RequestId) {
        let waits = |(_, req): &(Url, Request)| req.id == *id;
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
        let (now, later) = waiting.into_iter().partition(|(u, _)| u == uri);
        self.checks.waiting = later;
        let now: Vec<(Url, Request)> = now;
        for (_, req) in now {
            self.request(req);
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
            (waiting.into_iter()).partition(|(u, req)| u != uri || stands(req));
        self.checks.waiting = left;
        for (_, req) in gone {
            let why = "the document changed before it was checked".to_string();
            let code = ErrorCode::ContentModified as i32;
            self.send(Response::new_err(req.id, code, why).into());
        }
    }
}

fn is_manifest(uri: &Url) -> bool {
    manifest::is_manifest(&documents::uri_to_path(uri))
}
