//! What the server does while a check runs. The loader here holds each check until the test lets it
//! go on, so every message that comes before that came without it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;

use lsp_server::ErrorCode;
use lsp_types::Url;
use serde_json::{json, Value};
use velt_common::{Diagnostics, SourceMap};

use super::client::{at, pos_of, uri, Client};
use super::loader::TestLoader;
use crate::{LoadedProgram, ProgramLoader};

/// [`TestLoader`] whose loads say which text of the document they begin with, and wait.
struct Held {
    begins: Mutex<Sender<String>>,
    go_on: Mutex<Receiver<()>>,
}

impl ProgramLoader for Held {
    fn load(
        &self,
        root: &Path,
        overlay: &HashMap<PathBuf, String>,
        sm: &mut SourceMap,
        diags: &mut Diagnostics,
    ) -> Result<LoadedProgram, String> {
        let _ = self.begins.lock().unwrap().send(overlay[root].clone());
        // (The test has ended when nobody lets it go on.)
        let _ = self.go_on.lock().unwrap().recv();
        TestLoader.load(root, overlay, sm, diags)
    }
}

pub(super) struct Checks {
    begins: Receiver<String>,
    go_on: Sender<()>,
}

impl Checks {
    /// Waits until a check of `text` begins, and lets go on those of others before it.
    pub(super) fn begins_with(&self, text: &str) {
        let long = std::time::Duration::from_secs(30);
        while self.begins.recv_timeout(long).unwrap() != text {
            self.go_on.send(()).unwrap();
        }
    }

    /// The text of the next check that begins.
    fn next(&self) -> String {
        let long = std::time::Duration::from_secs(30);
        self.begins.recv_timeout(long).unwrap()
    }

    /// Has no check begun since?
    pub(super) fn is_idle(&self) -> bool {
        self.begins.try_recv().is_err()
    }

    pub(super) fn go_on(&self) {
        self.go_on.send(()).unwrap();
    }
}

pub(super) fn start() -> (Client, Checks) {
    let (begin, begins) = channel();
    let (go_on, wait) = channel();
    let loader = Held {
        begins: Mutex::new(begin),
        go_on: Mutex::new(wait),
    };
    let client = Client::start_on(json!({ "capabilities": {} }), loader);
    (client, Checks { begins, go_on })
}

fn marks(client: &mut Client, doc: &Url, version: i32) -> Vec<String> {
    let said = client.diagnostics(doc);
    assert_eq!(said["version"], version, "{said}");
    let all = said["diagnostics"].as_array().unwrap();
    let text = |d: &Value| d["message"].as_str().unwrap().to_string();
    all.iter().map(text).collect()
}

const GOOD: &str = "function main() {\n  const n: number = 1;\n  console.log(n);\n}\n";

/// The owner's case: a text is checked, a mistake is typed and undone.
#[test]
fn a_mistake_in_the_grammar_is_marked_while_a_check_runs_and_goes_with_the_undo() {
    let (mut client, checks) = start();
    let doc = uri("held.velt");
    client.open(&doc, GOOD);
    checks.begins_with(GOOD);
    client.change(&doc, 2, &GOOD.replace(" = 1;", " 1;"));
    let said = marks(&mut client, &doc, 2);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].starts_with("expected"), "{said:?}");
    // The check that ran when all that was said is still the first one.
    client.change(&doc, 3, GOOD);
    assert_eq!(marks(&mut client, &doc, 3), [""; 0]);
    assert!(checks.begins.try_recv().is_err());
    checks.go_on();
    // The check of the third text finds the same, which isn't said again.
    let hover = client.send("textDocument/hover", at(&doc, 1, 8));
    checks.begins_with(GOOD);
    checks.go_on();
    client.answer(&hover).response_result.unwrap();
    assert_eq!(client.unread(&doc), 0);
    drop(checks);
    client.shutdown();
}

/// A mark goes at once where its text is changed, and stays where the change is elsewhere.
#[test]
fn a_mark_goes_when_its_text_does() {
    let (mut client, checks) = start();
    let doc = uri("held_marks.velt");
    let wrong = "function main() {\n  const n: number = \"one\";\n  const s: string = 2;\n  console.log(n, s);\n}\n";
    client.open(&doc, wrong);
    checks.begins_with(wrong);
    checks.go_on();
    assert_eq!(marks(&mut client, &doc, 1).len(), 2);
    // No mark is touched: nothing is said until the check.
    client.change(&doc, 2, &wrong.replace("(n, s)", "(n)"));
    let mended = wrong.replace("\"one\"", "1").replace("(n, s)", "(n)");
    client.change(&doc, 3, &mended);
    let said = client.diagnostics(&doc);
    assert_eq!(said["version"], 3, "{said}");
    let left = said["diagnostics"].as_array().unwrap();
    assert_eq!(left.len(), 1, "{said}");
    assert_eq!(
        left[0]["range"]["start"],
        json!({ "line": 2, "character": 20 })
    );
    drop(checks);
    client.shutdown();
}

