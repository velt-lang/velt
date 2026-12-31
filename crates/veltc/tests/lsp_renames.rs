//! A rename in the editor leaves the program as it was: the same marks and the same output.

use std::path::Path;
use std::process::Command;

use serde_json::{json, Value};

mod lsp_support;

use lsp_support::{applied, position, url, Server};

const LIB: &str = "function measure(): number { return 1; }
export { measure as size };
export default function plain(): string { return \"plain\"; }
export function pick(of: string): string;
export function pick(of: number): number;
export function pick(of: string | number): string | number { return of; }
export type Pair = { left: number; right: number };
export class Box { constructor(public width: number) {} twice(): number { return this.width * 2; } }
";

const MAIN: &str = "import plain from \"./lib\";
import { size, pick, Box as Crate, type Pair } from \"./lib\";
import { size as size2 } from \"./lib\";
import * as lib from \"./lib\";
const base = 10;
function sum({ left, right }: Pair): number { return left + right; }
function main() {
  const width = base + size();
  const box = { width, height: 2 };
  const { height } = box;
  let total = 0;
  for (const [at, item] of [[1, 2], [3, 4]]) { total += at * item; }
  const add = (total: number) => total + width;
  console.log(box, height, total, add(total), JSON.stringify({ total }));
  console.log(sum({ left: 1, right: width }), pick(\"a\"), pick(3), plain());
  console.log(new Crate(width).twice(), lib.pick(4), lib. /* it */ size(), lib
    // and there
    .size(), size2());
}
main();
";

/// What stands at each of these is renamed, and to this.
const RENAMES: &[(&str, &str)] = &[
    ("plain from", "simple"),
    ("size, pick", "extent"),
    ("size()", "extent"),
    ("size2()", "extent"),
    ("pick(\"a", "choose"),
    ("Crate,", "Chest"),
    ("Crate(width)", "Chest"),
    ("Pair }", "Two"),
    ("base = 10", "ground"),
    ("left, right }", "first"),
    ("left + right", "first"),
    ("width = base", "wide"),
    ("width, height: 2", "wide"),
    ("height } = box", "tall"),
    ("total = 0", "whole"),
    ("total }", "whole"),
    ("total: number", "whole"),
    ("item]", "thing"),
    ("sum({ left: 1", "plus"),
    ("add(total)", "more"),
];

/// What the program in `dir` prints, and what `velt check` says of it, without where.
fn run(dir: &Path) -> (String, String) {
    let velt = |command: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_velt"))
            .args([command, "main.velt"])
            .current_dir(dir)
            .env("VELT_BUILD_CACHE", dir.join("cache"))
            .output()
            .expect("run velt");
        let said = String::from_utf8_lossy(&out.stderr).to_string();
        assert!(out.status.success(), "{command}: {said}");
        (String::from_utf8_lossy(&out.stdout).to_string(), said)
    };
    (velt("run").0, velt("check").1)
}

#[test]
fn a_renamed_program_is_the_same_program() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let write = |lib: &str, main: &str| {
        std::fs::write(tmp.path().join("lib.velt"), lib).expect("lib");
        std::fs::write(tmp.path().join("main.velt"), main).expect("main");
    };
    write(LIB, MAIN);
    let before = run(tmp.path());
    assert!(before.0.contains("plain"), "{before:?}");
    let uri = |name: &str| url(&tmp.path().join(name));
    let (lib, main) = (uri("lib.velt"), uri("main.velt"));
    let mut server = Server::start(tmp.path());
    server.request(1, "initialize", json!({ "capabilities": {} }));
    server.notify("initialized", json!({}));
    let doc = json!({ "uri": main, "languageId": "velt", "version": 1, "text": MAIN });
    server.notify("textDocument/didOpen", json!({ "textDocument": doc }));
    let mut texts = vec![];
    for (i, (needle, new)) in RENAMES.iter().enumerate() {
        let at = MAIN.find(needle).expect(needle);
        let params = json!({
            "textDocument": { "uri": main },
            "position": position(MAIN, at),
            "newName": new,
        });
        let answer = server.request(10 + i as i64, "textDocument/rename", params);
        let changes = &answer["result"]["changes"];
        assert!(changes.is_object(), "`{needle}`: {answer:#}");
        let edited = (applied(LIB, &changes[&lib]), applied(MAIN, &changes[&main]));
        assert_ne!(edited.1, MAIN, "`{needle}`");
        texts.push((needle, edited));
    }
    server.request(2, "shutdown", Value::Null);
    server.notify("exit", Value::Null);
    for (needle, (lib, main)) in texts {
        write(&lib, &main);
        assert_eq!(run(tmp.path()), before, "`{needle}`:\n{lib}\n{main}");
    }
}

/// What the server says to the rename of what stands at `needle` in `src`: the text then, or why not.
fn renamed(src: &str, needle: &str, new: &str) -> Result<String, String> {
    let tmp = tempfile::tempdir().expect("temp dir");
    std::fs::write(tmp.path().join("main.velt"), src).expect("main");
    renamed_in(tmp.path(), src, needle, new)
}

/// [`renamed`] of the program `dir` holds, whose `main.velt` is `src`.
fn renamed_in(dir: &Path, src: &str, needle: &str, new: &str) -> Result<String, String> {
    let main = url(&dir.join("main.velt"));
    let mut server = Server::start(dir);
    server.request(1, "initialize", json!({ "capabilities": {} }));
    server.notify("initialized", json!({}));
    let doc = json!({ "uri": main, "languageId": "velt", "version": 1, "text": src });
    server.notify("textDocument/didOpen", json!({ "textDocument": doc }));
    let params = json!({
        "textDocument": { "uri": main },
        "position": position(src, src.find(needle).expect(needle)),
        "newName": new,
    });
    let answer = server.request(2, "textDocument/rename", params);
    server.request(3, "shutdown", Value::Null);
    server.notify("exit", Value::Null);
    match answer["error"]["message"].as_str() {
        Some(why) => Err(why.to_string()),
        None => Ok(applied(src, &answer["result"]["changes"][&main])),
    }
}

/// `src` is a program without an error.
fn is_right(src: &str) {
    let tmp = tempfile::tempdir().expect("temp dir");
    std::fs::write(tmp.path().join("main.velt"), src).expect("main");
    run(tmp.path());
}

/// The constant in a computed key, and a class held as a value, by itself or in a
/// shorthand, and a constant whose type is asked for: a local of that name would hide it.
#[test]
fn a_name_that_would_hide_a_value_is_refused() {
    let rows = [
        ("const two = \"k\";\n", "console.log({ [two]: 1 });", "two"),
        (
            "class A { tag = 1; }\n",
            "const c: new () => A = A; console.log(new c().tag);",
            "A",
        ),
        (
            "const two = 2;\n",
            "const c: typeof two = two; console.log(c);",
            "two",
        ),
        (
            "class A { tag = 1; }\n",
            "const o: { A: new () => A } = { A }; console.log(new o.A().tag);",
            "A",
        ),
    ];
    for (declared, row, new) in rows {
        let src = format!(
            "{declared}function main() {{ const one = 1; {row} console.log(one); }}\nmain();\n"
        );
        is_right(&src);
        let said = renamed(&src, "one = 1", new);
        assert!(
            said.as_ref().is_err_and(|why| why.contains("main.velt:2")),
            "{said:?}"
        );
        let after = src.replace("one", "three");
        assert_eq!(renamed(&src, "one = 1", "three"), Ok(after));
    }
}

/// `K` of `import { KEY as K }` in a computed key and its import change together.
#[test]
fn an_alias_in_a_computed_key_is_not_left_behind() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let write = |name: &str, text: &str| std::fs::write(tmp.path().join(name), text).expect(name);
    let src = "import { KEY as K } from \"./lib\";
function main() { console.log(K, { [K]: 1 }); }
main();
";
    write("lib.velt", "export const KEY = \"slot\";\n");
    write("main.velt", src);
    let before = run(tmp.path());
    let after = renamed_in(tmp.path(), src, "K, {", "Z").expect("rename K");
    assert_eq!(
        after,
        src.replace("as K }", "as Z }")
            .replace("K,", "Z,")
            .replace("[K]", "[Z]")
    );
    write("main.velt", &after);
    assert_eq!(run(tmp.path()), before);
}

