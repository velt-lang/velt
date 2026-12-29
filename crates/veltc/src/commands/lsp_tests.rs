//! The language server with the compiler's own loader: packages, std and open buffers.

use std::time::Duration;

use lsp_server::{Connection, Message, Notification, Request, RequestId};
use serde_json::{json, Value};

use super::*;

fn recv(conn: &Connection) -> Message {
    conn.receiver
        .recv_timeout(Duration::from_secs(30))
        .expect("the server did not answer in time")
}

fn request(conn: &Connection, id: i32, method: &str, params: Value) -> Value {
    let req = Request::new(RequestId::from(id), method.into(), params);
    conn.sender.send(req.into()).unwrap();
    loop {
        if let Message::Response(r) = recv(conn) {
            return r.response_result.unwrap();
        }
    }
}

fn notify(conn: &Connection, method: &str, params: Value) {
    let n = Notification::new(method.into(), params);
    conn.sender.send(n.into()).unwrap();
}

/// The manifest of package `name` in `dir`, with these `dependencies`.
fn write_package(dir: &Path, name: &str, dependencies: &str) {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let manifest = format!(
        "export const pkg: Package = {{ name: \"{name}\", version: \"0.1.0\", dependencies: {{ {dependencies} }} }};"
    );
    std::fs::write(dir.join(vpm::manifest::MANIFEST_FILE), manifest).unwrap();
}

/// Saving a changed `package.velt` reinstalls the package's graph: a new dependency resolves
/// without restarting the server.
#[test]
fn a_saved_manifest_change_reinstalls_the_graph() {
    let dir = tempfile::tempdir().unwrap();
    let (app, util) = (dir.path().join("app"), dir.path().join("util"));
    write_package(&app, "app", "");
    write_package(&util, "util", "");
    std::fs::write(util.join("src/lib.velt"), "export const X: i64 = 1;\n").unwrap();
    let main = app.join("src/main.velt");
    std::fs::write(&main, "function main() {}\n").unwrap();

    let loader = CliLoader::default();
    let graph = loader.graph(&main).expect("the app installs");
    assert!(graph.dependency_root(&main, "util").is_err());
    // Unchanged: the cached graph is reused.
    assert!(loader
        .graph(&main)
        .unwrap()
        .dependency_root(&main, "util")
        .is_err());

    write_package(&app, "app", "util: { path: \"../util\" }");
    let graph = loader.graph(&main).expect("the app installs again");
    assert!(graph.dependency_root(&main, "util").is_ok());
}

/// The module index: std's public modules (no prelude, no internal modules) and the
/// modules of the package's dependencies.
#[test]
fn module_index_lists_std_and_dependencies() {
    let dir = tempfile::tempdir().unwrap();
    let (app, util) = (dir.path().join("app"), dir.path().join("util"));
    write_package(&app, "app", "util: { path: \"../util\" }");
    write_package(&util, "util", "");
    std::fs::write(util.join("src/lib.velt"), "export const X: i64 = 1;\n").unwrap();
    std::fs::write(util.join("src/extra.velt"), "export const Y: i64 = 1;\n").unwrap();
    let main = app.join("src/main.velt");
    std::fs::write(&main, "function main() {}\n").unwrap();

    let specs: Vec<String> = CliLoader::default()
        .module_index(&main)
        .into_iter()
        .map(|e| e.spec)
        .collect();
    for want in [
        "velt/fs",
        "velt/collections",
        "velt/jsx",
        "velt/package",
        "util",
        "util/extra",
    ] {
        assert!(specs.iter().any(|s| s == want), "{want} in {specs:?}");
    }
    for internal in [
        "velt/prelude/array",
        "velt/net/url/encode",
        "velt/net/bytes",
        "velt/encoding/json/generated",
    ] {
        assert!(
            !specs.iter().any(|s| s == internal),
            "{internal} in {specs:?}"
        );
    }
}