/// What needs the check waits for it; what doesn't is answered. A new text ends the waiting.
#[test]
fn requests_wait_only_for_what_they_need() {
    let (mut client, checks) = start();
    let doc = uri("held_requests.velt");
    client.open(&doc, GOOD);
    checks.begins_with(GOOD);
    let (line, col) = pos_of(GOOD, "n);", 0);
    let hover = client.send("textDocument/hover", at(&doc, line, col));
    let format = json!({ "textDocument": { "uri": doc }, "options": { "tabSize": 2, "insertSpaces": true } });
    assert_eq!(client.request("textDocument/formatting", format), json!([]));
    let symbols = client.request("workspace/symbol", json!({ "query": "main" }));
    assert_eq!(symbols[0]["name"], "main");
    checks.go_on();
    let answer = client.answer(&hover).response_result.unwrap();
    assert!(answer.to_string().contains("const n"), "{answer}");
    // Asked of a text that is gone before it was checked.
    let other = GOOD.replace("= 1", "= 2");
    client.change(&doc, 2, &other);
    let hover = client.send("textDocument/hover", at(&doc, line, col));
    checks.begins_with(&other);
    client.change(&doc, 3, GOOD);
    let error = client.answer(&hover).response_result.unwrap_err();
    assert_eq!(error.code, ErrorCode::ContentModified as i32);
    drop(checks);
    client.shutdown();
}

/// A mistake that stands until its check has ended, as most do. Its mark goes with the first text that
/// parses, also where the text it stands at is as it was.
#[test]
fn a_mark_in_the_grammar_goes_after_its_check_too() {
    let (mut client, checks) = start();
    let doc = uri("held_after.velt");
    let wrong = GOOD.replace("= 1;", "= (1;");
    client.open(&doc, &wrong);
    let said = client.diagnostics(&doc);
    let at = &said["diagnostics"][0]["range"]["start"];
    // At the `;`, behind what is put in.
    assert_eq!(*at, json!({ "line": 1, "character": 22 }), "{said}");
    checks.begins_with(&wrong);
    checks.go_on();
    client.request("textDocument/hover", at_start(&doc));
    client.change(&doc, 2, &wrong.replace("(1;", "(1);"));
    assert_eq!(marks(&mut client, &doc, 2), [""; 0]);
    drop(checks);
    client.shutdown();
}

fn at_start(doc: &Url) -> Value {
    at(doc, 0, 0)
}

/// A text is read as the program's load reads it: what a declaration file or a `.tsx` may have is no
/// mistake.
#[test]
fn a_text_is_parsed_as_its_program_is() {
    let (mut client, checks) = start();
    let texts = [
        (
            "held_ambient.velt",
            "declare const __DEV__: boolean;\ndeclare global { var seen: number; }\nexport {};\n",
        ),
        (
            "held_env.ts",
            "export declare const base: string;\nconst same = <T>(x: T): T => x;\n",
        ),
        ("held_view.tsx", "export const same = <T,>(x: T): T => x;\n"),
    ];
    for (name, text) in texts {
        let doc = uri(name);
        client.open(&doc, text);
        client.synced();
        assert_eq!(client.unread(&doc), 0, "{name}");
    }
    // And TypeScript's own rules are those of its files alone.
    let text = "export default enum Color { Red }\n";
    for (name, marks) in [("held_plain.ts", 1), ("held_plain.velt", 0)] {
        let doc = uri(name);
        client.open(&doc, text);
        client.synced();
        assert_eq!(client.unread(&doc), marks, "{name}");
    }
    drop(checks);
    client.shutdown();
}

/// Completion is asked for at a `.`, and the next letter comes before the check ends: the answer is the
/// newer text's at the same place. One asked for behind the change is gone.
#[test]
fn a_completion_is_waited_for_while_its_word_is_typed() {
    let (mut client, checks) = start();
    let doc = uri("held_word.velt");
    let text = |tail: &str| {
        format!("class Box {{\n  width: number = 1;\n}}\nfunction main() {{\n  const box = new Box();\n  box.{tail}\n}}\n")
    };
    client.open(&doc, &text(""));
    checks.begins_with(&text(""));
    let dot = client.send("textDocument/completion", at(&doc, 5, 6));
    client.change(&doc, 2, &text("wi"));
    let behind = client.send("textDocument/completion", at(&doc, 5, 8));
    client.change(&doc, 3, &text("w"));
    let gone = client.answer(&behind).response_result.unwrap_err();
    assert_eq!(gone.code, ErrorCode::ContentModified as i32);
    checks.go_on();
    checks.begins_with(&text("w"));
    checks.go_on();
    let offered = client.answer(&dot).response_result.unwrap();
    assert!(offered.to_string().contains("\"width\""), "{offered}");
    drop(checks);
    client.shutdown();
}

