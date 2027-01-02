//! Document symbols, go to definition, hover and completion.

use lsp_types::Url;
use serde_json::{json, Value};

use super::client::{at, pos_of, uri, Client};

const APP: &str = r#"import { helper as twice } from "./nav_util";

class User {
  name: string;
  age: i64;
  constructor(name: string) {
    this.name = name;
    this.age = 0;
  }
  greet(): string {
    return this.name;
  }
}

enum Color { Red, Green = 5 }

type Shape = { kind: "circle"; r: f64 } | { kind: "empty" };

function area(s: Shape, c: Color): f64 {
  switch (s.kind) {
    case "circle":
      return s.r * s.r;
    case "empty":
      return c == Color.Green ? 1.0 : 0.0;
  }
}

function main() {
  const total = twice(2);
  let u: User = new User("a");
  u.greet();
  for (let i = 0; i < 3; i++) {
    console.log(total + i);
  }
}
"#;

const UTIL: &str = "export function helper(x: i64): i64 {\n  return x * 2;\n}\n";

/// A client with `nav_app.velt` (returned URI) and `nav_util.velt` open.
fn open_app() -> (Client, Url) {
    let mut client = Client::start();
    let app = uri("nav_app.velt");
    client.open(&uri("nav_util.velt"), UTIL);
    client.open(&app, APP);
    let diags = client.diagnostics(&app);
    for d in diags["diagnostics"].as_array().unwrap() {
        let msg = d["message"].as_str().unwrap();
        assert!(
            !msg.starts_with("expected"),
            "test source must parse: {msg}"
        );
    }
    (client, app)
}

/// Go to definition at the first `needle` (+`delta`) of `APP`; returns (uri, line, character).
fn definition(client: &mut Client, app: &Url, needle: &str, delta: usize) -> (String, u32, u32) {
    let (line, col) = pos_of(APP, needle, delta);
    let loc = client.request("textDocument/definition", at(app, line, col));
    assert!(!loc.is_null(), "no definition for `{needle}`");
    let start = &loc["range"]["start"];
    (
        loc["uri"].as_str().unwrap().to_string(),
        start["line"].as_u64().unwrap() as u32,
        start["character"].as_u64().unwrap() as u32,
    )
}

#[test]
fn document_symbols_nest_members() {
    let (mut client, app) = open_app();
    let symbols = client.request(
        "textDocument/documentSymbol",
        json!({ "textDocument": { "uri": app } }),
    );
    let names: Vec<&str> = symbols
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["User", "Color", "Shape", "area", "main"]);
    let user = &symbols[0];
    assert_eq!(user["kind"], json!(5), "class");
    let members: Vec<(&str, u64)> = user["children"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["name"].as_str().unwrap(), c["kind"].as_u64().unwrap()))
        .collect();
    assert_eq!(
        members,
        [("name", 8), ("age", 8), ("constructor", 9), ("greet", 6)]
    );
    assert_eq!(symbols[1]["children"][0]["name"], json!("Red"));
    assert_eq!(
        symbols[3]["detail"],
        json!("function area(s: Shape, c: Color): f64")
    );
    client.shutdown();
}