/// A class goes along wherever it is named: as a value, as a type, after `new` and `instanceof`.
#[test]
fn a_class_is_renamed_as_a_value_and_as_a_type() {
    let src = "class A { tag = 1; }
class C extends A {}
function pick(a: A): boolean { const c: new () => A = A; return a instanceof A && new A().tag == new c().tag && new C() instanceof A; }
function main() { console.log(pick(new A())); }
export { A };
main();
";
    is_right(src);
    let named = |text: &str| {
        let word = |at: usize| {
            text[at..]
                .chars()
                .next()
                .is_some_and(|c| c.is_alphanumeric())
        };
        (text.match_indices('A').map(|(i, _)| i))
            .filter(|&i| !word(i + 1) && !text[..i].ends_with(|c: char| c.is_alphanumeric()))
            .collect::<Vec<_>>()
    };
    let mut after = src.to_string();
    named(src)
        .into_iter()
        .for_each(|i| after.replace_range(i..i + 1, "D"));
    for needle in ["A { tag", "A().tag", "A }"] {
        let said = renamed(src, needle, "D");
        assert_eq!(said.as_ref(), Ok(&after), "from `{needle}`");
    }
    is_right(&after);
}

/// A computed key, a folded index and a type bound can lose their written uses.
#[test]
fn names_in_computed_keys_and_type_arguments() {
    let src = r#"const KEY = Symbol("n");
interface Has { [KEY](): number; }
class Value implements Has { [KEY](): number { return 1; } }
function first() { const key = "a"; const o = { [key]: 1 }; return o[key]; }
function second() { const key = "b"; const o = { [key]: 2 }; return o[key]; }
const v: Has = new Value(); console.log(v[KEY](), KEY in v, first(), second());
enum Name { First = "first" }
const o: any = { first: (n: number) => n * 2 };
console.log(o[Name.First](4));
function pick(x: string): string { return x; }
function f<T extends Parameters<typeof pick>[0]>(x: T): ReturnType<typeof pick> { return pick(x); }
console.log(f("ok"));"#;
    let tmp = tempfile::tempdir().expect("temp dir");
    let write = |text: &str| std::fs::write(tmp.path().join("main.velt"), text).expect("main");
    write(src);
    let before = run(tmp.path());
    for (needle, want) in [
        ("KEY]()", src.replace("KEY", "slot")),
        ("key]: 1", src.replacen("key", "slot", 3)),
        ("Name {", src.replace("Name", "slot")),
        ("pick(", src.replace("pick", "slot")),
    ] {
        write(src);
        let got = renamed_in(tmp.path(), src, needle, "slot").expect(needle);
        assert_eq!(got, want);
        write(&got);
        assert_eq!(run(tmp.path()), before);
    }
}

