//! Inferred effects in the editor: `throws` and mutation inlay hints on declarations, and the
//! `mutating` semantic token modifier on calls.

use serde_json::json;

use super::client::{pos_of, uri, Client};

const APP: &str = r#"class NotFound extends Error {
  constructor(message: string) {
    super(message);
  }
}

class Cart {
  items: string[];
  constructor() {
    this.items = [];
  }
  add(item: string /* ) */) {
    this.items.push(item);
  }
  count(): usize {
    return this.items.length as usize;
  }
  addChecked(item: string) {
    if (item == "") {
      throw new NotFound(item);
    }
    this.items.push(item);
  }
  addOrFail(item: string): usize throws NotFound {
    if (item == "") {
      throw new NotFound(item);
    }
    this.items.push(item);
    return 1;
  }
  addCounted(item: string): usize {
    this.items.push(item);
    return this.items.length as usize;
  }
}

function fill(cart: Cart, n: i64) {
  cart.add("x");
  console.log(n);
}

function find(id: string): string {
  if (id == "") {
    throw new NotFound(id);
  }
  return id;
}

function declared(id: string): string throws NotFound {
  return find(id);
}

function main() {
  const lookup = (id: string) => find(id);
  const same = (id: string) => id;
  const c = new Cart();
  fill(c, 1);
  console.log(c.count());
  try {
    lookup(same("a"));
    declared("b");
  } catch (e) {
    console.log(e.message);
  }
}
"#;

#[test]
fn inlay_hints_show_inferred_throws_and_mutation() {
    let mut client = Client::start_with_std();
    let doc = uri("effects_hints.velt");
    client.open(&doc, APP);
    assert_eq!(client.diagnostics(&doc)["diagnostics"], json!([]));
    let params = json!({
        "textDocument": { "uri": doc },
        "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 100, "character": 0 } },
    });
    let result = client.request("textDocument/inlayHint", params);
    let hints: Vec<(u64, u64, String)> = result
        .as_array()
        .unwrap()
        .iter()
        .map(|h| {
            let p = &h["position"];
            let label = h["label"].as_str().unwrap().to_string();
            (
                p["line"].as_u64().unwrap(),
                p["character"].as_u64().unwrap(),
                label,
            )
        })
        .collect();
    let at = |needle: &str, delta: usize| {
        let (line, col) = pos_of(APP, needle, delta);
        (line as u64, col as u64)
    };
    // Every effect hint, in order: nothing on `count` (reads), `declared` (written `throws`),
    // `main`, `same` (throws nothing), or `n` (a number).
    let effect = |h: &&(u64, u64, String)| {
        h.2.starts_with("throws") || h.2.starts_with("modifies") || h.2 == "modified"
    };
    let mut effects: Vec<(u64, u64, String)> = hints.iter().filter(effect).cloned().collect();
    // By position only, keeping the server's order of hints at the same place.
    effects.sort_by_key(|h| (h.0, h.1));
    let hint = |needle: &str, delta: usize, label: &str| {
        let (line, col) = at(needle, delta);
        (line, col, label.to_string())
    };
    assert_eq!(
        effects,
        [
            hint("/* ) */) {", 8, "modifies this"),
            hint("addChecked(item: string)", 24, "throws NotFound"),
            hint("addChecked(item: string)", 24, "modifies this"),
            hint("usize throws NotFound {", 21, "modifies this"),
            hint("addCounted(item: string): usize", 31, "modifies this"),
            hint("cart: Cart", 0, "modified"),
            hint(
                "): string {
  if",
                9,
                "throws NotFound"
            ),
            hint("(id: string) => find", 12, "throws NotFound"),
        ]
    );
    client.shutdown();
}