/// A reply that needs no check puts all earlier notifications in the client's backlog.
fn barrier(client: &mut Client) {
    client.request("workspace/symbol", json!({ "query": "main" }));
}

fn close(client: &mut Client, doc: &Url) {
    client.notify(
        "textDocument/didClose",
        json!({ "textDocument": { "uri": doc } }),
    );
    let cleared = client.diagnostics(doc);
    assert_eq!(cleared["diagnostics"], json!([]));
    assert!(cleared["version"].is_null());
}

#[test]
fn workspace_symbols_use_the_text_being_checked_even_after_a_previous_check() {
    let (mut client, checks) = start();
    let doc = uri("changing_name.velt");
    client.open(&doc, GOOD);
    checks.begins_with(GOOD);
    checks.go_on();
    marks(&mut client, &doc, 1);
    let changed = GOOD.replace("main", "changed");
    client.change(&doc, 2, &changed);
    checks.begins_with(&changed);
    let symbols = client.request("workspace/symbol", json!({ "query": "" }));
    assert_eq!(symbols[0]["name"], "changed", "{symbols}");
    drop(checks);
    client.shutdown();
}

#[test]
fn an_earlier_open_at_the_same_version_cannot_clear_a_new_error() {
    let (mut client, checks) = start();
    let doc = uri("reopened.velt");
    client.open(&doc, GOOD);
    checks.begins_with(GOOD);
    close(&mut client, &doc);
    let broken = GOOD.replace(" = 1;", " 1;");
    client.open(&doc, &broken);
    assert_eq!(marks(&mut client, &doc, 1).len(), 1);
    checks.go_on();
    checks.begins_with(&broken);
    barrier(&mut client);
    assert_eq!(client.unread(&doc), 0, "the previous open published again");
    drop(checks);
    client.shutdown();
}

#[test]
fn closing_an_unsaved_import_invalidates_a_running_check_of_its_user() {
    let (mut client, checks) = start();
    let dir = tempfile::tempdir().unwrap();
    let dep = Url::from_file_path(dir.path().join("dep.velt")).unwrap();
    let doc = Url::from_file_path(dir.path().join("user.velt")).unwrap();
    let export = "export const variable = 12;\n";
    client.open(&dep, export);
    checks.begins_with(export);
    checks.go_on();
    marks(&mut client, &dep, 1);
    let code = "import { variable } from \"./dep\";\nfunction main() { console.log(variable); }\n";
    client.open(&doc, code);
    checks.begins_with(code);
    close(&mut client, &dep);
    // The dependency existed only in the overlay. Ask *after* the close.
    let (line, col) = pos_of(code, "variable);", 0);
    let query = client.send("textDocument/definition", at(&doc, line, col));
    drop(checks);
    let answer = client.answer(&query).response_result.unwrap();
    assert_ne!(answer["uri"], json!(dep), "{answer}");
    client.shutdown();
}

#[test]
fn an_undo_clears_a_grammar_error_even_after_the_full_check() {
    let (mut client, checks) = start();
    let doc = uri("late_undo.velt");
    let broken = GOOD.replace(" = 1;", " 1;");
    client.open(&doc, &broken);
    checks.begins_with(&broken);
    assert_eq!(marks(&mut client, &doc, 1).len(), 1);
    checks.go_on();
    // Unlike workspace symbols, this waits for the full check of the broken text.
    client.request(
        "textDocument/documentSymbol",
        json!({ "textDocument": { "uri": doc } }),
    );
    assert_eq!(client.unread(&doc), 0);
    // Restore the missing '='. The marked token '1' itself did not change.
    client.change(&doc, 2, GOOD);
    checks.begins_with(GOOD);
    barrier(&mut client);
    assert_eq!(client.unread(&doc), 1);
    assert!(marks(&mut client, &doc, 2).is_empty());
    drop(checks);
    client.shutdown();
}

#[test]
fn an_untouched_mark_moves_before_the_check_ends() {
    let (mut client, checks) = start();
    let doc = uri("move_mark.velt");
    let wrong = GOOD.replace("= 1", "= false");
    client.open(&doc, &wrong);
    checks.begins_with(&wrong);
    checks.go_on();
    assert_eq!(marks(&mut client, &doc, 1).len(), 1);
    let shifted = format!("const more = 1;\n{wrong}");
    client.change(&doc, 2, &shifted);
    checks.begins_with(&shifted);
    barrier(&mut client);
    assert_eq!(client.unread(&doc), 1);
    let moved = client.diagnostics(&doc);
    assert_eq!(moved["version"], 2);
    assert_eq!(moved["diagnostics"][0]["range"]["start"]["line"], 2);
    drop(checks);
    client.shutdown();
}

