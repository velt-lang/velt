//! Slow diagnostics (`ProgramLoader::slow_diagnostics`): published after the document's own,
//! dropped once the document changes, and never in the way of requests.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use velt_common::{Diagnostic, Diagnostics, SourceMap, Span};
use velt_sema::SourceModule;

use super::client::{at, uri, Client};
use super::loader::TestLoader;
use crate::{LoadedProgram, ProgramLoader, SlowJob};

/// [`TestLoader`] whose slow job reports `slow!` at each `slow` in the document. A job tells the
/// test that it started (`started`), and ends when the test lets it (`go`).
struct SlowLoader {
    go: Arc<Mutex<Receiver<()>>>,
    started: Mutex<Sender<()>>,
}

impl ProgramLoader for SlowLoader {
    fn load(
        &self,
        root: &Path,
        overlay: &HashMap<PathBuf, String>,
        sm: &mut SourceMap,
        diags: &mut Diagnostics,
    ) -> Result<LoadedProgram, String> {
        TestLoader.load(root, overlay, sm, diags)
    }

    fn slow_diagnostics(
        &self,
        _: &Path,
        sm: &SourceMap,
        modules: &[SourceModule],
        root: usize,
        _: &[velt_sema::generated::Asked],
    ) -> Option<SlowJob> {
        let file = modules[root].file;
        let text = sm.get(file).src.clone();
        let go = self.go.clone();
        let started = self.started.lock().unwrap().clone();
        Some(Box::new(move || {
            let _ = started.send(());
            let _ = go.lock().unwrap().recv();
            (text.match_indices("slow").map(|(i, _)| {
                let span = Span::new(file, i as u32, i as u32 + 4);
                Diagnostic::error("slow!", span)
            }))
            .collect()
        }))
    }
}

