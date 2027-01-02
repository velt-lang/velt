//! The server: handshake, main loop, document notifications and the analysis cache.
//!
//! Diagnostics are debounced: an edit schedules its document (and those open that may read it, [`fresh`])
//! for analysis [`DEBOUNCE`] later; further edits push the deadline back. The analyses
//! run on a thread of their own, one at a time ([`checks`]). A request on a document with a pending
//! analysis waits for it, so answers always match the latest text. What needs no check, a text's
//! grammar errors first of all, is said when the text comes ([`marks`]).
//! Closing a `package.velt`, a manifest changing on disk and a folder appearing or disappearing
//! schedule every open document too: they decide which files are in `tsCompat` folders.
//! Diagnostics too slow for every edit (the source generators') follow each analysis on a thread
//! of their own ([`slow`]).

mod checks;
mod completion;
mod features;
mod fresh;
mod importers;
mod marks;
mod renames;
mod requests;
mod says_same;
mod slow;
mod sources;
mod tokens;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender};
use lsp_server::{Connection, Message, Notification, Request, RequestId};
use lsp_types::notification::{
    Cancel, DidChangeTextDocument, DidChangeWatchedFiles, DidCloseTextDocument,
    DidOpenTextDocument, DidSaveTextDocument, Notification as _, PublishDiagnostics,
};
use lsp_types::request::{RegisterCapability, Request as _, Shutdown};
use lsp_types::{FileChangeType, PublishDiagnosticsParams, Url};
use velt_common::ice::caught;

use crate::analysis::Analysis;
use crate::disk_index::DiskIndex;
use crate::documents::{self, Documents};
use crate::imports::ImportHelp;
use crate::registry::RegistryData;
use crate::{manifest, workspace_symbols, ProgramLoader};
pub(crate) use checks::work as check;
use checks::{Checked, Checks};
use fresh::{beside_disk, Analyses, What};
#[cfg(test)]
pub(crate) use says_same::moved_along;

/// Quiet time after an edit before the document is re-analyzed.
const DEBOUNCE: Duration = Duration::from_millis(300);
/// Quiet time after an edit that leaves the document with a grammar error, before it is analyzed for
/// what the client asks by itself. A check would find nothing but that error.
const BROKEN: Duration = Duration::from_secs(1);
/// How often an open manifest is re-checked while registry data is being fetched.
const REGISTRY_POLL: Duration = Duration::from_millis(250);

/// Handshake with the client, then serve until `exit` or disconnection.
/// `jobs`, `done`: the way to the thread that runs [`check`], and back.
pub(crate) fn run(
    connection: &Connection,
    loader: &dyn ProgramLoader,
    jobs: Sender<checks::Job>,
    done: Receiver<checks::Checked>,
) -> Result<(), String> {
    let (id, params) = connection
        .initialize_start()
        .map_err(|e| format!("language server handshake failed: {e}"))?;
    let run_lenses = run_lenses(&params);
    let result = serde_json::json!({
        "capabilities": requests::capabilities(run_lenses),
        "serverInfo": { "name": "velt-lsp", "version": env!("CARGO_PKG_VERSION") },
    });
    connection
        .initialize_finish(id, result)
        .map_err(|e| format!("language server handshake failed: {e}"))?;
    watch_files(connection, &params);
    let mut server = Server {
        connection,
        loader,
        docs: Documents::default(),
        analyses: Analyses::default(),
        pending: HashMap::new(),
        roots: workspace_symbols::roots_from_init(&params),
        sent_tokens: HashMap::new(),
        next_result_id: 0,
        disk_symbols: DiskIndex::default(),
        registry: RegistryData::default(),
        checks: Checks::new(jobs, done),
        shown: HashMap::new(),
        imports: Default::default(),
        run_lenses,
        slow: Default::default(),
    };
    let served = server.main_loop();
    // Nobody hears of what still runs, and the process waits for it.
    server.checks.give_up();
    server.slow.give_up();
    served
}

/// Whether the client asked for the "▶ Run | Debug" code lenses (`initializationOptions:
/// {"runLenses": true}`): they run commands of the client (`velt.runFile`, `velt.debugFile`),
/// which only the VS Code extension has.
fn run_lenses(init: &serde_json::Value) -> bool {
    init["initializationOptions"]["runLenses"]
        .as_bool()
        .unwrap_or(false)
}

