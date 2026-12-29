//! The language server shows what source generators report (`JSON.parse`'s "cannot decode"
//! errors are std's generator's): its own check runs no generator, so `velt lsp` runs them after
//! each analysis, in the background, and adds their errors to the document's diagnostics.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

/// `velt lsp` over its standard streams.
struct Server {
    child: Child,
    stdin: ChildStdin,
    messages: Receiver<Value>,
    /// Messages received but not asked for yet, in order.
    skipped: Vec<Value>,
    /// The lines of its standard error.
    says: Receiver<String>,
}

impl Server {
    fn start(dir: &Path) -> Server {
        Server::start_with(dir, &[])
    }

    fn start_with(dir: &Path, env: &[(&str, &str)]) -> Server {
        let mut child = Command::new(env!("CARGO_BIN_EXE_velt"))
            .arg("lsp")
            .current_dir(dir)
            .env("VELT_BUILD_CACHE", dir.join("cache"))
            .envs(env.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start velt lsp");
        let stdin = child.stdin.take().expect("stdin");
        let mut stdout = BufReader::new(child.stdout.take().expect("stdout"));
        let stderr = BufReader::new(child.stderr.take().expect("stderr"));
        let (said, says) = channel();
        std::thread::spawn(move || {
            for line in stderr.lines().map_while(Result::ok) {
                let _ = said.send(line);
            }
        });
        let (tx, messages) = channel();
        std::thread::spawn(move || loop {
            let mut len = 0;
            loop {
                let mut line = String::new();
                if stdout.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                let line = line.trim_end();
                if line.is_empty() {
                    break;
                }
                if let Some(n) = line.strip_prefix("Content-Length: ") {
                    len = n.parse().expect("a length");
                }
            }
            let mut body = vec![0; len];
            if stdout.read_exact(&mut body).is_err() {
                return;
            }
            let msg: Value = serde_json::from_slice(&body).expect("a JSON message");
            if tx.send(msg).is_err() {
                return;
            }
        });
        Server {
            child,
            stdin,
            messages,
            skipped: vec![],
            says,
        }
    }

    /// What is said next of a document and the generators: `asked`, `right` when that has ended with
    /// nothing wrong, or `known`.
    /// (`VELT_SEMA_TIMINGS`.)
    fn next_ask(&self) -> String {
        loop {
            let line = self.says.recv_timeout(Duration::from_secs(600));
            let line = line.expect("a check asks for generated code");
            if let Some(what) = line.strip_prefix("velt-lsp: generators for ") {
                return what.to_string();
            }
        }
    }

    fn send(&mut self, msg: Value) {
        let body = msg.to_string();
        write!(self.stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).expect("write");
        self.stdin.flush().expect("flush");
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.send(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    /// The first message not taken yet that `want` accepts; fails after `limit`.
    fn wait(&mut self, limit: Duration, want: impl Fn(&Value) -> bool) -> Value {
        if let Some(i) = self.skipped.iter().position(&want) {
            return self.skipped.remove(i);
        }
        let end = Instant::now() + limit;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let msg = (self.messages.recv_timeout(left)).expect("the server answers in time");
            if want(&msg) {
                return msg;
            }
            self.skipped.push(msg);
        }
    }

    fn request(&mut self, id: i64, method: &str, params: Value) -> Value {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        self.wait(Duration::from_secs(60), |m| m["id"] == json!(id))
    }

    /// The next diagnostics published for version `version` of the document.
    fn diagnostics(&mut self, version: i64) -> Vec<Value> {
        let msg = self.wait(Duration::from_secs(600), |m| {
            m["method"] == "textDocument/publishDiagnostics" && m["params"]["version"] == version
        });
        msg["params"]["diagnostics"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn program(ty: &str) -> String {
    format!(
        "function main() {{\n\
         \x20 const s = \"{{}}\";\n\
         \x20 const v = JSON.parse<{ty}>(s);\n\
         \x20 console.log(v);\n\
         }}\n"
    )
}

/// `JSON.parse<{ a: number | undefined }>` shows the generator's error at the call, after the
/// document's own diagnostics (which do not wait for it); fixed, the error goes away.
#[test]
fn generator_errors_are_shown_and_cleared() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let main = tmp.path().join("main.velt");
    let bad = program("{ a: number | undefined }");
    std::fs::write(&main, &bad).expect("main");
    let uri = url(&main);
    let mut server = Server::start(tmp.path());
    server.request(1, "initialize", json!({ "capabilities": {} }));
    server.notify("initialized", json!({}));
    let doc = json!({ "uri": uri, "languageId": "velt", "version": 1, "text": bad });
    server.notify("textDocument/didOpen", json!({ "textDocument": doc }));
    // The analysis's, then the generators'.
    assert_eq!(server.diagnostics(1), Vec::<Value>::new());
    let found = server.diagnostics(1);
    let undefined = |d: &Value| {
        d["message"]
            .as_str()
            .is_some_and(|m| m.contains("may hold `undefined`"))
    };
    let error = found.iter().find(|d| undefined(d));
    let error = error.unwrap_or_else(|| panic!("no generator error in {found:#?}"));
    assert_eq!(error["severity"], 1, "{error:#}");
    assert_eq!(error["range"]["start"]["line"], 2, "{error:#}");
    // Hover answers while the generators run again.
    let fixed = program("{ a: number | null }");
    let change = json!({
        "textDocument": { "uri": uri, "version": 2 },
        "contentChanges": [{ "text": fixed }],
    });
    server.notify("textDocument/didChange", change);
    let at = json!({
        "textDocument": { "uri": uri },
        "position": { "line": 2, "character": 9 },
    });
    let hover = server.request(2, "textDocument/hover", at);
    assert!(hover["result"].is_object(), "{hover:#}");
    // The error is kept until the generators ran on the fixed text (no blinking).
    let kept = server.diagnostics(2);
    assert!(kept.iter().any(undefined), "{kept:#?}");
    assert_eq!(server.diagnostics(2), Vec::<Value>::new());
    // Broken again: shown again (from the generators' cache).
    let change = json!({
        "textDocument": { "uri": uri, "version": 3 },
        "contentChanges": [{ "text": bad }],
    });
    server.notify("textDocument/didChange", change);
    assert_eq!(server.diagnostics(3), Vec::<Value>::new());
    let found = server.diagnostics(3);
    assert!(found.iter().any(undefined), "{found:#?}");
    server.request(3, "shutdown", Value::Null);
    server.notify("exit", Value::Null);
}

/// Generated code uses globals no source file of the program names (`toFixed`, `Math.cbrt`,
/// `JSON`): right code is no error in the editor, and wrong code beside it still is one.
#[test]
fn generated_code_has_the_globals_it_uses() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let generator = r#"import { InstanceRequest, Output } from "velt/generate";
export function show(req: InstanceRequest, out: Output): void {
  const x = req.params[0];
  out.line(`return ${x}.${"to" + "Fixed"}(2) + Math.${"cb" + "rt"}(27) + JSON.stringify(${x});`);
}
export function wrong(req: InstanceRequest, out: Output): void {
  out.line(`return nowhere;`);
}
"#;
    std::fs::write(tmp.path().join("gen.velt"), generator).expect("gen");
    let text = "declare generated(\"./gen\") function show<T>(x: number): string;\n\
        declare generated(\"./gen\") function wrong<T>(x: number): string;\n\
        console.log(show<i64>(1.5));\nconsole.log(wrong<i64>(1.5));\n";
    let main = tmp.path().join("main.velt");
    std::fs::write(&main, text).expect("main");
    let mut server = Server::start(tmp.path());
    server.request(1, "initialize", json!({ "capabilities": {} }));
    server.notify("initialized", json!({}));
    let doc = json!({ "uri": url(&main), "languageId": "velt", "version": 1, "text": text });
    server.notify("textDocument/didOpen", json!({ "textDocument": doc }));
    assert_eq!(server.diagnostics(1), Vec::<Value>::new());
    let found = server.diagnostics(1);
    let lines: Vec<&Value> = (found.iter())
        .map(|d| &d["range"]["start"]["line"])
        .collect();
    assert_eq!(lines, [3], "{found:#?}");
    server.request(2, "shutdown", Value::Null);
    server.notify("exit", Value::Null);
}

fn url(path: &Path) -> String {
    let path = path.canonicalize().expect("canonical path");
    let text = path.to_string_lossy().replace('\\', "/");
    let text = text.strip_prefix("//?/").unwrap_or(&text).to_string();
    match text.starts_with('/') {
        true => format!("file://{text}"),
        false => format!("file:///{text}"),
    }
}

/// A generator that never returns, for `hello<User>()` in `main.velt`.
const ENDLESS: &str = "import { InstanceRequest, Output } from \"velt/generate\";\n\
     export function hello(req: InstanceRequest, out: Output): void {\n\
     \x20 let n: i64 = 0;\n\
     \x20 while (n >= 0) { n = (n + 1) % 1000; }\n\
     \x20 out.line(`return \"never\";`);\n\
     }\n";

const HELLO: &str = "declare generated(\"./gen\") function hello<T>(): string;\n\
     class User {}\n\
     function main() { console.log(hello<User>()); }\n";

/// How many processes run a generator host built into the build cache `cache`.
fn hosts_running(cache: &Path) -> usize {
    // As the server names it, and with links resolved (without Windows' `\\?\` prefix).
    let dir = cache.join("generate-host");
    let dirs: Vec<String> = [dir.clone(), dir.canonicalize().unwrap_or(dir)]
        .iter()
        .map(|d| d.to_string_lossy().replace("\\\\?\\", "").to_lowercase())
        .collect();
    let listing = if cfg!(windows) {
        let script = "Get-Process | ForEach-Object { $_.Path }";
        Command::new("powershell")
            .args(["-NoProfile", "-Command", script])
            .output()
    } else {
        Command::new("ps").args(["-eo", "args="]).output()
    };
    let listing = listing.expect("list processes");
    let text = String::from_utf8_lossy(&listing.stdout).to_lowercase();
    text.lines()
        // The program, not an argument (the linker building the host names it too).
        .filter(|l| dirs.iter().any(|d| l.trim_start().starts_with(d.as_str())))
        .count()
}

/// Wait (polling, up to `limit`) until `done` holds.
fn eventually(limit: Duration, what: &str, done: impl Fn() -> bool) {
    let end = Instant::now() + limit;
    while !done() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// A project whose generator never returns, open in a language server without a time limit,
/// once the server runs its host.
fn endless_host() -> (tempfile::TempDir, Server) {
    let tmp = tempfile::tempdir().expect("temp dir");
    let main = tmp.path().join("main.velt");
    std::fs::write(&main, HELLO).expect("main");
    std::fs::write(tmp.path().join("gen.velt"), ENDLESS).expect("gen");
    let mut server = Server::start_with(tmp.path(), &[("VELT_GENERATOR_TIMEOUT", "0")]);
    server.request(1, "initialize", json!({ "capabilities": {} }));
    server.notify("initialized", json!({}));
    let doc = json!({ "uri": url(&main), "languageId": "velt", "version": 1, "text": HELLO });
    server.notify("textDocument/didOpen", json!({ "textDocument": doc }));
    let cache = tmp.path().join("cache");
    eventually(Duration::from_secs(600), "the host never started", || {
        hosts_running(&cache) > 0
    });
    (tmp, server)
}

/// A host the server started stops when the server exits.
#[test]
fn a_host_stops_with_the_language_server() {
    let (tmp, mut server) = endless_host();
    server.request(2, "shutdown", Value::Null);
    server.notify("exit", Value::Null);
    let _ = server.child.wait();
    let cache = tmp.path().join("cache");
    eventually(
        Duration::from_secs(30),
        "the host outlived the server",
        || hosts_running(&cache) == 0,
    );
}

/// A host the server started dies with it when the server is killed (Linux: the parent-death
/// signal; Windows: the kill-on-close job). macOS stops hosts only at a clean exit.
#[cfg(any(target_os = "linux", windows))]
#[test]
fn a_host_dies_with_a_killed_language_server() {
    let (tmp, mut server) = endless_host();
    server.child.kill().expect("kill the server");
    let _ = server.child.wait();
    let cache = tmp.path().join("cache");
    eventually(
        Duration::from_secs(30),
        "the host outlived the killed server",
        || hosts_running(&cache) == 0,
    );
}

/// A package whose generator refuses a type with a field `bad`.
fn hello_package(dir: &Path) {
    let files = [
        ("package.velt", HELLO_MANIFEST),
        (
            "src/helper.velt",
            "export function word(): string { return \"hi\"; }\n",
        ),
        (
            "src/gen.velt",
            "import { InstanceRequest, Output } from \"velt/generate\";
import { word } from \"./helper\";
export function hello(req: InstanceRequest, out: Output): void {
  for (const f of req.model.type(req.args[0]).fields) {
    if (f.name == \"bad\") { out.error(\"a bad field\", -1); return; }
  }
  out.line(`return \"${word()}\";`);
}
",
        ),
        (
            "src/hello.velt",
            "export declare generated(\"./gen\") function hello<T>(): string;\n",
        ),
        (
            "src/inner.velt",
            "export interface Inner { deep: number; }\n",
        ),
        (
            "src/unseen.velt",
            "export function unseen(): number { return 1; }\n",
        ),
        (
            "src/types.velt",
            "import { Inner } from \"./inner\";
import { unseen } from \"./unseen\";
export const size = unseen();
export interface Item { name: string; inner: Inner; }
export interface Wrong { bad: number; }
",
        ),
    ];
    std::fs::create_dir_all(dir.join("src")).expect("src");
    for (name, text) in files {
        std::fs::write(dir.join(name), text).expect(name);
    }
}

const HELLO_MANIFEST: &str = "export const pkg: Package = { name: \"hello\", version: \"0.1.0\", define: { WORD: \"1\" } };\n";

/// A document that asks for `hello<{ty}>`.
fn asks(ty: &str) -> String {
    format!(
        "import {{ hello }} from \"./hello\";\nimport {{ {ty} }} from \"./types\";\nexport function say(): string {{ return hello<{ty}>(); }}\n"
    )
}

/// The generators are asked once for an instance that is right: not again in another document, nor
/// after a letter, but after a change of anything its code is made of. One that is wrong is asked for
/// each time, wherever it is.
#[test]
fn the_generators_are_asked_once_for_what_is_right() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let dir = tmp.path().canonicalize().expect("canonical path");
    hello_package(&dir);
    let file = |name: &str| dir.join("src").join(name);
    let mut server = Server::start_with(&dir, &[("VELT_SEMA_TIMINGS", "1")]);
    server.request(1, "initialize", json!({ "capabilities": {} }));
    server.notify("initialized", json!({}));
    let mut version = 1;
    let open = |server: &mut Server, name: &str, text: &str| {
        let doc =
            json!({ "uri": url(&file(name)), "languageId": "velt", "version": 1, "text": text });
        server.notify("textDocument/didOpen", json!({ "textDocument": doc }));
    };
    let mut letter = |server: &mut Server, name: &str, text: &str| {
        version += 1;
        let params = json!({
            "textDocument": { "uri": url(&file(name)), "version": version },
            "contentChanges": [{ "text": format!("{text}// {version}\n") }],
        });
        server.notify("textDocument/didChange", params);
    };
    let changed = |server: &mut Server, path: &Path, text: &str| {
        std::fs::write(path, text).expect("written");
        let changes = json!([{ "uri": url(path), "type": 2 }]);
        server.notify(
            "workspace/didChangeWatchedFiles",
            json!({ "changes": changes }),
        );
    };
    let (item, wrong) = (asks("Item"), asks("Wrong"));
    let own = format!("{item}export const n: number = \"one\";\n");
    // All there before: a new file in the generator's folder may be one of its own, which asks again.
    let docs = [
        ("a.velt", &item),
        ("b.velt", &item),
        ("own.velt", &own),
        ("c.velt", &wrong),
        ("d.velt", &wrong),
    ];
    for (name, text) in docs {
        std::fs::write(file(name), text).expect(name);
    }
    open(&mut server, "a.velt", &item);
    assert_eq!(server.next_ask(), "a.velt: asked");
    assert_eq!(server.next_ask(), "a.velt: right");
    letter(&mut server, "a.velt", &item);
    assert_eq!(server.next_ask(), "a.velt: known");
    // Another document, and one that has an error of its own.
    open(&mut server, "b.velt", &item);
    assert_eq!(server.next_ask(), "b.velt: known");
    open(&mut server, "own.velt", &own);
    let said = server.wait(Duration::from_secs(600), |m| {
        m["params"]["uri"] == json!(url(&file("own.velt")))
    });
    assert_eq!(
        said["params"]["diagnostics"].as_array().map(Vec::len),
        Some(1),
        "{said:#}"
    );
    assert_eq!(server.next_ask(), "own.velt: known");
    // Wrong, in two documents: each is told, and asks again after a letter.
    for name in ["c.velt", "d.velt"] {
        open(&mut server, name, &wrong);
        assert_eq!(server.next_ask(), format!("{name}: asked"));
        server.wait(Duration::from_secs(600), |m| {
            m["params"]["uri"] == json!(url(&file(name))) && m.to_string().contains("a bad field")
        });
    }
    letter(&mut server, "c.velt", &wrong);
    assert_eq!(server.next_ask(), "c.velt: asked");
    for name in ["b.velt", "own.velt", "c.velt", "d.velt"] {
        let doc = json!({ "textDocument": { "uri": url(&file(name)) } });
        server.notify("textDocument/didClose", doc);
    }
    // What its code is made of: a field two types down, a module the generator imports, the manifest.
    let inner = "export interface Inner { deep: string; }\n";
    changed(&mut server, &file("inner.velt"), inner);
    asked_then_known(&mut server, &mut letter, &item);
    // One that the types' module uses: the generator sees nothing of it, but the code it writes may.
    let unseen = "export function unseen(): number { return 2; }\n";
    changed(&mut server, &file("unseen.velt"), unseen);
    asked_then_known(&mut server, &mut letter, &item);
    let helper = "export function word(): string { return \"hello\"; }\n";
    changed(&mut server, &file("helper.velt"), helper);
    letter(&mut server, "a.velt", &item);
    asked_then_known(&mut server, &mut letter, &item);
    let manifest = HELLO_MANIFEST.replace("\"1\"", "\"22\"");
    changed(&mut server, &dir.join("package.velt"), &manifest);
    asked_then_known(&mut server, &mut letter, &item);
    let doc = json!({ "textDocument": { "uri": url(&file("a.velt")) } });
    server.notify("textDocument/didClose", doc);
    // Also for std's generators, which don't read it themselves.
    let parsed = "export function age(text: string): number | undefined { return JSON.parse<{ age?: number }>(text).age; }\n";
    std::fs::write(file("json.velt"), parsed).expect("json.velt");
    open(&mut server, "json.velt", parsed);
    assert_eq!(server.next_ask(), "json.velt: asked");
    assert_eq!(server.next_ask(), "json.velt: right");
    letter(&mut server, "json.velt", parsed);
    assert_eq!(server.next_ask(), "json.velt: known");
    // Plain data, for which the check runs no generator.
    let plain = parsed.replace("age?", "age");
    std::fs::write(file("plain.velt"), &plain).expect("plain.velt");
    open(&mut server, "plain.velt", &plain);
    assert_eq!(server.next_ask(), "plain.velt: asked");
    assert_eq!(server.next_ask(), "plain.velt: right");
    let doc = json!({ "textDocument": { "uri": url(&file("plain.velt")) } });
    server.notify("textDocument/didClose", doc);
    changed(&mut server, &dir.join("package.velt"), HELLO_MANIFEST);
    assert_eq!(server.next_ask(), "json.velt: asked");
    server.request(3, "shutdown", Value::Null);
    server.notify("exit", Value::Null);
}

/// Two programs with the same text, whose `./gen` is another: what is right in one says nothing of the
/// other.
#[test]
fn the_same_text_in_another_folder_has_its_own_generator() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let dir = tmp.path().canonicalize().expect("canonical path");
    let main = "declare generated(\"./gen\") function hello<T>(): string;
function main() { console.log(hello<i64>()); }
";
    let gens = [
        ("a", "out.line(`return \"hi\";`);"),
        ("b", "out.error(\"not here\", -1);"),
    ];
    for (name, body) in gens {
        std::fs::create_dir(dir.join(name)).expect(name);
        std::fs::write(dir.join(name).join("main.velt"), main).expect("main.velt");
        let gen = format!(
            "import {{ InstanceRequest, Output }} from \"velt/generate\";
export function hello(req: InstanceRequest, out: Output): void {{ {body} }}
"
        );
        std::fs::write(dir.join(name).join("gen.velt"), gen).expect("gen.velt");
    }
    let mut server = Server::start_with(&dir, &[("VELT_SEMA_TIMINGS", "1")]);
    server.request(1, "initialize", json!({ "capabilities": {} }));
    server.notify("initialized", json!({}));
    let of = |name: &str| url(&dir.join(name).join("main.velt"));
    let open = |server: &mut Server, name: &str| {
        let doc = json!({ "uri": of(name), "languageId": "velt", "version": 1, "text": main });
        server.notify("textDocument/didOpen", json!({ "textDocument": doc }));
    };
    open(&mut server, "a");
    assert_eq!(server.next_ask(), "main.velt: asked");
    assert_eq!(server.next_ask(), "main.velt: right");
    open(&mut server, "b");
    assert_eq!(server.next_ask(), "main.velt: asked");
    server.wait(Duration::from_secs(600), |m| {
        m["params"]["uri"] == json!(of("b")) && m.to_string().contains("not here")
    });
    server.request(3, "shutdown", Value::Null);
    server.notify("exit", Value::Null);
}

/// The generators are asked for `a.velt`, and once that has ended they aren't after a letter.
fn asked_then_known(
    server: &mut Server,
    letter: &mut impl FnMut(&mut Server, &str, &str),
    text: &str,
) {
    assert_eq!(server.next_ask(), "a.velt: asked");
    assert_eq!(server.next_ask(), "a.velt: right");
    letter(server, "a.velt", text);
    assert_eq!(server.next_ask(), "a.velt: known");
}
