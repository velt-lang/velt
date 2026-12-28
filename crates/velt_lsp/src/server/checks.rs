//! The checks run on a thread of their own, one after the other, so the server hears the client while
//! one runs: a newer text's grammar errors are said at once ([`super::marks`]), and what needs no
//! check is answered. A request that needs the document's check waits for it here.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;

use crossbeam_channel::{Receiver, Sender};
use lsp_server::{ErrorCode, Request, Response};
use lsp_types::request::{Formatting, Request as _, WorkspaceSymbolRequest};
use lsp_types::Url;
use velt_common::ice::caught;

use super::Server;
use crate::analysis::{self, Analysis};
use crate::{diagnostics, documents, manifest, ProgramLoader};

/// One document to check, with all open documents' texts.
pub(crate) struct Job {
    uri: Url,
    version: i32,
    path: PathBuf,
    overlay: HashMap<PathBuf, String>,
    /// Folders or manifests changed since the last check: what is known of them is read again.
    packages_changed: bool,
}

/// A check that ended; without an analysis where it had an internal error.
pub(crate) struct Checked {
    uri: Url,
    version: i32,
    analysis: Option<Analysis>,
}

/// The server's end of the checks' thread.
pub(super) struct Checks {
    jobs: Sender<Job>,
    pub(super) done: Receiver<Checked>,
    /// The document being checked, at which version.
    running: Option<(Url, i32)>,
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
        let analysis =
            caught(|| analysis::analyze(loader, &job.path, &job.overlay, &mut folders)).ok();
        let checked = Checked {
            uri: job.uri,
            version: job.version,
            analysis,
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

    fn checks(&self, uri: &Url) -> bool {
        self.running.as_ref().is_some_and(|(u, _)| u == uri)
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
                version: doc.version,
                path: doc.path.clone(),
                overlay: self.docs.overlay(),
                packages_changed: std::mem::take(&mut self.checks.packages_changed),
            };
            let version = job.version;
            if self.checks.jobs.send(job).is_ok() {
                self.checks.running = Some((uri, version));
            }
        }
    }

    /// A check ended: says what it found, if the text is still the document's, and answers who waited
    /// for it.
    pub(super) fn finish_check(&mut self, checked: Checked) {
        self.checks.running = None;
        let Checked {
            uri,
            version,
            analysis,
        } = checked;
        if self.docs.get(&uri).map(|d| d.version) == Some(version) {
            match analysis {
                Some(analysis) => {
                    let slow = self.slow.found(&uri);
                    let diags = diagnostics::for_document(&analysis, slow, &|p| self.uri_of(p));
                    if analysis.loaded_cleanly {
                        self.slow.want(&uri);
                    }
                    self.analyses.insert(uri.clone(), analysis);
                    self.publish(uri.clone(), diags, Some(version));
                }
                None => {
                    self.analyses.remove(&uri);
                    eprintln!("velt-lsp: internal error while analyzing {uri}");
                }
            }
            // Not where it is to be checked again, since a document it may import changed: it is shown as
            // it is till then, but an answer is of the latest texts.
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
        if !self.checks.checks(&uri) || self.pending.contains_key(&uri) {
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
        let fresh = self.analyses.contains_key(&uri)
            && !self.pending.contains_key(&uri)
            && !self.checks.checks(&uri);
        (!fresh && !is_manifest(&uri)).then_some(uri)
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

    /// The text of `uri` changed: what was asked of the one before has no answer any more.
    pub(super) fn drop_waiting(&mut self, uri: &Url) {
        let waiting = std::mem::take(&mut self.checks.waiting);
        for (u, req) in waiting {
            if u != *uri {
                self.checks.waiting.push((u, req));
                continue;
            }
            let why = "the document changed before it was checked".to_string();
            let code = ErrorCode::ContentModified as i32;
            self.send(Response::new_err(req.id, code, why).into());
        }
    }
}

fn is_manifest(uri: &Url) -> bool {
    manifest::is_manifest(&documents::uri_to_path(uri))
}
