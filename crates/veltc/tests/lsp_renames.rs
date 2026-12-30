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

/// `K` of `import { KEY as K }` in a computed key, which its rename from another use can't follow.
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
    run(tmp.path());
    let said = renamed_in(tmp.path(), src, "K, {", "Z");
    match said {
        Err(why) => assert!(why.contains("main.velt:2"), "{why}"),
        Ok(after) => {
            assert_eq!(
                after,
                src.replace("K)", "Z)")
                    .replace("K,", "Z,")
                    .replace("[K]", "[Z]")
            );
            write("main.velt", &after);
            run(tmp.path());
        }
    }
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

/// A member of a workspace whose package has not been looked at imports the name: the rename in the other
/// member, the only file that is open, would leave it behind.
#[test]
fn a_member_that_is_not_open_keeps_the_name() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let write = |file: &str, text: &str| {
        let path = tmp.path().join(file);
        std::fs::create_dir_all(path.parent().expect("a directory")).expect("directory");
        std::fs::write(path, text).expect(file);
    };
    let package = |name: &str, more: &str| {
        format!("import type {{ Package }} from \"velt/package\";\nexport const pkg: Package = {{ name: \"{name}\", version: \"0.1.0\"{more} }};\n")
    };
    write(
        "velt.workspace.velt",
        "import type { Workspace } from \"velt/package\";\nexport const workspace: Workspace = { members: [\"core\", \"app\"] };\n",
    );
    let core = "export function alpha(): number { return 1; }\nexport function beta(): number { return 2; }\n";
    write("core/package.velt", &package("core", ""));
    write("core/src/lib.velt", core);
    write(
        "app/package.velt",
        &package("app", ", dependencies: { core: \"workspace\" }"),
    );
    write(
        "app/src/main.velt",
        "import { alpha } from \"core\";\nconsole.log(alpha());\n",
    );
    let lib = url(&tmp.path().join("core/src/lib.velt"));
    for folder in [json!({}), json!({ "rootUri": url(tmp.path()) })] {
        let mut server = Server::start(tmp.path());
        let mut init = json!({ "capabilities": {} });
        if let Some(root) = folder.get("rootUri") {
            init["rootUri"] = root.clone();
        }
        server.request(1, "initialize", init);
        server.notify("initialized", json!({}));
        let doc = json!({ "uri": lib, "languageId": "velt", "version": 1, "text": core });
        server.notify("textDocument/didOpen", json!({ "textDocument": doc }));
        let mut rename = |id: i64, needle: &str| {
            let at = core.find(needle).expect(needle);
            server.request(
                id,
                "textDocument/rename",
                json!({ "textDocument": { "uri": lib }, "position": position(core, at), "newName": "gamma" }),
            )
        };
        let refused = rename(2, "alpha");
        let said = refused["error"]["message"].as_str().unwrap_or_default();
        let main = Path::new("app").join("src").join("main.velt");
        assert!(
            said.contains(&*main.to_string_lossy()),
            "{folder}: {refused:#}"
        );
        let given = rename(3, "beta");
        assert!(given["result"]["changes"][&lib].is_array(), "{given:#}");
        server.request(4, "shutdown", Value::Null);
        server.notify("exit", Value::Null);
    }
}