/// Import help against the real std: specifiers after `from "velt/`, the exports of a std
/// module inside the braces, and auto-import of a std function.
#[test]
fn import_help_uses_the_std_modules() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.velt");
    std::fs::write(&main, "function main() {}\n").unwrap();
    let main_uri = lsp_types::Url::from_file_path(&main).unwrap();
    let (server_conn, conn) = Connection::memory();
    let server = std::thread::spawn(move || velt_lsp::serve(server_conn, &CliLoader::default()));
    request(&conn, 1, "initialize", json!({ "capabilities": {} }));
    notify(&conn, "initialized", json!({}));
    let text = "import { readFile,  } from \"velt/fs\";\nimport { x } from \"velt/co\";\n\nfunction main() {\n  normali\n}\n";
    let doc = json!({ "uri": main_uri, "languageId": "velt", "version": 1, "text": text });
    notify(
        &conn,
        "textDocument/didOpen",
        json!({ "textDocument": doc }),
    );
    let mut id = 1;
    let mut labels = |line: u32, character: u32| {
        id += 1;
        let at = json!({ "textDocument": { "uri": main_uri }, "position": { "line": line, "character": character } });
        let items = request(&conn, id, "textDocument/completion", at);
        let items = items.get("items").cloned().unwrap_or(items);
        items
            .as_array()
            .unwrap()
            .iter()
            .map(|i| {
                let from = i["labelDetails"]["description"].as_str().unwrap_or("");
                format!("{} {from}", i["label"].as_str().unwrap())
            })
            .collect::<Vec<String>>()
    };
    let names = labels(0, 19);
    assert!(names.contains(&"writeFile ".to_string()), "{names:?}");
    assert!(!names.contains(&"readFile ".to_string()), "{names:?}");
    let specs = labels(1, 26);
    assert!(
        specs.contains(&"velt/collections ".to_string()),
        "{specs:?}"
    );
    let auto = labels(4, 9);
    assert!(
        auto.contains(&"normalize velt/path".to_string()),
        "{auto:?}"
    );
    request(&conn, 99, "shutdown", Value::Null);
    notify(&conn, "exit", Value::Null);
    server.join().unwrap().unwrap();
}

/// Auto-import follows a dependency's re-export of another package (`export * from "dep2"`)
/// through the document's installed graph: dep2's names are offered, and the dependency is
/// never opened as a project of its own (the loader opened the document's package only).
#[test]
fn re_exports_of_dependencies_resolve_without_installing_them() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (app, dep, dep2) = (root.join("app"), root.join("dep"), root.join("dep2"));
    write_package(&app, "app", "dep: { path: \"../dep\" }");
    write_package(&dep, "dep", "dep2: { path: \"../dep2\" }");
    write_package(&dep2, "dep2", "");
    std::fs::write(dep.join("src/lib.velt"), "export * from \"dep2\";\n").unwrap();
    let lib2 = "export function fromDepTwo(): i64 {\n  return 2;\n}\n";
    std::fs::write(dep2.join("src/lib.velt"), lib2).unwrap();
    let main = app.join("src/main.velt");
    let text = "function main() {\n  fromDep\n}\n";
    std::fs::write(&main, text).unwrap();
    let main_uri = lsp_types::Url::from_file_path(&main).unwrap();

    let (server_conn, conn) = Connection::memory();
    let loader = Arc::new(CliLoader::default());
    let serving = loader.clone();
    let server = std::thread::spawn(move || velt_lsp::serve(server_conn, &*serving));
    request(&conn, 1, "initialize", json!({ "capabilities": {} }));
    notify(&conn, "initialized", json!({}));
    let doc = json!({ "uri": main_uri, "languageId": "velt", "version": 1, "text": text });
    notify(
        &conn,
        "textDocument/didOpen",
        json!({ "textDocument": doc }),
    );
    let at =
        json!({ "textDocument": { "uri": main_uri }, "position": { "line": 1, "character": 9 } });
    let items = request(&conn, 2, "textDocument/completion", at);
    let items = items.get("items").cloned().unwrap_or(items);
    let offered = items.as_array().unwrap().iter().any(|i| {
        i["label"] == json!("fromDepTwo") && i["labelDetails"]["description"] == json!("dep")
    });
    assert!(offered, "{items:#}");
    request(&conn, 3, "shutdown", Value::Null);
    notify(&conn, "exit", Value::Null);
    server.join().unwrap().unwrap();
    // Only the document's package was installed (compared canonically: on Windows the
    // loader's keys have no `\\?\` prefix, `canonicalize` adds one).
    let installed: Vec<PathBuf> = loader.packages.lock().unwrap().keys().cloned().collect();
    let installed: Vec<PathBuf> = installed
        .iter()
        .map(|p| p.canonicalize().unwrap())
        .collect();
    assert_eq!(installed, [app]);
}

