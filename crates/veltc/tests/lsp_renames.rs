//! A rename in the editor leaves the program as it was: the same marks and the same output.

use std::path::Path;
use std::process::Command;

use serde_json::{json, Value};

mod lsp_support;

use lsp_support::{url, Server};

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

fn position(text: &str, at: usize) -> Value {
    let before = &text[..at];
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    json!({ "line": before.matches('\n').count(), "character": at - start })
}

fn applied(text: &str, edits: &Value) -> String {
    let offset = |p: &Value| {
        let line = p["line"].as_u64().unwrap() as usize;
        let before: usize = text.split_inclusive('\n').take(line).map(str::len).sum();
        before + p["character"].as_u64().unwrap() as usize
    };
    let mut edits: Vec<(usize, usize, String)> = (edits.as_array().into_iter().flatten())
        .map(|e| {
            let range = &e["range"];
            let new = e["newText"].as_str().unwrap().to_string();
            (offset(&range["start"]), offset(&range["end"]), new)
        })
        .collect();
    edits.sort();
    let mut out = text.to_string();
    for (lo, hi, new) in edits.into_iter().rev() {
        out.replace_range(lo..hi, &new);
    }
    out
}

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