/// The hint of a function is what its body throws for certain, though a value of any function type may
/// throw: none where it throws nothing, or takes what is thrown itself. So is what a hover says.
#[test]
fn a_function_shows_what_its_body_throws() {
    let text = "class Jammed extends Error {}
function find(id: string): string {
  if (id == \"\") throw new Jammed();
  return id;
}
const through = (id: string) => find(id);
const itself = (n: number) => {
  if (n > 1) throw new RangeError(\"n\");
  return n;
};
const nothing = (id: string) => id;
const caught = (id: string) => {
  try {
    return find(id);
  } catch (e) {
    return e.message;
  }
};
const mapped = [\"a\"].map((id) => find(id));
const calls = (f: () => number) => f();
const calling = () => through(\"a\");
function noted(id: string): string throws Jammed {
  return find(id);
}
function* pages(): Generator<string> {
  yield \"a\";
}
function given(f: () => number): number {
  return f();
}
console.log(through(\"a\"), itself(1), nothing(\"a\"), caught(\"\"), mapped, calls(() => 1), calling(), noted(\"a\"), pages(), given(() => 1));
";
    let mut client = Client::start_with_std();
    let doc = uri("effects_arrows.velt");
    client.open(&doc, text);
    assert_eq!(client.diagnostics(&doc)["diagnostics"], json!([]));
    let params = json!({
        "textDocument": { "uri": doc },
        "range": { "start": { "line": 5, "character": 0 }, "end": { "line": 100, "character": 0 } },
    });
    let result = client.request("textDocument/inlayHint", params);
    // (After the last line stands what the program's own `main` throws.)
    let last = text.lines().count() as u64 - 1;
    let mut throws: Vec<(u64, &str)> = (result.as_array().unwrap().iter())
        .map(|h| {
            let line = h["position"]["line"].as_u64().unwrap();
            (line, h["label"].as_str().unwrap())
        })
        .filter(|(line, label)| *line < last && label.starts_with("throws"))
        .collect();
    throws.sort_unstable();
    assert_eq!(
        throws,
        [
            (5, "throws Jammed"),
            (6, "throws RangeError"),
            (20, "throws Jammed"),
        ]
    );
    let shown = [
        (
            "find(id)",
            "function find(id: string): string throws Jammed",
        ),
        (
            "noted(\"a\")",
            "function noted(id: string): string throws Jammed",
        ),
        ("pages(), given", "function pages(): Generator<string>"),
        ("given(() => 1)", "function given(f: () => f64): f64"),
        (
            "through(\"a\"), itself",
            "const through: (id: string) => string",
        ),
        ("nothing(\"a\")", "const nothing: (id: string) => string"),
    ];
    for (needle, detail) in shown {
        let (line, col) = pos_of(text, needle, 0);
        let at = |col: u32| {
            json!({
                "textDocument": { "uri": doc },
                "position": { "line": line, "character": col },
            })
        };
        let hover = client.request("textDocument/hover", at(col));
        let value = hover["contents"]["value"].as_str().unwrap();
        assert_eq!(value, format!("```velt\n{detail}\n```"));
        let paren = needle.find('(').unwrap() as u32 + 1;
        let help = client.request("textDocument/signatureHelp", at(col + paren));
        let label = help["signatures"][0]["label"].as_str().unwrap();
        let throws = detail.contains("throws");
        assert_eq!(label.contains("throws"), throws, "{label}");
    }
    client.shutdown();
}

#[test]
fn calls_that_modify_are_marked_mutating() {
    let mut client = Client::start_with_std();
    let doc = uri("effects_tokens.velt");
    client.open(&doc, APP);
    client.diagnostics(&doc);
    let legend = &client.init["capabilities"]["semanticTokensProvider"]["legend"];
    let mods: Vec<String> = serde_json::from_value(legend["tokenModifiers"].clone()).unwrap();
    let bit = 1 << mods.iter().position(|m| m == "mutating").expect("legend");
    let result = client.request(
        "textDocument/semanticTokens/full",
        json!({ "textDocument": { "uri": doc } }),
    );
    let data: Vec<u32> = serde_json::from_value(result["data"].clone()).unwrap();
    let (mut line, mut col) = (0, 0);
    let mutating: Vec<(u32, u32)> = data
        .chunks(5)
        .filter_map(|t| {
            line += t[0];
            col = if t[0] == 0 { col + t[1] } else { t[1] };
            (t[4] & bit != 0).then_some((line, col))
        })
        .collect();
    let expected = [pos_of(APP, "add(\"x\")", 0), pos_of(APP, "fill(c, 1)", 0)];
    assert_eq!(mutating, expected);
    client.shutdown();
}

#[test]
fn hints_land_after_the_real_parameter_list() {
    // A function type in a type parameter's bound has its own parentheses (sema rejects the
    // bound, but the method is still analyzed).
    let text = "class Bag {
  items: string[];
  constructor() {
    this.items = [];
  }
  addWith<F extends (x: i64) => void>(item: string, f: F) {
    this.items.push(item);
  }
}
";
    let mut client = Client::start();
    let doc = uri("effects_generic.velt");
    client.open(&doc, text);
    client.diagnostics(&doc);
    let params = json!({
        "textDocument": { "uri": doc },
        "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 100, "character": 0 } },
    });
    let result = client.request("textDocument/inlayHint", params);
    let (line, col) = pos_of(text, "f: F)", 5);
    let found = result.as_array().unwrap().iter().any(|h| {
        h["label"] == json!("modifies this")
            && h["position"] == json!({ "line": line, "character": col })
    });
    assert!(found, "{result}");
    client.shutdown();
}
