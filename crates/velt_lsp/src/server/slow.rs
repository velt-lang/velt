//! Slow diagnostics ([`ProgramLoader::slow_diagnostics`](crate::ProgramLoader): the source
//! generators'): one job at a time, on a thread of its own, for a document's latest analysis
//! [`DELAY`] after it (later analyses push it back). What a job finds is published with the
//! document's other diagnostics when it is done, if the document is still at the version the job
//! ran on, and with each later analysis until the next job reports (so an error that stays does
//! not blink out at each edit). Requests never wait for a job.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crossbeam_channel::Receiver;
use lsp_types::Url;
use velt_common::give_up::{self, Token};
use velt_common::ice::caught;
use velt_common::{Diagnostic, Diagnostics, FileId, Span};

use super::marks::Change;
use super::Server;
use crate::diagnostics;

/// Quiet time after a document's analysis before its slow diagnostics run.
const DELAY: Duration = Duration::from_millis(300);

/// The slow diagnostics' jobs and findings.
#[derive(Default)]
pub(super) struct Slow {
    running: Option<Running>,
    /// Documents analyzed since their last job started, with when their job is due.
    wanted: HashMap<Url, Instant>,
    /// What the last finished job of each document found, where it is in the text.
    found: HashMap<Url, Found>,
}

/// What a job found in the document `file` with this `text`.
struct Found {
    file: FileId,
    text: String,
    found: Diagnostics,
}

/// The job running: its document, and where its findings come.
struct Running {
    uri: Url,
    /// The change its analysis had seen.
    seen: u64,
    /// The document's text it ran on: another one since that says the same doesn't end it.
    file: FileId,
    text: String,
    done: Receiver<Diagnostics>,
    stop: Token,
}

impl Slow {
    /// What the last finished job found for `uri`, also when it ran on an earlier version: shown
    /// until the next job reports, so that an error that stays does not blink out at each edit.
    pub(super) fn found(&self, uri: &Url) -> &[Diagnostic] {
        self.found.get(uri).map_or(&[], |f| &f.found[..])
    }

    /// The document `uri` has another text: what was found where it changed is gone, but not where it
    /// changed within that, and the rest is where that text is now.
    pub(super) fn text_changed(&mut self, uri: &Url, text: &str) {
        let Some(f) = self.found.get_mut(uri) else {
            return;
        };
        let change = Change::new(&f.text, text);
        let file = f.file;
        f.found.retain_mut(|d| {
            d.labels
                .iter_mut()
                .filter(|l| l.span.file == file && l.span != Span::DUMMY)
                .all(|l| {
                    let (lo, hi) = (l.span.lo, l.span.hi);
                    let moved = change.moved(lo, hi).or_else(|| change.around(lo, hi));
                    if let Some((lo, hi)) = moved {
                        l.span = Span::new(file, lo, hi);
                    }
                    moved.is_some()
                })
        });
        f.text = text.to_string();
    }

    /// Run a job for `uri`'s analysis after [`DELAY`].
    pub(super) fn want(&mut self, uri: &Url) {
        self.wanted.insert(uri.clone(), Instant::now() + DELAY);
    }

    /// Nobody hears of what the running job finds: it ends as soon as it can.
    pub(super) fn give_up(&self) {
        if let Some(r) = &self.running {
            r.stop.give_up();
        }
    }

    /// Ends the running job unless its document and the change its analysis had seen are `wanted`.
    pub(super) fn end_unless(&self, wanted: impl Fn(&Url, u64) -> bool) {
        if !self
            .running
            .as_ref()
            .is_some_and(|r| wanted(&r.uri, r.seen))
        {
            self.give_up();
        }
    }

    /// `uri` was closed.
    pub(super) fn forget(&mut self, uri: &Url) {
        self.end_unless(|of, _| of != uri);
        self.wanted.remove(uri);
        self.found.remove(uri);
    }

    /// When the next job is due (none while one runs).
    pub(super) fn next_due(&self) -> Option<Instant> {
        match self.running {
            Some(_) => None,
            None => self.wanted.values().min().copied(),
        }
    }

    /// Where the running job's findings come (a channel that never delivers without one).
    pub(super) fn done(&self) -> Receiver<Diagnostics> {
        (self.running.as_ref()).map_or_else(crossbeam_channel::never, |r| r.done.clone())
    }
}