#[test]
fn the_constant_a_generator_calls_by_its_own_name() {
    let src = "function run() {
  const named = function* named(n: number): Generator<number> {
    if (n > 0) { yield* named(n - 1); }
    yield n;
  };
  console.log([...named(2)]);
}
run();";
    let after = src.replace("named", "walk");
    is_right(&after);
    for needle in ["named =", "named(n:", "named(n -", "named(2)"] {
        assert_eq!(
            renamed(src, needle, "walk").as_deref(),
            Ok(after.as_str()),
            "from {needle}"
        );
    }
}

/// A name used by the program and by the standard library, in one file.
fn changes_only(src: &str, at: &str, new: &str, expected: &str) {
    let tmp = tempfile::tempdir().expect("temp dir");
    let write = |text: &str| std::fs::write(tmp.path().join("main.velt"), text).expect("main");
    write(src);
    let before = run(tmp.path());
    let after = renamed_in(tmp.path(), src, at, new).expect(at);
    assert_eq!(after, expected);
    write(&after);
    assert_eq!(run(tmp.path()), before);
}

#[test]
fn global_class_beside_a_class_of_the_same_name() {
    let src = r#"class Error { message = "mine"; }
const e = new globalThis.Error("global");
const own: Error = new Error();
console.log(own.message, e.message, e instanceof globalThis.Error);"#;
    let after = src
        .replace("Error", "Problem")
        .replace("globalThis.Problem", "globalThis.Error");
    changes_only(src, "Error {", "Problem", &after);
    assert!(renamed(src, "Error(\"global", "Problem").is_err());
}

#[test]
fn global_constructor_beside_a_type_of_the_same_name() {
    let src = r#"type Map = { n: number };
const own: Map = { n: 1 };
const m = new Map<string, number>();
m.set("x", own.n);
console.log(m.get("x"), m instanceof Map);"#;
    changes_only(src, "Map = {", "Entry", &src.replacen("Map", "Entry", 2));
    assert!(renamed(src, "Map<string", "Entry").is_err());
}

#[test]
fn global_constructor_hidden_by_an_any_still_needs_its_name() {
    // When the argument is Map, new Map constructs the hidden class.
    // Renaming both occurrences to other would give a TypeError (#4041).
    let src = r#"function f(Map: any) { return new Map([["k", 5]]).size; }
console.log(f(Map));"#;
    assert!(renamed(src, "Map: any", "other").is_err());
}

#[test]
fn global_keys_of_a_for_in_loop_do_not_use_the_local_object() {
    let src = r#"function f() {
    const Object = { name: "own" };
    for (const k in { x: 1 }) console.log(k, Object.name);
}
f();"#;
    changes_only(src, "Object =", "other", &src.replace("Object", "other"));
}

#[test]
fn global_symbol_key_beside_a_local_symbol() {
    let src = r#"class Bag { [Symbol.iterator]() { return [1][Symbol.iterator](); } }
function f() {
    const Symbol = "local";
    class Letters { [globalThis.Symbol.iterator]() { return ["x"][globalThis.Symbol.iterator](); } }
    console.log(Symbol, [...new Letters()], [...new Bag()]);
}
f();"#;
    let after = src
        .replace("const Symbol", "const label")
        .replace("log(Symbol", "log(label");
    changes_only(src, "Symbol =", "label", &after);
}