#[test]
fn definition_of_locals_items_members_and_imports() {
    let (mut client, app) = open_app();
    let here = app.as_str().to_string();
    // Local: `total` in `console.log(total + i)` → `const total`.
    let (l, c) = pos_of(APP, "total =", 0);
    assert_eq!(
        definition(&mut client, &app, "total + i", 0),
        (here.clone(), l, c)
    );
    // Loop variable.
    let (l, c) = pos_of(APP, "i = 0", 0);
    assert_eq!(
        definition(&mut client, &app, "i++", 0),
        (here.clone(), l, c)
    );
    // Type name → class.
    let (l, c) = pos_of(APP, "User {", 0);
    assert_eq!(
        definition(&mut client, &app, "User(\"a\")", 0),
        (here.clone(), l, c)
    );
    // `this.name` → field.
    let (l, c) = pos_of(APP, "name: string;", 0);
    assert_eq!(
        definition(&mut client, &app, "this.name;", 5),
        (here.clone(), l, c)
    );
    // `u.greet()` → method, via the local's declared type.
    let (l, c) = pos_of(APP, "greet(): string", 0);
    assert_eq!(
        definition(&mut client, &app, "u.greet", 2),
        (here.clone(), l, c)
    );
    // Enum member.
    let (l, c) = pos_of(APP, "Green = 5", 0);
    assert_eq!(
        definition(&mut client, &app, "Color.Green ?", 6),
        (here.clone(), l, c)
    );
    // A field of a narrowed union member → the field in the object type.
    let (l, c) = pos_of(APP, "r: f64", 0);
    assert_eq!(
        definition(&mut client, &app, "s.r * s.r", 2),
        (here.clone(), l, c)
    );
    // Aliased import → the function in the other file.
    let util = uri("nav_util.velt").as_str().to_string();
    assert_eq!(
        definition(&mut client, &app, "twice(2)", 0),
        (util.clone(), 0, 16)
    );
    assert_eq!(definition(&mut client, &app, "helper as", 0), (util, 0, 16));
    // Nothing to find on a keyword.
    let (line, col) = pos_of(APP, "switch (s", 0);
    let none = client.request("textDocument/definition", at(&app, line, col));
    assert_eq!(none, Value::Null);
    client.shutdown();
}

pub(super) fn hover_text(
    client: &mut Client,
    doc: &Url,
    text: &str,
    needle: &str,
    delta: usize,
) -> String {
    let (line, col) = pos_of(text, needle, delta);
    let hover = client.request("textDocument/hover", at(doc, line, col));
    let value = hover["contents"]["value"]
        .as_str()
        .unwrap_or_else(|| panic!("no hover at `{needle}`"));
    value
        .trim_start_matches("```velt\n")
        .trim_end_matches("\n```")
        .to_string()
}

#[test]
fn hover_shows_signatures() {
    let (mut client, app) = open_app();
    let h = |c: &mut Client, needle, delta| hover_text(c, &app, APP, needle, delta);
    assert_eq!(
        h(&mut client, "twice(2)", 0),
        "function helper(x: i64): i64"
    );
    assert_eq!(
        h(&mut client, "area(", 0),
        "function area(s: Shape, c: Color): f64"
    );
    assert_eq!(h(&mut client, "User(\"a\")", 0), "class User");
    assert_eq!(h(&mut client, "this.age", 5), "(field) User.age: i64");
    assert_eq!(
        h(&mut client, "u.greet", 2),
        "(method) User.greet(): string"
    );
    assert_eq!(h(&mut client, "Green ?", 0), "Color.Green = 5");
    assert_eq!(h(&mut client, "s: Shape", 0), "(parameter) s: Shape");
    assert_eq!(
        h(&mut client, "Color {", 0),
        "enum Color { Red, Green = 5 }"
    );
    client.shutdown();
}

#[test]
fn hover_uses_sema_types_when_the_program_checks() {
    let mut client = Client::start();
    let doc = uri("typed.velt");
    let text = "function add(a: i64, b: i64): i64 {\n  return a + b;\n}\n\nfunction main() {\n  const sum = add(1, 2);\n  const half = 0.5;\n  console.log(sum, half);\n}\n";
    client.open(&doc, text);
    assert_eq!(client.diagnostics(&doc)["diagnostics"], json!([]));
    assert_eq!(
        hover_text(&mut client, &doc, text, "sum, half", 0),
        "const sum: i64"
    );
    assert_eq!(
        hover_text(&mut client, &doc, text, "half)", 0),
        "const half: f64"
    );
    // Not a name: the type of the innermost expression.
    assert_eq!(hover_text(&mut client, &doc, text, "+ b", 0), "i64");
    client.shutdown();
}