#[test]
fn shutdown_answers_a_rename_waiting_for_a_check() {
    let (mut client, checks) = start();
    let doc = uri("shutting_down.velt");
    client.open(&doc, GOOD);
    checks.begins_with(GOOD);
    let mut params = at(&doc, 1, 8);
    params["newName"] = json!("other");
    let rename = client.send("textDocument/rename", params);
    let shutdown = client.send("shutdown", Value::Null);
    // No edit may be handed out after shutdown. The check is still held.
    client.answer(&rename).response_result.unwrap_err();
    client.answer(&shutdown).response_result.unwrap();
    drop(checks);
    client.exit();
}

#[test]
fn closing_a_new_import_during_a_recheck_forgets_it() {
    let (mut client, checks) = start();
    let dir = tempfile::tempdir().unwrap();
    let dep = Url::from_file_path(dir.path().join("dep.velt")).unwrap();
    let doc = Url::from_file_path(dir.path().join("user.velt")).unwrap();
    let code = "import { variable } from \"./dep\";\nfunction main() { console.log(variable); }\n";
    // The first analysis of the importer has no dep in its source map.
    client.open(&doc, code);
    checks.begins_with(code);
    checks.go_on();
    let first = client.checked(&doc);
    assert!(!first["diagnostics"].as_array().unwrap().is_empty());
    let export = "export const variable = 12;\n";
    client.open(&dep, export);
    checks.begins_with(export);
    checks.go_on();
    marks(&mut client, &dep, 1);
    // The second load has dep in its overlay, but the importer still has its first text.
    checks.begins_with(code);
    close(&mut client, &dep);
    let (line, col) = pos_of(code, "variable);", 0);
    let query = client.send("textDocument/definition", at(&doc, line, col));
    drop(checks);
    let answer = client.answer(&query).response_result.unwrap();
    assert_ne!(answer["uri"], json!(dep), "{answer}");
    client.shutdown();
}

#[test]
fn a_closed_unsaved_import_is_gone_from_workspace_symbols_during_a_recheck() {
    let (mut client, checks) = start();
    let dir = tempfile::tempdir().unwrap();
    let dep = Url::from_file_path(dir.path().join("dep.velt")).unwrap();
    let doc = Url::from_file_path(dir.path().join("user.velt")).unwrap();
    let export = "export const uniqueVariable = 12;\n";
    client.open(&dep, export);
    checks.begins_with(export);
    checks.go_on();
    marks(&mut client, &dep, 1);
    let code = "import { uniqueVariable } from \"./dep\";\nfunction main() { console.log(uniqueVariable); }\n";
    client.open(&doc, code);
    checks.begins_with(code);
    checks.go_on();
    client.checked(&doc);
    // There may be another check of dep from opening doc. A close clears dep either way.
    client.notify(
        "textDocument/didClose",
        json!({ "textDocument": { "uri": dep } }),
    );
    client.synced();
    checks.begins_with(code);
    let symbols = client.request("workspace/symbol", json!({ "query": "uniqueVariable" }));
    assert_eq!(symbols, json!([]));
    drop(checks);
    client.shutdown();
}

/// A file on disk that an import looked for and didn't find is there now: the path was in no program.
/// One that nobody reads changes nothing.
#[test]
fn a_file_that_was_missing_is_found_once_it_is_there() {
    let (mut client, checks) = start();
    let dir = tempfile::tempdir().unwrap();
    let in_dir = |name: &str| Url::from_file_path(dir.path().join(name)).unwrap();
    let doc = in_dir("user.velt");
    let code = "import { variable } from \"./dep\";\nfunction main() { console.log(variable); }\n";
    std::fs::write(dir.path().join("user.velt"), code).unwrap();
    client.open(&doc, code);
    checks.begins_with(code);
    checks.go_on();
    let first = client.checked(&doc);
    assert_eq!(first["diagnostics"].as_array().unwrap().len(), 1, "{first}");
    let event = |client: &mut Client, name: &str, kind: u32| {
        let change = json!({ "uri": in_dir(name), "type": kind });
        client.notify(
            "workspace/didChangeWatchedFiles",
            json!({ "changes": [change] }),
        );
    };
    std::fs::write(dir.path().join("dep.velt"), "export const variable = 12;\n").unwrap();
    event(&mut client, "dep.velt", 1);
    let (line, col) = pos_of(code, "variable);", 0);
    let query = client.send("textDocument/definition", at(&doc, line, col));
    checks.begins_with(code);
    checks.go_on();
    let answer = client.answer(&query).response_result.unwrap();
    assert_eq!(answer["uri"], json!(in_dir("dep.velt")), "{answer}");
    // Another file's text: no check, and the next answer is there.
    std::fs::write(dir.path().join("other.velt"), "export const other = 1;\n").unwrap();
    event(&mut client, "other.velt", 2);
    client.request("textDocument/definition", at(&doc, line, col));
    assert!(checks.begins.try_recv().is_err());
    // Another document's: it alone is checked.
    let text = "export const other = 2;\n";
    client.open(&in_dir("other.velt"), text);
    client.request("textDocument/definition", at(&doc, line, col));
    checks.begins_with(text);
    checks.go_on();
    client.checked(&in_dir("other.velt"));
    assert!(checks.begins.try_recv().is_err());
    drop(checks);
    client.shutdown();
}