/// Hover on an import's specifier says whether the module is std's or a package's, and which
/// version: `velt/…` may be either.
#[test]
fn hover_of_an_import_names_the_package_and_its_version() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (app, kv) = (root.join("app"), root.join("kv"));
    write_package(&app, "app", "\"velt/db/kv\": { path: \"../kv\" }");
    write_package(&kv, "velt/db/kv", "");
    let lib = "// Keys and values.\n\nexport const X: i64 = 1;\n";
    std::fs::write(kv.join("src/lib.velt"), lib).unwrap();
    std::fs::write(kv.join("src/sub.velt"), "export const Y: i64 = 2;\n").unwrap();
    std::fs::write(app.join("src/own.velt"), "export const Z: i64 = 3;\n").unwrap();
    let main = app.join("src/main.velt");
    let text = "import { X } from \"velt/db/kv\";\nexport { Y } from \"velt/db/kv/sub\";\nimport { join } from \"velt/path\";\nimport { Z } from \"./own\";\n";
    std::fs::write(&main, text).unwrap();
    let main_uri = lsp_types::Url::from_file_path(&main).unwrap();
    let (server_conn, conn) = Connection::memory();
    let server = std::thread::spawn(move || velt_lsp::serve(server_conn, &CliLoader::default()));
    request(&conn, 1, "initialize", json!({ "capabilities": {} }));
    notify(&conn, "initialized", json!({}));
    let doc = json!({ "uri": main_uri, "languageId": "velt", "version": 1, "text": text });
    let open = json!({ "textDocument": doc });
    notify(&conn, "textDocument/didOpen", open);
    let hover = |id: i32, line: u32, character: u32| {
        let at = json!({ "textDocument": { "uri": main_uri }, "position": { "line": line, "character": character } });
        let shown = request(&conn, id, "textDocument/hover", at);
        (
            shown["contents"]["value"]
                .as_str()
                .unwrap_or("")
                .to_string(),
            shown["range"].clone(),
        )
    };
    let (text, range) = hover(2, 0, 24);
    assert_eq!(
        text,
        "```velt\nmodule \"velt/db/kv\"\n```\n\nPackage `velt/db/kv` 0.1.0.\n\n---\n\nKeys and values."
    );
    assert_eq!(range["start"], json!({ "line": 0, "character": 18 }));
    assert_eq!(range["end"], json!({ "line": 0, "character": 30 }));
    assert_eq!(
        hover(3, 1, 24).0,
        "```velt\nmodule \"velt/db/kv/sub\"\n```\n\nPackage `velt/db/kv` 0.1.0."
    );
    let std = hover(4, 2, 24).0;
    let head = "```velt\nmodule \"velt/path\"\n```\n\nPart of the standard library.\n\n---";
    assert!(std.starts_with(head), "{std}");
    assert_eq!(hover(5, 3, 20).0, "");
    // The name beside it is hovered as before.
    assert!(hover(6, 0, 9).0.contains("X: i64"));
    request(&conn, 7, "shutdown", Value::Null);
    notify(&conn, "exit", Value::Null);
    server.join().unwrap().unwrap();
}