fn messages(params: &Value) -> Vec<String> {
    (params["diagnostics"].as_array().unwrap().iter())
        .map(|d| d["message"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn slow_diagnostics_follow_the_document_s_own() {
    let (go, go_rx) = channel();
    let (started_tx, started) = channel();
    let loader = SlowLoader {
        go: Arc::new(Mutex::new(go_rx)),
        started: Mutex::new(started_tx),
    };
    let mut client = Client::start_on(json!({ "capabilities": {} }), loader);
    let doc = uri("slow.velt");
    client.open(&doc, "function main() {\n  const slow = 1;\n}\n");
    // The document's own diagnostics come at once; then its job starts.
    let first = client.diagnostics(&doc);
    assert_eq!(messages(&first), Vec::<String>::new());
    started.recv().unwrap();
    // While it runs, an edit is analyzed and a hover answered.
    let text = "function main() {\n  const fast = 1;   \"slow\";\n}\n";
    client.change(&doc, 2, text);
    let hover = client.request("textDocument/hover", at(&doc, 1, 9));
    assert!(hover.to_string().contains("fast"), "{hover}");
    let own = client.diagnostics(&doc);
    assert_eq!((own["version"].clone(), messages(&own)), (json!(2), vec![]));
    // The first job's findings are for a version that is gone: not published.
    go.send(()).unwrap();
    started.recv().unwrap();
    go.send(()).unwrap();
    let found = client.diagnostics(&doc);
    assert_eq!(
        (found["version"].clone(), messages(&found)),
        (json!(2), vec!["slow!".to_string()])
    );
    let range = &found["diagnostics"][0]["range"];
    assert_eq!(range["start"], json!({ "line": 1, "character": 21 }));
    // Changed elsewhere: the finding stays until the next job reports (no blinking), where its text is
    // now. The job finds the same, which isn't said again.
    let below = format!("const more = 1;\n{text}");
    client.change(&doc, 3, &below);
    let own = client.diagnostics(&doc);
    assert_eq!(
        (own["version"].clone(), messages(&own)),
        (json!(3), vec!["slow!".to_string()])
    );
    let start = &own["diagnostics"][0]["range"]["start"];
    assert_eq!(*start, json!({ "line": 2, "character": 21 }));
    started.recv().unwrap();
    go.send(()).unwrap();
    // Its text changed: it goes with it, and doesn't come back with the check before the next job.
    client.change(&doc, 4, &below.replace("\"slow\"", "\"fast\""));
    let own = client.diagnostics(&doc);
    assert_eq!((own["version"].clone(), messages(&own)), (json!(4), vec![]));
    started.recv().unwrap();
    client.change(&doc, 5, text);
    let own = client.diagnostics(&doc);
    assert_eq!((own["version"].clone(), messages(&own)), (json!(5), vec![]));
    go.send(()).unwrap();
    started.recv().unwrap();
    go.send(()).unwrap();
    let found = client.diagnostics(&doc);
    assert_eq!(messages(&found), ["slow!"]);
    // Past the end of the text.
    client.change(&doc, 6, "function main() {}\n");
    let own = client.diagnostics(&doc);
    assert_eq!((own["version"].clone(), messages(&own)), (json!(6), vec![]));
    started.recv().unwrap();
    go.send(()).unwrap();
    client.shutdown();
}

/// A letter typed within what a job found: it stays till the next job has ended, which may find it again.
#[test]
fn what_a_job_found_stays_while_it_is_edited() {
    let (go, go_rx) = channel();
    let (started_tx, started) = channel();
    let loader = SlowLoader {
        go: Arc::new(Mutex::new(go_rx)),
        started: Mutex::new(started_tx),
    };
    let mut client = Client::start_on(json!({ "capabilities": {} }), loader);
    let doc = uri("slow_within.velt");
    let text = "function main() {\n    \"slow\";\n}\n";
    client.open(&doc, text);
    assert_eq!(messages(&client.diagnostics(&doc)), [""; 0]);
    started.recv().unwrap();
    go.send(()).unwrap();
    assert_eq!(messages(&client.diagnostics(&doc)), ["slow!"]);
    client.change(&doc, 2, &text.replace("slow", "slooow"));
    let said = client.diagnostics(&doc);
    assert_eq!(
        (said["version"].clone(), messages(&said)),
        (json!(2), vec!["slow!".to_string()])
    );
    let end = &said["diagnostics"][0]["range"]["end"];
    assert_eq!(*end, json!({ "line": 1, "character": 11 }));
    // The check of that text says nothing else; the job finds nothing.
    started.recv().unwrap();
    assert_eq!(client.unread(&doc), 0);
    go.send(()).unwrap();
    let said = client.diagnostics(&doc);
    assert_eq!(
        (said["version"].clone(), messages(&said)),
        (json!(2), vec![])
    );
    client.shutdown();
}

/// [`TestLoader`] with a job for a document that says `ask`, which reports that word.
struct AskLoader;

impl ProgramLoader for AskLoader {
    fn load(
        &self,
        root: &Path,
        overlay: &HashMap<PathBuf, String>,
        sm: &mut SourceMap,
        diags: &mut Diagnostics,
    ) -> Result<LoadedProgram, String> {
        TestLoader.load(root, overlay, sm, diags)
    }

    fn slow_diagnostics(
        &self,
        _: &Path,
        sm: &SourceMap,
        modules: &[SourceModule],
        root: usize,
        _: &[velt_sema::generated::Asked],
    ) -> Option<SlowJob> {
        let file = modules[root].file;
        let at = sm.get(file).src.find("ask")? as u32;
        let error = Diagnostic::error("asked!", Span::new(file, at, at + 3));
        Some(Box::new(move || vec![error]))
    }
}

/// What a job found goes when the document's next check has none.
#[test]
fn what_a_job_found_goes_with_the_need_for_one() {
    let mut client = Client::start_on(json!({ "capabilities": {} }), AskLoader);
    let doc = uri("slow_asks.velt");
    let text = "function main() {\n  \"ask\";\n}\n";
    client.open(&doc, text);
    assert_eq!(messages(&client.diagnostics(&doc)), [""; 0]);
    assert_eq!(messages(&client.diagnostics(&doc)), ["asked!"]);
    client.change(&doc, 2, &text.replace("ask", "a sk"));
    assert_eq!(messages(&client.diagnostics(&doc)), ["asked!"]);
    assert_eq!(messages(&client.diagnostics(&doc)), [""; 0]);
    client.shutdown();
}

/// A comment typed while a job runs doesn't end it, and what it finds is where its text is then.
#[test]
fn a_comment_does_not_end_a_job() {
    let (go, go_rx) = channel();
    let (started_tx, started) = channel();
    let loader = SlowLoader {
        go: Arc::new(Mutex::new(go_rx)),
        started: Mutex::new(started_tx),
    };
    let mut client = Client::start_on(json!({ "capabilities": {} }), loader);
    let doc = uri("slow_beside.velt");
    let text = "function main() {\n    \"slow\";\n}\n";
    client.open(&doc, text);
    assert_eq!(messages(&client.diagnostics(&doc)), [""; 0]);
    started.recv().unwrap();
    client.change(&doc, 2, &format!("// It is.\n{text}"));
    client.request("textDocument/hover", at(&doc, 1, 9));
    go.send(()).unwrap();
    let mut said = client.diagnostics(&doc);
    if messages(&said).is_empty() {
        said = client.diagnostics(&doc);
    }
    assert_eq!(
        (said["version"].clone(), messages(&said)),
        (json!(2), vec!["slow!".to_string()])
    );
    let start = &said["diagnostics"][0]["range"]["start"];
    assert_eq!(*start, json!({ "line": 2, "character": 5 }));
    // No other job.
    assert!(started.try_recv().is_err());
    client.shutdown();
}

/// Whether a parse on this thread runs right here, not on a thread of its own.
fn parses_in_place() -> bool {
    let here = std::thread::current().id();
    velt_syntax::with_parser_stack(|| std::thread::current().id()) == here
}

/// [`TestLoader`] that tells the test whether parses run in place, in a load and in a slow job.
struct ParseLoader(Mutex<Sender<(&'static str, bool)>>);

impl ProgramLoader for ParseLoader {
    fn load(
        &self,
        root: &Path,
        overlay: &HashMap<PathBuf, String>,
        sm: &mut SourceMap,
        diags: &mut Diagnostics,
    ) -> Result<LoadedProgram, String> {
        let _ = self.0.lock().unwrap().send(("load", parses_in_place()));
        TestLoader.load(root, overlay, sm, diags)
    }

    fn slow_diagnostics(
        &self,
        _: &Path,
        _: &SourceMap,
        _: &[SourceModule],
        _: usize,
        _: &[velt_sema::generated::Asked],
    ) -> Option<SlowJob> {
        let seen = self.0.lock().unwrap().clone();
        Some(Box::new(move || {
            let _ = seen.send(("slow", parses_in_place()));
            Diagnostics::default()
        }))
    }
}

/// The server's threads have more stack than the parser's: what they parse or read back (each
/// function body of std) runs there, not on a new thread each time.
#[test]
fn the_server_parses_on_its_own_threads() {
    let (tx, seen) = channel();
    let loader = ParseLoader(Mutex::new(tx));
    let mut client = Client::start_on(json!({ "capabilities": {} }), loader);
    client.open(&uri("place.velt"), "function main() {}\n");
    let mut slow = false;
    while !slow {
        let (what, in_place) = seen.recv().unwrap();
        assert!(in_place, "a {what} parses on a new thread");
        slow = what == "slow";
    }
}

/// [`TestLoader`] that says `why` of every document with errors.
struct WhyLoader;

impl ProgramLoader for WhyLoader {
    fn load(
        &self,
        root: &Path,
        overlay: &HashMap<PathBuf, String>,
        sm: &mut SourceMap,
        diags: &mut Diagnostics,
    ) -> Result<LoadedProgram, String> {
        TestLoader.load(root, overlay, sm, diags)
    }

    fn about_errors(
        &self,
        _: &Path,
        _: &SourceMap,
        modules: &[SourceModule],
        root: usize,
    ) -> Option<Diagnostic> {
        let mut why = Diagnostic::warning("why", Span::new(modules[root].file, 0, 1));
        why.severity = velt_common::Severity::Note;
        Some(why)
    }
}

/// What may be behind a document's errors stands above them, and not in one without any.
#[test]
fn what_is_behind_errors_comes_first() {
    let mut client = Client::start_on(json!({ "capabilities": {} }), WhyLoader);
    let doc = uri("why.velt");
    client.open(&doc, "const n: number = \"s\";\n");
    let found = client.diagnostics(&doc);
    assert_eq!(messages(&found)[0], "why");
    assert_eq!(found["diagnostics"][0]["severity"], 3);
    assert_eq!(messages(&found).len(), 2);
    client.change(&doc, 2, "const n: number = 1;\n");
    assert_eq!(messages(&client.diagnostics(&doc)), Vec::<String>::new());
    client.shutdown();
}