/// Another document's import that is still being checked counts for what this one's fix would break.
#[test]
fn a_new_default_import_keeps_the_default_export_before_its_check_ends() {
    let (mut client, checks) = start();
    let dir = tempfile::tempdir().unwrap();
    let file = |name| Url::from_file_path(dir.path().join(name)).unwrap();
    let (lib, app) = (file("lib.velt"), file("app.velt"));
    let source = "export default function greet(): number { return 1; }\n";
    let empty = "function main() {}\n";
    std::fs::write(dir.path().join("lib.velt"), source).unwrap();
    std::fs::write(dir.path().join("app.velt"), empty).unwrap();
    for (uri, text) in [(&lib, source), (&app, empty)] {
        client.open(uri, text);
        checks.begins_with(text);
        checks.go_on();
        client.checked(uri);
    }
    let params = json!({
        "textDocument": { "uri": lib },
        "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 10 } },
        "context": { "diagnostics": [] },
    });
    let offered = |client: &mut Client| {
        let actions = client.request("textDocument/codeAction", params.clone());
        actions.to_string().contains("Convert to a named export")
    };
    assert!(offered(&mut client));
    let using = "import hello from \"./lib\";\nfunction main() { console.log(hello()); }\n";
    client.change(&app, 2, using);
    checks.begins_with(using);
    assert!(!offered(&mut client), "it would break the new import");
    drop(checks);
    client.shutdown();
}

/// What another document exports is what its text says now, also before that is checked.
#[test]
fn a_removed_export_is_not_imported_before_its_check_ends() {
    let (mut client, checks) = start();
    let dir = tempfile::tempdir().unwrap();
    let file = |name| Url::from_file_path(dir.path().join(name)).unwrap();
    let (lib, app) = (file("lib.velt"), file("app.velt"));
    let old = "export function measureOld(): number { return 1; }\n";
    let new = "export function measureNew(): number { return 1; }\n";
    let using = "function main() {\n  measure\n}\n";
    std::fs::write(dir.path().join("lib.velt"), old).unwrap();
    std::fs::write(dir.path().join("app.velt"), using).unwrap();
    for (uri, text) in [(&lib, old), (&app, using)] {
        client.open(uri, text);
        checks.begins_with(text);
        checks.go_on();
        client.checked(uri);
    }
    let offered = |client: &mut Client, name: &str| {
        let list = client.request("textDocument/completion", at(&app, 1, 9));
        list.to_string().contains(name)
    };
    assert!(offered(&mut client, "measureOld"));
    client.change(&lib, 2, new);
    checks.begins_with(new);
    assert!(offered(&mut client, "measureNew"));
    assert!(!offered(&mut client, "measureOld"), "it is gone");
    drop(checks);
    client.shutdown();
}

/// A newer letter ends the check of the older text: it isn't waited for, and nothing is said of it.
#[test]
fn a_newer_text_ends_the_check_that_runs() {
    let (mut client, checks) = start();
    let doc = uri("held_newer.velt");
    let wrong = GOOD.replace("= 1", "= \"one\"");
    client.open(&doc, &wrong);
    checks.begins_with(&wrong);
    let other = wrong.replace("one", "two");
    client.change(&doc, 2, &other);
    client.synced();
    // Its load ends, and with it the check: at its first place to stop.
    checks.go_on();
    checks.begins_with(&other);
    assert_eq!(client.unread(&doc), 0);
    checks.go_on();
    assert_eq!(marks(&mut client, &doc, 2).len(), 1);
    // The check of another document ends, too, and is made again after the one that changed.
    let beside = uri("held_beside.velt");
    let text = "export const beside = 1;\n";
    client.open(&beside, text);
    checks.begins_with(text);
    client.change(&doc, 3, GOOD);
    client.synced();
    checks.go_on();
    checks.begins_with(GOOD);
    client.synced();
    assert_eq!(client.unread(&beside), 0, "its check went on to its end");
    checks.go_on();
    assert_eq!(marks(&mut client, &doc, 3), [""; 0]);
    checks.begins_with(text);
    checks.go_on();
    assert_eq!(marks(&mut client, &beside, 1), [""; 0]);
    drop(checks);
    client.shutdown();
}