/// The real loader: unsaved buffers win over the disk; imports of files only on disk resolve.
#[test]
fn server_uses_the_cli_loader_with_open_buffers() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.velt");
    let util = dir.path().join("util.velt");
    std::fs::write(&main, "function main() {}\n").unwrap();
    std::fs::write(&util, "export function helper(): i64 {\n  return 1;\n}\n").unwrap();
    let main_uri = lsp_types::Url::from_file_path(&main).unwrap();

    let (server_conn, conn) = Connection::memory();
    let server = std::thread::spawn(move || velt_lsp::serve(server_conn, &CliLoader::default()));
    request(&conn, 1, "initialize", json!({ "capabilities": {} }));
    notify(&conn, "initialized", json!({}));
    let unsaved =
        "import { helper } from \"./util\";\nfunction main() {\n  const x: string = helper();\n}\n";
    let doc = json!({ "uri": main_uri, "languageId": "velt", "version": 1, "text": unsaved });
    notify(
        &conn,
        "textDocument/didOpen",
        json!({ "textDocument": doc }),
    );

    let diags = loop {
        if let Message::Notification(n) = recv(&conn) {
            if n.method == "textDocument/publishDiagnostics" {
                break n.params;
            }
        }
    };
    let messages: Vec<&str> = diags["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["message"].as_str().unwrap())
        .collect();
    assert!(
        messages.len() == 1 && messages[0].contains("mismatched types"),
        "{messages:?}"
    );

    let at =
        json!({ "textDocument": { "uri": main_uri }, "position": { "line": 2, "character": 21 } });
    let loc = request(&conn, 2, "textDocument/definition", at);
    let target = lsp_types::Url::parse(loc["uri"].as_str().unwrap()).unwrap();
    assert_eq!(
        std::fs::canonicalize(target.to_file_path().unwrap()).unwrap(),
        std::fs::canonicalize(&util).unwrap()
    );
    assert_eq!(loc["range"]["start"], json!({ "line": 0, "character": 16 }));

    request(&conn, 3, "shutdown", Value::Null);
    notify(&conn, "exit", Value::Null);
    server.join().unwrap().unwrap();
}

/// JSX completion against std/jsx (its `IntrinsicElements` is re-exported from another
/// module and refers to named attribute types).
#[test]
fn jsx_completion_uses_the_std_runtime() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.velt");
    std::fs::write(
        &main,
        "function main() {}
",
    )
    .unwrap();
    let main_uri = lsp_types::Url::from_file_path(&main).unwrap();
    let (server_conn, conn) = Connection::memory();
    let server = std::thread::spawn(move || velt_lsp::serve(server_conn, &CliLoader::default()));
    request(&conn, 1, "initialize", json!({ "capabilities": {} }));
    notify(&conn, "initialized", json!({}));
    let text = "function page(): JSX.Element {
  const x = <p>x</p>;
  return <a 
}
";
    let doc = json!({ "uri": main_uri, "languageId": "velt", "version": 1, "text": text });
    notify(
        &conn,
        "textDocument/didOpen",
        json!({ "textDocument": doc }),
    );
    let at =
        json!({ "textDocument": { "uri": main_uri }, "position": { "line": 2, "character": 12 } });
    let items = request(&conn, 2, "textDocument/completion", at);
    let labels: Vec<&str> = items
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["label"].as_str().unwrap())
        .collect();
    assert!(
        labels.contains(&"href") && labels.contains(&"class"),
        "{labels:?}"
    );
    request(&conn, 3, "shutdown", Value::Null);
    notify(&conn, "exit", Value::Null);
    server.join().unwrap().unwrap();
}

/// Hover on a standard-library function shows its doc comment.
#[test]
fn hover_shows_std_doc_comments() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.velt");
    let text = "import { normalize } from \"velt/path\";\nfunction main() {\n  console.log(normalize(\"a//b\"));\n}\n";
    std::fs::write(&main, text).unwrap();
    let main_uri = lsp_types::Url::from_file_path(&main).unwrap();
    let (server_conn, conn) = Connection::memory();
    let server = std::thread::spawn(move || velt_lsp::serve(server_conn, &CliLoader::default()));
    request(&conn, 1, "initialize", json!({ "capabilities": {} }));
    notify(&conn, "initialized", json!({}));
    let doc = json!({ "uri": main_uri, "languageId": "velt", "version": 1, "text": text });
    notify(
        &conn,
        "textDocument/didOpen",
        json!({ "textDocument": doc }),
    );
    let at = json!({
        "textDocument": { "uri": main_uri },
        "position": position(text, "normalize(\"", 0),
    });
    let hover = request(&conn, 2, "textDocument/hover", at);
    let value = hover["contents"]["value"].as_str().unwrap();
    assert!(
        value.starts_with("```velt\nfunction normalize(p: string): string\n```\n\n---\n\n")
            && value.contains("Resolves \".\" and \"..\" segments"),
        "{value}"
    );
    request(&conn, 3, "shutdown", Value::Null);
    notify(&conn, "exit", Value::Null);
    server.join().unwrap().unwrap();
}