/// An element of a large array of numbers, which the parser packs into one node (#2421), hovers
/// with its type as an element of a small one does.
#[test]
fn hover_shows_the_type_of_an_element_of_a_packed_array() {
    let mut client = Client::start();
    let doc = uri("table.velt");
    let big: Vec<String> = (100..120).map(|i| i.to_string()).collect();
    let text = format!(
        "const BIG: u8[] = [{}];\nconst SMALL: u8[] = [7, 8];\n\nfunction main() {{\n  const total = BIG[0] + SMALL[0];\n  console.log(total);\n}}\n",
        big.join(", ")
    );
    client.open(&doc, &text);
    assert_eq!(client.diagnostics(&doc)["diagnostics"], json!([]));
    assert_eq!(hover_text(&mut client, &doc, &text, "113", 0), "u8");
    assert_eq!(hover_text(&mut client, &doc, &text, "8]", 0), "u8");
    assert_eq!(
        hover_text(&mut client, &doc, &text, "total)", 0),
        "const total: u8"
    );
    client.shutdown();
}

/// A host function's call hovers as its declaration and goes to it.
#[test]
fn host_functions_hover_and_go_to_their_declaration() {
    let mut client = Client::start();
    let doc = uri("host.velt");
    let text = "declare host(\"env\") function now(scale: f64): f64;\n\nfunction main() {\n  console.log(now(2));\n}\n";
    client.open(&doc, text);
    assert_eq!(client.diagnostics(&doc)["diagnostics"], json!([]));
    assert_eq!(
        hover_text(&mut client, &doc, text, "now(2)", 0),
        "declare host(\"env\") function now(scale: f64): f64"
    );
    let (line, col) = pos_of(text, "now(2)", 0);
    let loc = client.request("textDocument/definition", at(&doc, line, col));
    assert_eq!(loc["range"]["start"]["line"], 0, "{loc}");
    client.shutdown();
}

#[test]
fn abstract_classes_hover_and_complete() {
    let mut client = Client::start();
    let doc = uri("shapes.velt");
    let text = "abstract class Shape {\n  abstract area(): f64;\n}\n\nclass Square extends Shape {\n  area(): f64 {\n    return 4;\n  }\n}\n\nfunction main() {\n  const s: Shape = new Square();\n  console.log(s.area());\n  \n}\n";
    client.open(&doc, text);
    assert_eq!(client.diagnostics(&doc)["diagnostics"], json!([]));
    assert_eq!(
        hover_text(&mut client, &doc, text, "Shape = new", 0),
        "abstract class Shape"
    );
    assert_eq!(
        hover_text(&mut client, &doc, text, "Square extends", 0),
        "class Square"
    );
    let (line, col) = pos_of(text, "  \n}\n", 2);
    let items = labels(&client.request("textDocument/completion", at(&doc, line, col)));
    assert!(items.contains(&"abstract".to_string()), "{items:?}");
    client.shutdown();
}

fn labels(result: &Value) -> Vec<String> {
    result
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["label"].as_str().unwrap().to_string())
        .collect()
}

const DECORATED: &str = r#"export declare decorator function name(key: string): FieldDecorator;

function plain() {}

class C {
  @name("id") id: i64 = 1;
  @
  other: i64 = 2;
}

function main() {}
"#;

#[test]
fn a_decorator_hovers_as_its_declaration_and_completes_after_the_at() {
    let mut client = Client::start();
    let doc = uri("decorated.velt");
    client.open(&doc, DECORATED);
    assert_eq!(
        hover_text(&mut client, &doc, DECORATED, "name(\"id", 0),
        "declare decorator function name(key: string): FieldDecorator"
    );
    let (line, col) = pos_of(DECORATED, "@\n", 1);
    let items = labels(&client.request("textDocument/completion", at(&doc, line, col)));
    assert_eq!(items, ["name"], "only decorators are offered after `@`");
    client.shutdown();
}