/// So does a file on disk that changed, which the check that runs may have read as it was.
#[test]
fn a_changed_file_ends_the_check_that_may_have_read_it() {
    let (mut client, checks) = start();
    let doc = uri("held_disk.velt");
    client.open(&doc, GOOD);
    checks.begins_with(GOOD);
    let changes = json!([{ "uri": uri("held_other.velt"), "type": 2 }]);
    client.notify(
        "workspace/didChangeWatchedFiles",
        json!({ "changes": changes }),
    );
    client.synced();
    checks.go_on();
    checks.begins_with(GOOD);
    client.synced();
    assert_eq!(client.unread(&doc), 0, "the first check went on to its end");
    checks.go_on();
    assert_eq!(marks(&mut client, &doc, 1), [""; 0]);
    drop(checks);
    client.shutdown();
}

fn changed_on_disk(client: &mut Client, file: &Url) {
    let changes = json!([{ "uri": file, "type": 2 }]);
    client.notify(
        "workspace/didChangeWatchedFiles",
        json!({ "changes": changes }),
    );
    client.synced();
}

/// A file that changes all the time, which the document doesn't import: what waits is answered by the
/// check that runs, and without a request the second check comes to its end.
#[test]
fn a_file_that_keeps_changing_keeps_no_check_from_its_end() {
    let (mut client, checks) = start();
    let (doc, other) = (uri("held_kept.velt"), uri("held_changes.velt"));
    client.open(&doc, GOOD);
    checks.begins_with(GOOD);
    let hover = client.send("textDocument/hover", at(&doc, 1, 8));
    changed_on_disk(&mut client, &other);
    changed_on_disk(&mut client, &other);
    checks.go_on();
    client.answer(&hover).response_result.unwrap();
    assert!(checks.begins.try_recv().is_err(), "it was checked again");
    assert_eq!(marks(&mut client, &doc, 1), [""; 0]);
    let wrong = GOOD.replace("= 1", "= \"one\"");
    client.change(&doc, 2, &wrong);
    for _ in 0..2 {
        checks.begins_with(&wrong);
        changed_on_disk(&mut client, &other);
        checks.go_on();
    }
    assert_eq!(marks(&mut client, &doc, 2).len(), 1);
    drop(checks);
    client.shutdown();
}

/// Not one of the same name elsewhere either, nor where the document doesn't parse.
#[test]
fn a_request_is_answered_beside_a_file_of_the_same_name_that_keeps_changing() {
    let dir = tempfile::tempdir().unwrap();
    let file = |folder: &str| {
        std::fs::create_dir_all(dir.path().join(folder)).unwrap();
        let path = dir.path().join(folder).join("index.velt");
        std::fs::write(&path, GOOD).unwrap();
        Url::from_file_path(path).unwrap()
    };
    let (doc, other) = (file("a"), file("b"));
    let unfinished = GOOD.replace("console.log(n);", "console.log(n;");
    for text in [GOOD, &unfinished] {
        let (mut client, checks) = start();
        client.open(&doc, text);
        checks.begins_with(text);
        let hover = client.send("textDocument/hover", at(&doc, 1, 8));
        changed_on_disk(&mut client, &other);
        checks.go_on();
        client.answer(&hover).response_result.unwrap();
        assert!(checks.begins.try_recv().is_err(), "it was checked again");
        drop(checks);
        client.shutdown();
    }
}

/// Where each check is of older files when it ends, a request isn't kept waiting for ever, and isn't
/// answered by those. The document is checked on.
#[test]
fn a_request_waits_for_three_checks() {
    let (mut client, checks) = start();
    let (doc, made) = (uri("held_tries.velt"), uri("held_made.velt"));
    client.open(&doc, GOOD);
    let hover = client.send("textDocument/hover", at(&doc, 1, 8));
    for _ in 0..3 {
        checks.begins_with(GOOD);
        // A file made may be one that was looked for.
        let changes = json!([{ "uri": made, "type": 1 }]);
        client.notify(
            "workspace/didChangeWatchedFiles",
            json!({ "changes": changes }),
        );
        client.synced();
        checks.go_on();
    }
    let error = client.answer(&hover).response_result.unwrap_err();
    assert_eq!(error.code, ErrorCode::ContentModified as i32);
    checks.begins_with(GOOD);
    checks.go_on();
    assert_eq!(marks(&mut client, &doc, 1), [""; 0]);
    drop(checks);
    client.shutdown();
}