const STD_DOCS: &str = "async function main() {
  const res = await fetch(\"http://localhost:1/\");
  console.log(res.headers.get(\"a\"));
  setTimeout(() => {}, 10).unref();
  console.log([1, 2].findIndex((x) => x > 1));
  const h = new Headers();
  h.
}
";

/// The prelude's and the fetch globals' doc comments (converted to `/** */` in #520) in
/// hover, completion and signature help, through the real loader and std.
#[test]
fn std_globals_and_prelude_methods_show_their_docs() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.velt");
    std::fs::write(&main, STD_DOCS).unwrap();
    let main_uri = lsp_types::Url::from_file_path(&main).unwrap();
    let (server_conn, conn) = Connection::memory();
    let server = std::thread::spawn(move || velt_lsp::serve(server_conn, &CliLoader::default()));
    request(&conn, 1, "initialize", json!({ "capabilities": {} }));
    notify(&conn, "initialized", json!({}));
    let doc = json!({ "uri": main_uri, "languageId": "velt", "version": 1, "text": STD_DOCS });
    notify(
        &conn,
        "textDocument/didOpen",
        json!({ "textDocument": doc }),
    );
    let at = |needle: &str, delta: usize| json!({ "textDocument": { "uri": main_uri }, "position": position(STD_DOCS, needle, delta) });
    let mut id = 2;
    let mut hover = |needle: &str| {
        id += 1;
        let hover = request(&conn, id, "textDocument/hover", at(needle, 0));
        let value = hover["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .to_string();
        value
            .split_once("\n```\n\n---\n\n")
            .map(|(_, d)| d.to_string())
            .unwrap_or_else(|| format!("no doc: {value}"))
    };
    let fetch = hover("fetch(\"");
    assert!(fetch.starts_with("Sends a request."), "{fetch}");
    let get = hover("get(\"a\")");
    assert!(get.starts_with("The values of `name` joined"), "{get}");
    let unref = hover("unref()");
    assert!(unref.starts_with("Lets the process exit"), "{unref}");
    let find = hover("findIndex(");
    assert!(find.starts_with("Index of the first element"), "{find}");

    // Completion: a fetch global's members resolve to their docs.
    let items = request(&conn, 20, "textDocument/completion", at("h.\n", 2));
    let list = items.get("items").unwrap_or(&items).as_array().unwrap();
    let get = list.iter().find(|i| i["label"] == json!("get")).unwrap();
    let resolved = request(&conn, 21, "completionItem/resolve", get.clone());
    let value = resolved["documentation"]["value"].as_str().unwrap_or("");
    assert!(value.starts_with("The values of `name` joined"), "{value}");

    // Signature help: the global `fetch`.
    let help = request(&conn, 22, "textDocument/signatureHelp", at("fetch(\"", 6));
    let value = help["signatures"][0]["documentation"]["value"]
        .as_str()
        .unwrap_or("");
    assert!(value.starts_with("Sends a request."), "{value}");
    request(&conn, 99, "shutdown", Value::Null);
    notify(&conn, "exit", Value::Null);
    server.join().unwrap().unwrap();
}

const GENERATORS: &str = "function* count(limit: i64): Generator<i64> {
  for (let i = 0; i < limit; i++) {
yield i * 2;
  }
}

async function* pages(n: i64): AsyncGenerator<string> {
  yield `page ${n}`;
}

async function main() {
  for await (const page of pages(2)) {
console.log(page);
  }
  for (const c of count(3)) {
console.log(c);
  }
}
";

/// (line, character) of `needle` (+`delta`) in `text`.
fn position(text: &str, needle: &str, delta: usize) -> Value {
    let offset = text.find(needle).expect("needle in text") + delta;
    let before = &text[..offset];
    let line = before.matches('\n').count();
    let character = before.len() - before.rfind('\n').map_or(0, |i| i + 1);
    json!({ "line": line, "character": character })
}

/// Hover and go to definition on `yield` operands, generator parameters and `for await`
/// bindings, with the std prelude's `Generator` / `AsyncGenerator`.
#[test]
fn hover_and_definition_in_generators() {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.velt");
    std::fs::write(&main, GENERATORS).unwrap();
    let main_uri = lsp_types::Url::from_file_path(&main).unwrap();
    let (server_conn, conn) = Connection::memory();
    let server = std::thread::spawn(move || velt_lsp::serve(server_conn, &CliLoader::default()));
    request(&conn, 1, "initialize", json!({ "capabilities": {} }));
    notify(&conn, "initialized", json!({}));
    let doc = json!({ "uri": main_uri, "languageId": "velt", "version": 1, "text": GENERATORS });
    notify(
        &conn,
        "textDocument/didOpen",
        json!({ "textDocument": doc }),
    );
    let diags = loop {
        if let Message::Notification(n) = recv(&conn) {
            if n.method == "textDocument/publishDiagnostics" {
                break n.params;
            }
        }
    };
    assert_eq!(diags["diagnostics"], json!([]));
    let mut id = 1;
    let mut ask = |method: &str, needle: &str, delta: usize| {
        id += 1;
        let at = json!({
            "textDocument": { "uri": main_uri },
            "position": position(GENERATORS, needle, delta),
        });
        request(&conn, id, method, at)
    };
    let cases = [
        ("limit; i++", "(parameter) limit: i64", Some((0, 16))),
        ("i * 2", "let i: i64", Some((1, 11))),
        ("* 2", "i64", None),
        ("n}`", "(parameter) n: i64", Some((6, 22))),
        ("page);", "const page: string", Some((11, 19))),
        ("c);", "const c: i64", Some((14, 13))),
        (
            "pages(2)",
            "function pages(n: i64): AsyncGenerator<string>",
            Some((6, 16)),
        ),
    ];
    for (needle, hover, def) in cases {
        let h = ask("textDocument/hover", needle, 0);
        assert_eq!(
            h["contents"]["value"],
            json!(format!("```velt\n{hover}\n```")),
            "hover at `{needle}`"
        );
        let d = ask("textDocument/definition", needle, 0);
        let want = def.map_or(
            Value::Null,
            |(line, character)| json!({ "line": line, "character": character }),
        );
        let got = if d.is_null() {
            d
        } else {
            d["range"]["start"].clone()
        };
        assert_eq!(got, want, "definition of `{needle}`");
    }
    id += 1;
    request(&conn, id, "shutdown", Value::Null);
    notify(&conn, "exit", Value::Null);
    server.join().unwrap().unwrap();
}

/// What the package exports may not import a dev dependency, and the editor says so there; its tests,
/// and a file it only opened, may.
#[test]
fn a_dev_dependency_is_refused_in_what_is_exported_alone() {
    let dir = tempfile::tempdir().unwrap();
    let (app, kit) = (dir.path().join("app"), dir.path().join("kit"));
    // The closing braces are `write_package`'s.
    let dev = "}, devDependencies: { kit: { path: \"../kit\" }";
    write_package(&app, "app", dev);
    write_package(&kit, "kit", "");
    std::fs::write(kit.join("src/lib.velt"), "export const X: i64 = 1;\n").unwrap();
    let text = "import { X } from \"kit\";\n\nexport const Y: i64 = X;\n";
    let errors = |file: &str| {
        let path = app.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        // As it is in the editor, not on disk.
        let overlay = HashMap::from([(path.clone(), text.to_string())]);
        let (mut sm, mut diags) = (SourceMap::new(), vec![]);
        CliLoader::default()
            .load(&path, &overlay, &mut sm, &mut diags)
            .unwrap();
        let shown: Vec<String> = diags.iter().map(|d| d.render(&sm)).collect();
        shown
    };
    for file in ["tests/a.velt", "tools/a.velt", "src/a.test.velt"] {
        assert_eq!(errors(file), [""; 0], "{file}");
    }
    let found = errors("src/a.velt");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("a.velt:1:19: error: `kit` is a dev dependency"),
        "{found:?}"
    );
}