struct Server<'a> {
    connection: &'a Connection,
    loader: &'a dyn ProgramLoader,
    docs: Documents,
    /// The latest analysis per open document, and whether it is up to date.
    analyses: Analyses,
    /// Documents awaiting (re-)analysis, with the time it is due.
    pending: HashMap<Url, Instant>,
    /// Workspace folders (searched by workspace symbols).
    roots: Vec<PathBuf>,
    /// The semantic tokens last sent per document, with their result id (for deltas).
    sent_tokens: HashMap<Url, (String, Vec<lsp_types::SemanticToken>)>,
    /// The last semantic tokens result id handed out.
    next_result_id: u64,
    /// Symbols of the workspace folders' files.
    disk_symbols: DiskIndex,
    /// Package indexes and searches for `package.velt`, fetched in the background.
    registry: RegistryData,
    checks: Checks,
    /// The marks shown per open document.
    shown: HashMap<Url, marks::Shown>,
    /// Parsed exports of modules outside the analyzed programs (import completion, auto-import).
    imports: ImportHelp,
    /// Serve the run and debug code lenses ([`run_lenses`]).
    run_lenses: bool,
    /// The slow diagnostics' jobs and findings.
    slow: slow::Slow,
}

/// Id of the request registering the file watcher.
const WATCH_REQUEST: &str = "velt-watch";

/// Ask the client to report changes of source files (`.velt`, `.ts`, `.tsx`) if it can (dynamic
/// registration of `workspace/didChangeWatchedFiles`). The index relies on the events once the
/// client answers the request successfully.
fn watch_files(connection: &Connection, init: &serde_json::Value) {
    let supported = init["capabilities"]["workspace"]["didChangeWatchedFiles"]
        ["dynamicRegistration"]
        .as_bool()
        .unwrap_or(false);
    if supported {
        let params = serde_json::json!({ "registrations": [{
            "id": "velt-source-files",
            "method": DidChangeWatchedFiles::METHOD,
            // Source files, and creations and deletions of anything (folders are reported by
            // their own path: kind 5 = create + delete).
            "registerOptions": { "watchers": [
                { "globPattern": "**/*.{velt,ts,tsx}" },
                { "globPattern": "**/*", "kind": 5 },
            ] },
        }] });
        let id = RequestId::from(WATCH_REQUEST.to_string());
        let req = Request::new(id, RegisterCapability::METHOD.into(), params);
        let _ = connection.sender.send(req.into());
    }
}

/// Whether a watched-file event for `path` can change which files are in `tsCompat` folders, or
/// which folders an open manifest misses: a manifest saved elsewhere, or a folder created or
/// deleted in a package (a deleted path is gone, so anything but a source file counts). Paths
/// the source walk never enters (`.git/`, `node_modules/`, `target/`, …) don't, which keeps a
/// busy `.git/` from re-analyzing the open documents.
pub(crate) fn affects_packages(path: &Path, created: bool, deleted: bool) -> bool {
    if manifest::is_manifest(path) {
        return true;
    }
    let Some(root) = path.parent().and_then(vpm::manifest::find_package_root) else {
        return false;
    };
    let skipped = path.strip_prefix(&root).map_or(true, |rel| {
        rel.components().any(|c| {
            let name = c.as_os_str().to_string_lossy();
            name.starts_with('.') || vpm::sources::SKIPPED_DIRS.contains(&name.as_ref())
        })
    });
    !skipped && ((created && path.is_dir()) || (deleted && !vpm::sources::is_source_file(path)))
}

/// What the main loop waits for.
enum Event {
    /// A message from the client (`Some(None)`: the time of the next due work came first; `None`:
    /// the client is gone).
    Message(Option<Option<Message>>),
    /// The slow diagnostics' job is done.
    SlowDone(velt_common::Diagnostics),
    /// A document's check has ended (`None`: the thread is gone, which only a crash of it is).
    Checked(Option<Box<Checked>>),
}