/// But a file it did read: the answer is of the new text.
#[test]
fn what_waits_is_answered_by_the_files_as_they_are() {
    let (mut client, checks) = start();
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str| Url::from_file_path(dir.path().join(name)).unwrap();
    let app = "import { size } from \"./lib\";\nfunction main() { console.log(size()); }\n";
    let lib = |text: &str| std::fs::write(dir.path().join("lib.velt"), text).unwrap();
    lib("export function size(): string { return \"a\"; }\n");
    client.open(&file("app.velt"), app);
    checks.begins_with(app);
    let hover = client.send("textDocument/hover", at(&file("app.velt"), 1, 31));
    lib("export function size(): boolean { return true; }\n");
    changed_on_disk(&mut client, &file("lib.velt"));
    checks.go_on();
    // The first check read it, before or after it changed.
    checks.begins_with(app);
    checks.go_on();
    let said = client.answer(&hover).response_result.unwrap().to_string();
    assert!(said.contains("function size(): boolean"), "{said}");
    drop(checks);
    client.shutdown();
}

/// A check that was stopped leaves nothing behind: what is said after it is what a server says that never
/// saw the text before.
#[test]
fn a_stopped_check_leaves_nothing_behind() {
    let doc = uri("held_nothing_left.velt");
    let before = "interface Box { w: number; }\nfunction main() { const b: Box = { w: 1 }; console.log(b.w); }\n";
    let after = "interface Box { w: string; }\nfunction main() { const b: Box = { w: 1 }; console.log(b.w); }\n";
    let said = |stops: bool| {
        let (mut client, checks) = start();
        let version = if stops {
            client.open(&doc, before);
            checks.begins_with(before);
            client.change(&doc, 2, after);
            client.synced();
            checks.go_on();
            2
        } else {
            client.open(&doc, after);
            1
        };
        checks.begins_with(after);
        checks.go_on();
        let marks = marks(&mut client, &doc, version);
        let hover = client.request("textDocument/hover", at(&doc, 1, 57));
        drop(checks);
        client.shutdown();
        (marks, hover)
    };
    let alone = said(false);
    assert_eq!(alone.0.len(), 1, "{alone:?}");
    assert!(alone.1.to_string().contains("w: string"), "{alone:?}");
    assert_eq!(said(true), alone);
}

#[test]
fn a_request_that_waits_can_be_cancelled() {
    let (mut client, checks) = start();
    let doc = uri("held_cancel.velt");
    client.open(&doc, GOOD);
    checks.begins_with(GOOD);
    let (first, second) = (
        client.send("textDocument/hover", at(&doc, 1, 8)),
        client.send("textDocument/hover", at(&doc, 1, 8)),
    );
    client.notify("$/cancelRequest", json!({ "id": first }));
    // Answered before what is asked next, not when the check ends.
    let next = client.send("workspace/symbol", json!({ "query": "no such name" }));
    let error = client.answer(&first).response_result.unwrap_err();
    assert_eq!(error.code, ErrorCode::RequestCanceled as i32);
    client.answer(&next).response_result.unwrap();
    checks.go_on();
    client.answer(&second).response_result.unwrap();
    drop(checks);
    client.shutdown();
}

/// A program that reads a file through a link is checked again when the file changes, which is told of by
/// its own name.
#[cfg(unix)]
#[test]
fn a_file_read_through_a_link_is_checked_again() {
    let mut client = Client::start();
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str| dir.path().canonicalize().unwrap().join(name);
    let of = |name: &str| Url::from_file_path(file(name)).unwrap();
    std::fs::write(file("dep.velt"), "export const x = 1;\n").unwrap();
    std::os::unix::fs::symlink(file("dep.velt"), file("alias.velt")).unwrap();
    let app = of("app.velt");
    let text = "import { x } from \"./alias\";\nfunction main() {\n  const n: number = x;\n  console.log(n);\n}\n";
    std::fs::write(file("app.velt"), text).unwrap();
    client.open(&app, text);
    assert_eq!(marks(&mut client, &app, 1), [""; 0]);
    std::fs::write(file("dep.velt"), "export const x = \"one\";\n").unwrap();
    let changes = json!([{ "uri": of("dep.velt"), "type": 2 }]);
    client.notify(
        "workspace/didChangeWatchedFiles",
        json!({ "changes": changes }),
    );
    assert_eq!(marks(&mut client, &app, 1).len(), 1);
    client.shutdown();
}