impl Server<'_> {
    /// Start the job of the document whose job is due first, unless one runs.
    pub(super) fn start_slow(&mut self) {
        let now = Instant::now();
        while self.slow.running.is_none() {
            let due = (self.slow.wanted.iter())
                .filter(|(_, at)| **at <= now)
                .min_by_key(|(_, at)| **at)
                .map(|(uri, _)| uri.clone());
            let Some(uri) = due else {
                return;
            };
            self.slow.wanted.remove(&uri);
            // An edit is waiting to be analyzed, or is being: that analysis asks again.
            if self.pending.contains_key(&uri) || self.analyses.fresh(&uri).is_none() {
                continue;
            }
            let (Some(doc), Some(analysis)) = (self.docs.get(&uri), self.analyses.fresh(&uri))
            else {
                continue;
            };
            let (path, seen) = (doc.path.clone(), self.analyses.latest());
            let (file, text) = (analysis.file(), analysis.text().to_string());
            let job = caught(|| {
                let root = analysis.root;
                let asked = analysis
                    .ide
                    .as_ref()
                    .map_or(&[][..], |i| i.asked_generators());
                let (sm, modules) = (&analysis.sm, &analysis.modules);
                (self.loader).slow_diagnostics(&path, sm, modules, root, asked)
            });
            let Ok(Some(job)) = job else {
                // What was found before is of a text that asked.
                if self
                    .slow
                    .found
                    .remove(&uri)
                    .is_some_and(|f| !f.found.is_empty())
                {
                    let diags = diagnostics::for_document(analysis, &[], &|p| self.uri_of(p));
                    let version = doc.version;
                    self.publish(uri, diags, Some(version));
                }
                continue;
            };
            let (tx, rx) = crossbeam_channel::bounded(1);
            let stop = Token::default();
            let told = stop.clone();
            let spawned = std::thread::Builder::new()
                .name("velt-lsp-slow".into())
                .stack_size(crate::SERVER_STACK_BYTES)
                .spawn(move || {
                    // A crash in the job costs its findings, not the server.
                    let job = || caught(|| give_up::until(&told, job));
                    let found = velt_syntax::with_stack_of(crate::SERVER_STACK_BYTES, job);
                    let found = found.ok().flatten().unwrap_or_default();
                    let _ = tx.send(found);
                });
            if spawned.is_ok() {
                let done = rx;
                self.slow.running = Some(Running {
                    uri,
                    seen,
                    file,
                    text,
                    done,
                    stop,
                });
            }
        }
    }

    /// The running job is done with `found`: publish it with its document's diagnostics if the
    /// document did not change since, then start the next job that is due.
    pub(super) fn finish_slow(&mut self, found: Diagnostics) {
        let Some(run) = self.slow.running.take() else {
            return;
        };
        let doc = self.docs.get(&run.uri);
        let version = doc.map(|d| d.version);
        let fresh = !run.stop.is_given_up() && self.analyses.is_fresh(&run.uri, run.seen);
        if version.is_some() && fresh && !self.pending.contains_key(&run.uri) {
            if let Some(analysis) = self.analyses.fresh(&run.uri) {
                let (file, text) = (run.file, run.text);
                let found = Found { file, text, found };
                self.slow.found.insert(run.uri.clone(), found);
                self.slow.text_changed(&run.uri, analysis.text());
                let found = self.slow.found(&run.uri);
                let diags = diagnostics::for_document(analysis, found, &|p| self.uri_of(p));
                self.publish(run.uri, diags, version);
            }
        }
        self.start_slow();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Instant;

    use lsp_server::{Connection, Notification};
    use lsp_types::Url;
    use serde_json::json;
    use velt_common::{Diagnostics, SourceMap};
    use velt_sema::SourceModule;

    use crate::server::{Checks, Server};
    use crate::{analysis, LoadedProgram, ProgramLoader, SlowJob};

    struct Generator(AtomicBool);

    impl ProgramLoader for Generator {
        fn load(
            &self,
            _: &Path,
            _: &HashMap<PathBuf, String>,
            _: &mut SourceMap,
            _: &mut Diagnostics,
        ) -> Result<LoadedProgram, String> {
            unreachable!("the check is held in the job channel")
        }

        fn slow_diagnostics(
            &self,
            _: &Path,
            _: &SourceMap,
            _: &[SourceModule],
            _: usize,
            _: &[velt_sema::generated::Asked],
        ) -> Option<SlowJob> {
            self.0.store(true, Ordering::SeqCst);
            None
        }
    }

    #[test]
    fn a_generator_due_during_the_next_check_cannot_use_the_old_analysis() {
        let (connection, _client) = Connection::memory();
        let (jobs, held) = crossbeam_channel::unbounded();
        let (_done, results) = crossbeam_channel::unbounded();
        let loader = Generator(AtomicBool::new(false));
        let mut server = Server::for_tests(&connection, &loader, Checks::new(jobs, results));
        let path = std::env::temp_dir().join("old_generator.velt");
        let uri = Url::from_file_path(&path).unwrap();
        let text = "function main() {}";
        server.docs.open(uri.clone(), text.into(), 1);
        let seen = server.analyses.latest();
        (server.analyses).keep(&uri, analysis::parsed(&path, text), seen);
        // Make the first job due, but let the edit and its check win the race with the timer.
        server.slow.wanted.insert(uri.clone(), Instant::now());
        let params = json!({
            "textDocument": { "uri": uri, "version": 2 },
            "contentChanges": [{ "text": "function main() {" }],
        });
        server.notification(Notification::new("textDocument/didChange".into(), params));
        server.pending.insert(uri.clone(), Instant::now());
        server.start_check();
        assert_eq!(held.len(), 1);
        server.start_slow();
        assert!(
            !loader.0.load(Ordering::SeqCst),
            "started a generator for the old text"
        );
    }
}
