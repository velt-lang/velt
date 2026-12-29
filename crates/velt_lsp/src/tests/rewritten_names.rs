//! The check starts with rewrites of the source (velt_sema `source_rewrites`), some of which make
//! names of their own or put two declarations together. The editor shows the source's.

use lsp_types::Url;
use serde_json::{json, Value};

use super::client::{at, pos_of, uri, Client};
use super::navigation::hover_text;

fn open(name: &str, src: &str) -> (Client, Url) {
    let mut client = Client::start();
    let doc = uri(name);
    client.open(&doc, src);
    let said = client.diagnostics(&doc);
    let errors: Vec<&Value> = (said["diagnostics"].as_array().unwrap().iter())
        .filter(|d| d["severity"] == 1)
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    (client, doc)
}

/// What completion offers at the first `needle` of `src`.
fn offered(client: &mut Client, doc: &Url, src: &str, needle: &str) -> Vec<String> {
    let (line, col) = pos_of(src, needle, 0);
    let list = client.request("textDocument/completion", at(doc, line, col));
    let items = list["items"].as_array().or(list.as_array()).unwrap();
    let label = |i: &Value| i["label"].as_str().unwrap().to_string();
    items.iter().map(label).collect()
}

/// Where the ranges of `list` begin, in order.
fn places<'a>(list: impl Iterator<Item = &'a Value>) -> Vec<(u32, u32)> {
    let of = |r: &Value| {
        let start = &r["range"]["start"];
        let n = |k: &str| start[k].as_u64().unwrap() as u32;
        (n("line"), n("character"))
    };
    let mut out: Vec<_> = list.map(of).collect();
    out.sort_unstable();
    out
}

fn references(client: &mut Client, doc: &Url, (line, col): (u32, u32)) -> Vec<(u32, u32)> {
    let mut params = at(doc, line, col);
    params["context"] = json!({ "includeDeclaration": true });
    let found = client.request("textDocument/references", params);
    places(found.as_array().unwrap().iter())
}

fn renamed(client: &mut Client, doc: &Url, (line, col): (u32, u32)) -> Vec<(u32, u32)> {
    let mut params = at(doc, line, col);
    params["newName"] = json!("renamed");
    let edit = client.request("textDocument/rename", params);
    places(edit["changes"][doc.as_str()].as_array().unwrap().iter())
}

/// A closure may assign its parameter: the check gives the body a variable of that name.
#[test]
fn a_parameter_that_is_assigned_is_one_name() {
    let src = "function main() {
  const f = (count: number) => {
    count = count + 1;
    return count;
  };
  console.log(f(1));
}
";
    let (mut client, doc) = open("assigned.velt", src);
    let names = offered(&mut client, &doc, src, "return count");
    let counts = names.iter().filter(|n| n.contains("count"));
    assert_eq!(counts.collect::<Vec<_>>(), ["count"]);
    let all = [(1, 13), (2, 4), (2, 12), (3, 11)];
    for from in all {
        assert_eq!(references(&mut client, &doc, from), all, "from {from:?}");
        assert_eq!(renamed(&mut client, &doc, from), all, "from {from:?}");
        let to = client.request("textDocument/definition", at(&doc, from.0, from.1));
        assert_eq!(places([&to].into_iter()), [all[0]], "from {from:?}");
    }
    client.shutdown();
}