/// A text with a grammar error isn't checked while it is typed on, but at once for what its user asks.
#[test]
fn a_text_that_does_not_parse_is_checked_when_it_is_asked_about() {
    let (mut client, checks) = start();
    let doc = uri("broken.velt");
    client.open(&doc, GOOD);
    checks.begins_with(GOOD);
    checks.go_on();
    assert_eq!(marks(&mut client, &doc, 1), [""; 0]);
    let broken = GOOD.replace("log(n)", "log(n.)");
    client.change(&doc, 2, &broken);
    assert_eq!(marks(&mut client, &doc, 2).len(), 1);
    // The client asks this by itself, and once more with the next letter: neither starts a check.
    let tokens = json!({ "textDocument": { "uri": doc } });
    let first = client.send("textDocument/semanticTokens/full", tokens.clone());
    let typed = GOOD.replace("log(n)", "log(n.t)");
    client.change(&doc, 3, &typed);
    client.answer(&first).response_result.unwrap_err();
    // The text with the letter parses: it is the next that is checked.
    assert_eq!(checks.next(), typed);
    checks.go_on();
    // A completion is what its user waits for.
    client.change(&doc, 4, &broken);
    let (line, col) = pos_of(&broken, "n.)", 2);
    let asked = client.send("textDocument/completion", at(&doc, line, col));
    assert_eq!(checks.next(), broken);
    checks.go_on();
    let items = client.answer(&asked).response_result.unwrap();
    assert!(items.is_array(), "{items}");
    drop(checks);
    client.shutdown();
}

/// What a client asks by itself of a text with a grammar error is answered once that stays as it is.
#[test]
fn a_text_that_stays_broken_is_checked_after_a_while() {
    let (mut client, checks) = start();
    let doc = uri("stays_broken.velt");
    client.open(&doc, GOOD);
    checks.begins_with(GOOD);
    checks.go_on();
    let broken = GOOD.replace(" = 1;", " 1;");
    client.change(&doc, 2, &broken);
    let tokens = json!({ "textDocument": { "uri": doc } });
    let asked = client.send("textDocument/semanticTokens/full", tokens);
    assert_eq!(checks.next(), broken);
    checks.go_on();
    client.answer(&asked).response_result.unwrap();
    drop(checks);
    client.shutdown();
}

/// A letter that breaks the text ends the check that runs, and none of the broken text follows it.
#[test]
fn a_text_that_breaks_while_it_is_checked_is_not_checked_again() {
    let (mut client, checks) = start();
    let doc = uri("breaks.velt");
    client.open(&doc, GOOD);
    checks.begins_with(GOOD);
    client.change(&doc, 2, &GOOD.replace("log(n)", "log(n.)"));
    assert_eq!(marks(&mut client, &doc, 2).len(), 1);
    checks.go_on();
    // Another document's checks come one after the other: that of the broken text would be between them.
    let other = uri("breaks_other.velt");
    client.open(&other, GOOD);
    assert_eq!(checks.next(), GOOD);
    checks.go_on();
    assert_eq!(marks(&mut client, &other, 1), [""; 0]);
    let next = GOOD.replace("log(n)", "log(n + n)");
    client.change(&other, 2, &next);
    assert_eq!(checks.next(), next);
    checks.go_on();
    drop(checks);
    client.shutdown();
}

/// What is still asked of a text that breaks further on is answered, though nothing more is said.
#[test]
fn a_request_that_waits_is_answered_by_the_text_that_broke_behind_it() {
    let (mut client, checks) = start();
    let doc = uri("breaks_behind.velt");
    client.open(&doc, GOOD);
    checks.begins_with(GOOD);
    let (line, col) = pos_of(GOOD, "n: number", 1);
    let asked = client.send("textDocument/completion", at(&doc, line, col));
    let broken = GOOD.replace("log(n)", "log(n.)");
    client.change(&doc, 2, &broken);
    client.synced();
    checks.go_on();
    assert_eq!(checks.next(), broken);
    checks.go_on();
    client.answer(&asked).response_result.unwrap();
    drop(checks);
    client.shutdown();
}

/// A file with a grammar error that another reads: what is asked of that one is answered by the places
/// there are now.
#[test]
fn a_file_that_breaks_is_read_as_it_is_now() {
    let (mut client, checks) = start();
    let (lib, app) = (uri("breaks_lib.velt"), uri("breaks_app.velt"));
    let (def, uses) = (
        "export function f() {}\n",
        "import { f } from \"./breaks_lib\";\nfunction main() {\n  f();\n}\n",
    );
    for (doc, text) in [(&lib, def), (&app, uses)] {
        let path = doc.to_file_path().unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
        client.open(doc, text);
    }
    checks.begins_with(def);
    checks.go_on();
    checks.begins_with(uses);
    checks.go_on();
    assert_eq!(marks(&mut client, &lib, 1), [""; 0]);
    assert_eq!(marks(&mut client, &app, 1), [""; 0]);
    client.change(&lib, 2, &format!("\n{def}const x =\n"));
    assert!(!marks(&mut client, &lib, 2).is_empty());
    let (line, col) = pos_of(uses, "f();", 0);
    let asked = client.send("textDocument/definition", at(&app, line, col));
    assert_eq!(checks.next(), uses);
    checks.go_on();
    let said = client.answer(&asked).response_result.unwrap();
    assert!(
        said.to_string()
            .contains("\"start\":{\"character\":16,\"line\":1}"),
        "{said}"
    );
    drop(checks);
    client.shutdown();
}