#[test]
fn completion_offers_scope_items_and_keywords() {
    let (mut client, app) = open_app();
    let (line, col) = pos_of(APP, "console.log(total", 0);
    let items = labels(&client.request("textDocument/completion", at(&app, line, col)));
    for expected in [
        "total", "u", "i", "twice", "User", "Shape", "area", "main", "while", "i64", "console",
    ] {
        assert!(
            items.contains(&expected.to_string()),
            "missing `{expected}` in {items:?}"
        );
    }
    assert!(
        !items.contains(&"r".to_string()),
        "match binding out of scope"
    );
    assert!(
        !items.contains(&"helper".to_string()),
        "imported under an alias"
    );
    client.shutdown();
}

/// The line being typed is the last one, after statements of the program's top level (#7198).
#[test]
fn completion_on_the_last_line_of_a_script() {
    let mut client = Client::start();
    let mut complete = |name: &str, text: &str| {
        let doc = uri(name);
        client.open(&doc, text);
        client.diagnostics(&doc);
        let (line, col) = text
            .lines()
            .fold((0, 0), |(n, _), l| (n + 1, l.len() as u32));
        labels(&client.request("textDocument/completion", at(&doc, line - 1, col)))
    };
    let class = "class User {\n  name = \"\";\n  age = 1;\n}\nconst u = new User();\n";
    for (i, last) in [
        "u.",
        "u.age = 2;\nu.",
        "console.log(u);\nu.",
        "console.log(u);\nconst n = u.",
        "console.log(u);\n\n  u?.",
    ]
    .into_iter()
    .enumerate()
    {
        let items = complete(&format!("last_{i}.velt"), &format!("{class}{last}"));
        assert_eq!(items, ["name", "age"], "after {last:?}");
    }
    let names = complete("last_name.velt", &format!("{class}console.log(1);\nu"));
    assert!(names.contains(&"u".to_string()), "{names:?}");
    client.shutdown();
}

#[test]
fn completion_after_a_dot_lists_members() {
    let mut client = Client::start();
    let doc = uri("members.velt");
    // `this.` and `u.` are incomplete statements, as while typing.
    let text = "class User {\n  name: string;\n  greet(): string {\n    this.\n  }\n}\n\nenum Color { Red, Green }\n\nfunction main() {\n  let u = new User();\n  u.\n  Color.\n}\n";
    client.open(&doc, text);
    client.diagnostics(&doc);
    let complete = |client: &mut Client, needle: &str| {
        let (line, col) = pos_of(text, needle, needle.len());
        labels(&client.request("textDocument/completion", at(&doc, line, col)))
    };
    assert_eq!(complete(&mut client, "this."), ["name", "greet"]);
    assert_eq!(complete(&mut client, "u."), ["name", "greet"]);
    assert_eq!(complete(&mut client, "Color."), ["Red", "Green"]);
    client.shutdown();
}

/// "▶ Run" and "Debug" sit above `main`, with the document as the commands' argument, for a
/// client that asks for them (the VS Code extension, which has the commands); a module without
/// `main` gets none.
#[test]
fn code_lenses_run_and_debug_main() {
    let mut client = Client::start_with(json!({
        "capabilities": {},
        "initializationOptions": { "runLenses": true },
    }));
    assert!(client.init["capabilities"]["codeLensProvider"].is_object());
    let app = uri("nav_app.velt");
    client.open(&uri("nav_util.velt"), UTIL);
    client.open(&app, APP);
    let params = json!({ "textDocument": { "uri": app } });
    let lenses = client.request("textDocument/codeLens", params);
    let main_line = APP
        .lines()
        .position(|l| l.starts_with("function main"))
        .unwrap();
    let got: Vec<(String, String, u64)> = lenses
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            assert_eq!(l["command"]["arguments"], json!([app]));
            (
                l["command"]["title"].as_str().unwrap().to_string(),
                l["command"]["command"].as_str().unwrap().to_string(),
                l["range"]["start"]["line"].as_u64().unwrap(),
            )
        })
        .collect();
    let line = main_line as u64;
    assert_eq!(
        got,
        [
            ("▶ Run".into(), "velt.runFile".into(), line),
            ("Debug".into(), "velt.debugFile".into(), line)
        ]
    );
    let util = uri("nav_util.velt");
    let none = client.request(
        "textDocument/codeLens",
        json!({ "textDocument": { "uri": util } }),
    );
    assert_eq!(none, json!([]));
    client.shutdown();
}