/// An overloaded function or method is offered and shown by its name, not by those the check gives its
/// signatures.
#[test]
fn an_overloaded_function_is_shown_by_its_name() {
    let src = "function size(of: string): number;
function size(of: number[]): number;
function size(of: string | number[]): number { return of.length; }
class Ruler {
  of(text: string): number;
  of(list: number[]): number;
  of(it: string | number[]): number { return size(\"a\") + it.length; }
}
function main() {
  const ruler = new Ruler();
  console.log(size(\"abc\"), ruler.of([1]));
}
";
    let (mut client, doc) = open("overloaded.velt", src);
    for (at_needle, name) in [("console", "size"), ("of([1])", "of")] {
        let names = offered(&mut client, &doc, src, at_needle);
        let of_it: Vec<_> = names.iter().filter(|n| n.starts_with(name)).collect();
        assert_eq!(of_it, [name], "at `{at_needle}`");
    }
    for (needle, shown) in [
        ("size(\"abc", "function size(of: string): f64"),
        ("of([1])", "(method) Ruler.of(list: f64[]): f64"),
    ] {
        let hover = hover_text(&mut client, &doc, src, needle, 0);
        assert_eq!(hover, shown);
    }
    client.shutdown();
}

/// A pattern at the top of a module: the check reads its parts from a constant of its own.
#[test]
fn a_pattern_at_the_top_of_a_module_gives_its_own_names() {
    let src = "const [first, second] = [1, \"b\"];
function main() {
  console.log(first, second, first);
}
";
    let (mut client, doc) = open("pattern.velt", src);
    let names = offered(&mut client, &doc, src, "console");
    assert!(names.iter().any(|n| n == "first"), "{names:?}");
    let hidden: Vec<_> = names.iter().filter(|n| n.starts_with('<')).collect();
    assert!(hidden.is_empty(), "{hidden:?}");
    let all = [(0, 7), (2, 14), (2, 29)];
    for from in all {
        assert_eq!(references(&mut client, &doc, from), all, "from {from:?}");
        assert_eq!(renamed(&mut client, &doc, from), all, "from {from:?}");
    }
    client.shutdown();
}

/// An interface declared in two parts: each part's members are found where they are written, and
/// the name is one, at both declarations and at each use.
#[test]
fn an_interface_in_two_parts_is_one_name() {
    let src = "interface Box { w: number; }
interface Box { h: number; }
function area(b: Box): number { return b.w * b.h; }
function main() { console.log(area({ w: 2, h: 3 })); }
";
    let (mut client, doc) = open("parts.velt", src);
    let mut to = |needle: &str, delta: usize| {
        let (line, col) = pos_of(src, needle, delta);
        let found = client.request("textDocument/definition", at(&doc, line, col));
        assert!(!found.is_null(), "no definition of `{needle}`");
        places([&found].into_iter())
    };
    assert_eq!(to("b.w", 2), [(0, 16)]);
    assert_eq!(to("b.h", 2), [(1, 16)]);
    assert_eq!(to("b: Box", 3), [(0, 10)]);
    assert_eq!(to("interface Box { h", 10), [(0, 10)]);
    let all = [(0, 10), (1, 10), (2, 17)];
    for from in all {
        assert_eq!(references(&mut client, &doc, from), all, "from {from:?}");
        assert_eq!(renamed(&mut client, &doc, from), all, "from {from:?}");
    }
    client.shutdown();
}

/// Everywhere the word `name` stands in `src`.
fn words(src: &str, name: &str) -> Vec<(u32, u32)> {
    let part = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out = vec![];
    for (l, line) in src.lines().enumerate() {
        for (c, _) in line.match_indices(name) {
            let (before, after) = (&line[..c], &line[c + name.len()..]);
            if !before.ends_with(part) && !after.starts_with(part) {
                out.push((l as u32, c as u32));
            }
        }
    }
    out
}

/// One program per rewrite that touches names, each name in it for one thing. From wherever a name
/// stands its references are all the places it stands, and a rename changes these.
#[test]
fn a_name_is_one_wherever_it_stands() {
    let programs: [(&str, &[&str]); 11] = [
        (
            "type Tree = { kids: Tree[]; size: number };
function total(tree: Tree): number { let sum = tree.size; for (const kid of tree.kids) { sum += total(kid); } return sum; }
function main() { console.log(total({ size: 1, kids: [{ size: 2, kids: [] }] })); }
",
            &["Tree", "total", "tree", "sum", "kid"],
        ),
        (
            "interface Format { (value: number): string; }
const shown: Format = (digit) => `<${digit}>`;
function main() { console.log(shown(3)); }
",
            &["Format", "shown", "digit"],
        ),
        (
            "namespace Tools { export interface Box { width: number; } export interface Pair { one: Box; } }
function area(box: Tools.Box): number { return box.width; }
function main() { const pair: Tools.Pair = { one: { width: 2 } }; console.log(area(pair.one)); }
",
            &["area", "box", "pair"],
        ),
        (
            "class Counter { step: number | null = 1; }
function main() { const counter = new Counter(); counter.step! += 1; counter.step!++; console.log(counter.step); }
",
            &["Counter", "counter"],
        ),
        (
            "function main() { const outer = (start: number) => { const inner = () => start; start = start + 1; return inner() + start; }; console.log(outer(1)); }
",
            &["outer", "start", "inner"],
        ),
        (
            "console.log(\"first\");
let state = 1;
const next = () => state + 1;
state = next();
console.log(state, next());
",
            &["state", "next"],
        ),
        (
            "const start = 1;
const { left, rest: [right = start] } = { left: 1, rest: [2] };
function main() { console.log(right, left, start); }
",
            &["right", "start"],
        ),
        (
            "function main() {
  const [one, two] = [1, \"b\"];
  const [three, ...others] = [3, 4, 5];
  let four = 4; let five = 5;
  [four, five] = [five, four];
  for (const [at, item] of [[1, 2], [3, 4]]) console.log(at, item);
  console.log(one, two, three, others, four, five);
}
",
            &["one", "two", "three", "others", "four", "five", "at", "item"],
        ),
        (
            "const given: { grow?: (n: number) => number } = {};
const { grow = (count: number) => { const more = count + 1; return more; } } = given;
function main() { console.log(grow(1)); }
",
            &["given", "count", "more"],
        ),
        (
            "const same = <T>(item: T): T => item;
function main() { console.log(same(1), same(\"b\")); }
",
            &["same", "item"],
        ),
        (
            "function size(of: string): number;
function size(of: number[], twice: boolean): number;
function size(of: string | number[], twice: boolean = false): number { return twice ? of.length * 2 : of.length; }
function main() { const measure = size; console.log(size(\"abc\"), size([1, 2], true), measure(\"a\")); }
",
            &["size", "measure"],
        ),
    ];
    let mut wrong = String::new();
    for (i, (src, names)) in programs.into_iter().enumerate() {
        let (mut client, doc) = open(&format!("one{i}.velt"), src);
        for name in names {
            let all = words(src, name);
            for &from in &all {
                let found = references(&mut client, &doc, from);
                let edits = renamed(&mut client, &doc, from);
                if found != all || edits != all {
                    wrong += &format!(
                        "{i} `{name}` from {from:?}: found {found:?}, renamed {edits:?}, stands {all:?}\n"
                    );
                }
            }
        }
        client.shutdown();
    }
    assert!(wrong.is_empty(), "{wrong}");
}