impl Server<'_> {
    fn main_loop(&mut self) -> Result<(), String> {
        loop {
            let next = self.next_due().into_iter().chain(self.slow.next_due());
            let next = next.min();
            let timer = next.map_or_else(crossbeam_channel::never, crossbeam_channel::at);
            let slow_done = self.slow.done();
            let event = crossbeam_channel::select! {
                recv(self.connection.receiver) -> msg => Event::Message(msg.ok().map(Some)),
                recv(slow_done) -> found => Event::SlowDone(found.unwrap_or_default()),
                recv(self.checks.done) -> checked => Event::Checked(checked.ok().map(Box::new)),
                recv(timer) -> _ => Event::Message(Some(None)),
            };
            let received = match event {
                Event::Message(Some(msg)) => msg,
                Event::Message(None) => return Ok(()),
                Event::SlowDone(found) => {
                    self.finish_slow(found);
                    continue;
                }
                Event::Checked(Some(checked)) => {
                    self.finish_check(*checked);
                    continue;
                }
                Event::Checked(None) => return Err("the thread that checks is gone".into()),
            };
            match received {
                None => {
                    self.start_check();
                    self.start_slow();
                }
                Some(Message::Request(req)) => {
                    if req.method == Shutdown::METHOD {
                        self.end_waiting();
                    }
                    let shutdown = self
                        .connection
                        .handle_shutdown(&req)
                        .map_err(|e| format!("language server shutdown failed: {e}"))?;
                    if shutdown {
                        return Ok(());
                    }
                    self.take_request(req);
                }
                Some(Message::Notification(n)) if n.method == "exit" => return Ok(()),
                Some(Message::Notification(n)) => self.notification(n),
                Some(Message::Response(r)) => {
                    // The file watcher counts once the client accepted it.
                    if r.id == RequestId::from(WATCH_REQUEST.to_string())
                        && r.response_result.is_ok()
                    {
                        self.disk_symbols.watched = true;
                    }
                }
            }
        }
    }

    fn notification(&mut self, n: Notification) {
        let method = n.method.clone();
        let handled = caught(|| self.document_notification(n));
        match handled {
            Ok(Ok(())) => {}
            Ok(Err(e)) => eprintln!("velt-lsp: bad `{method}` notification: {e}"),
            Err(_) => eprintln!("velt-lsp: internal error while handling `{method}`"),
        }
    }

    fn document_notification(&mut self, n: Notification) -> Result<(), serde_json::Error> {
        match n.method.as_str() {
            DidOpenTextDocument::METHOD => {
                let p: lsp_types::DidOpenTextDocumentParams = serde_json::from_value(n.params)?;
                let doc = p.text_document;
                let new = beside_disk(&documents::uri_to_path(&doc.uri), &doc.text);
                self.docs.open(doc.uri.clone(), doc.text, doc.version);
                self.say_at_once(&doc.uri);
                self.text_changed(&doc.uri, new, Duration::ZERO);
            }
            DidChangeTextDocument::METHOD => {
                let p: lsp_types::DidChangeTextDocumentParams = serde_json::from_value(n.params)?;
                // Full sync: the last change carries the whole text.
                if let Some(change) = p.content_changes.into_iter().last() {
                    let doc = p.text_document;
                    let old = self.docs.get(&doc.uri).map(|d| d.text.clone());
                    self.docs.change(&doc.uri, change.text, doc.version);
                    let old = old.unwrap_or_default();
                    self.drop_waiting(&doc.uri, &old);
                    let is_manifest = manifest::is_manifest(&documents::uri_to_path(&doc.uri));
                    if !self.say_at_once(&doc.uri) && !is_manifest {
                        self.broken(&doc.uri);
                        return Ok(());
                    }
                    if self.only_moved(&doc.uri, &old) {
                        return Ok(());
                    }
                    let what = match is_manifest {
                        true => What::Existence,
                        false => What::Text,
                    };
                    self.text_changed(&doc.uri, Some(what), DEBOUNCE);
                }
            }
            DidSaveTextDocument::METHOD => {
                let p: lsp_types::DidSaveTextDocumentParams = serde_json::from_value(n.params)?;
                let uri = p.text_document.uri;
                let is_manifest = manifest::is_manifest(&documents::uri_to_path(&uri));
                if is_manifest {
                    self.all_changed();
                }
                // The text is the one that was checked, or is being. What else changed on disk is heard of
                // by itself, but from a client that doesn't tell: there a save asks for a look at it.
                let known = self.analyses.fresh(&uri).is_some() || self.is_being_checked(&uri);
                let look = is_manifest || !self.disk_symbols.watched || !known;
                if look && self.docs.get(&uri).is_some() {
                    self.pending.insert(uri, Instant::now());
                }
            }
            DidChangeWatchedFiles::METHOD => {
                let p: lsp_types::DidChangeWatchedFilesParams = serde_json::from_value(n.params)?;
                let mut packages_changed = false;
                for change in p.changes {
                    let path = documents::uri_to_path(&change.uri);
                    let deleted = change.typ == FileChangeType::DELETED;
                    self.disk_symbols.changed(&self.roots, &path, deleted);
                    self.imports.forget(&path);
                    let created = change.typ == FileChangeType::CREATED;
                    if vpm::sources::is_source_file(&path) || !(created || deleted) {
                        let what = match created || deleted {
                            true => What::Existence,
                            false => What::Text,
                        };
                        self.file_changed(&path, what);
                    }
                    packages_changed |= affects_packages(&path, created, deleted);
                }
                if packages_changed {
                    self.checks.packages_changed = true;
                    self.all_changed();
                }
            }
            DidCloseTextDocument::METHOD => {
                let p: lsp_types::DidCloseTextDocumentParams = serde_json::from_value(n.params)?;
                let uri = p.text_document.uri;
                self.end_check_of(&uri);
                let closed = self.docs.get(&uri);
                let closed = closed.map(|d| (d.path.clone(), beside_disk(&d.path, &d.text)));
                self.docs.close(&uri);
                self.analyses.forget(&uri);
                // Who imports it reads the file on disk from now on.
                if let Some((path, Some(what))) = closed {
                    self.file_changed(&path, what);
                }
                self.pending.remove(&uri);
                self.sent_tokens.remove(&uri);
                self.slow.forget(&uri);
                self.answer_waiting(&uri);
                self.publish(uri, vec![], None);
            }
            Cancel::METHOD => {
                let p: lsp_types::CancelParams = serde_json::from_value(n.params)?;
                self.cancel(&match p.id {
                    lsp_types::NumberOrString::Number(id) => id.into(),
                    lsp_types::NumberOrString::String(id) => id.into(),
                });
            }
            _ => {}
        }
        Ok(())
    }

    /// Says what is wrong in the open manifest `uri`: data, not a program, so the reader's and the
    /// registry's diagnostics.
    fn refresh_manifest(&mut self, uri: &Url) {
        self.pending.remove(uri);
        let Some(doc) = self.docs.get(uri) else {
            return;
        };
        let (diags, waiting) = match manifest::is_local(&doc.path) {
            true => (manifest::local_diagnostics(&doc.text, &doc.path), false),
            false => manifest::diagnostics(&doc.text, &self.registry, doc.path.parent()),
        };
        let version = doc.version;
        self.publish(uri.clone(), diags, Some(version));
        if waiting {
            // Registry data these diagnostics need is on its way: look again when it may have
            // arrived. Decided by what the lookups answered, not by whether a fetch is still
            // running now: one that finished since then has data these diagnostics lack.
            self.pending
                .insert(uri.clone(), Instant::now() + REGISTRY_POLL);
        }
    }

    /// The text of an open package manifest (which has no analysis).
    fn manifest_text(&self, uri: &Url) -> Option<&str> {
        let doc = self.docs.get(uri)?;
        manifest::is_manifest(&doc.path).then_some(doc.text.as_str())
    }

    /// The analysis of an open document; none for a package manifest. A request is answered once it
    /// is up to date ([`Self::take_request`]).
    fn analysis(&self, uri: &Url) -> Option<&Analysis> {
        self.analyses.fresh(uri)
    }

    /// URI for a file: the open document's own URI if it is open (clients match diagnostics and
    /// navigation by exact URI), else a `file:` URI.
    fn uri_of(&self, path: &Path) -> Option<Url> {
        self.docs
            .uris()
            .into_iter()
            .find(|uri| self.docs.get(uri).is_some_and(|d| d.path == path))
            .or_else(|| documents::path_to_uri(path))
    }

    fn publish(&mut self, uri: Url, diagnostics: Vec<lsp_types::Diagnostic>, version: Option<i32>) {
        self.publish_of(uri, diagnostics, version, false);
    }

    /// Shows `diagnostics` for `uri`, those of a text that doesn't parse if `grammar`.
    fn publish_of(
        &mut self,
        uri: Url,
        diagnostics: Vec<lsp_types::Diagnostic>,
        version: Option<i32>,
        grammar: bool,
    ) {
        if !self.is_new(&uri, &diagnostics, version, grammar) {
            return;
        }
        let params = PublishDiagnosticsParams {
            uri,
            diagnostics,
            version,
        };
        self.send(Notification::new(PublishDiagnostics::METHOD.into(), params).into());
    }

    fn send(&self, msg: Message) {
        if self.connection.sender.send(msg).is_err() {
            eprintln!("velt-lsp: client connection closed");
        }
    }
}

#[cfg(test)]
impl<'a> Server<'a> {
    /// A server whose checks the test makes itself.
    fn for_tests(
        connection: &'a Connection,
        loader: &'a dyn ProgramLoader,
        checks: Checks,
    ) -> Server<'a> {
        Server {
            connection,
            loader,
            docs: Default::default(),
            analyses: Default::default(),
            pending: HashMap::new(),
            roots: vec![],
            sent_tokens: HashMap::new(),
            next_result_id: 0,
            disk_symbols: Default::default(),
            registry: Default::default(),
            checks,
            shown: HashMap::new(),
            imports: Default::default(),
            run_lenses: false,
            slow: Default::default(),
        }
    }
}