/// In a test file, each test `velt test` would run gets "▶ Run test" and "Debug test" with its
/// name; a `test_*` function it skips (not exported, or with parameters) gets none.
#[test]
fn code_lenses_run_and_debug_tests() {
    let mut client = Client::start_with(json!({
        "capabilities": {},
        "initializationOptions": { "runLenses": true },
    }));
    const TESTS: &str = "export function test_add() {\n  assert(1 + 1 == 2);\n}\n\n\
                         function test_hidden() {}\n\n\
                         export function test_with(n: number) {}\n";
    let file = uri("math.test.velt");
    client.open(&file, TESTS);
    let lenses = client.request(
        "textDocument/codeLens",
        json!({ "textDocument": { "uri": file } }),
    );
    let got: Vec<(String, String, Value, u64)> = lenses
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            (
                l["command"]["title"].as_str().unwrap().to_string(),
                l["command"]["command"].as_str().unwrap().to_string(),
                l["command"]["arguments"].clone(),
                l["range"]["start"]["line"].as_u64().unwrap(),
            )
        })
        .collect();
    let args = json!([file, "test_add"]);
    assert_eq!(
        got,
        [
            ("▶ Run test".into(), "velt.runTest".into(), args.clone(), 0),
            ("Debug test".into(), "velt.debugTest".into(), args, 0)
        ]
    );
    client.shutdown();
}

/// Other clients (Neovim, Helix, Zed) don't have the lenses' commands, so they get none.
#[test]
fn plain_clients_get_no_code_lenses() {
    let (mut client, app) = open_app();
    assert!(client.init["capabilities"]["codeLensProvider"].is_null());
    let r = client.request_raw(
        "textDocument/codeLens",
        json!({ "textDocument": { "uri": app } }),
    );
    assert!(r.response_result.is_err());
    client.shutdown();
}

/// A script that declares its own `main` (#1567): the function holding its top-level statements
/// (`SCRIPT_MAIN`) is in neither the outline nor the workspace symbols; the declared `main` is.
#[test]
fn script_with_its_own_main_lists_main_once() {
    let mut client = Client::start();
    let app = uri("script_main.velt");
    client.open(
        &app,
        "function main(): void {\n  console.log(1);\n}\n\nmain();\n",
    );
    client.diagnostics(&app);
    let symbols = client.request(
        "textDocument/documentSymbol",
        json!({ "textDocument": { "uri": app } }),
    );
    let names: Vec<&str> = symbols
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["main"]);
    let found = client.request("workspace/symbol", json!({ "query": "main" }));
    let names: Vec<&str> = found
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert!(!names.contains(&velt_syntax::SCRIPT_MAIN), "{names:?}");
    assert!(names.contains(&"main"), "{names:?}");
    client.shutdown();
}

const DECORATED_DECLARE: &str = r#"export declare decorator function mark(): FunctionDecorator;

@mark()
export declare function marked(n: i64): i64;

function main() {
  marked(1);
}
"#;

/// The outline's detail comes from the syntax tree (`signature::item`), not sema's hover:
/// a decorated `declare function` keeps its decorators there too.
#[test]
fn a_decorated_declare_function_keeps_its_decorators_in_the_outline() {
    let mut client = Client::start();
    let doc = uri("decorated_declare.velt");
    client.open(&doc, DECORATED_DECLARE);
    let symbols = client.request(
        "textDocument/documentSymbol",
        json!({ "textDocument": { "uri": doc } }),
    );
    let marked = symbols
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "marked")
        .expect("`marked` in the outline");
    assert_eq!(
        marked["detail"],
        json!("@mark()\ndeclare function marked(n: i64): i64")
    );
    client.shutdown();
}
