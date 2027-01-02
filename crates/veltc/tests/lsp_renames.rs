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

/// A member of a workspace whose package has not been looked at imports the name: the rename in the other
/// member, the only file that is open, is made in it too.
#[test]
fn a_member_that_is_not_open_is_changed_too() {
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
        let given = rename(2, "alpha");
        let changes = given["result"]["changes"].as_object();
        let main = url(&tmp.path().join("app/src/main.velt"));
        let uses = changes.and_then(|c| c.get(&main)?.as_array());
        assert_eq!(uses.map(Vec::len), Some(2), "{folder}: {given:#}");
        assert_eq!(changes.map(|c| c.len()), Some(2), "{folder}: {given:#}");
        let given = rename(3, "beta");
        assert!(given["result"]["changes"][&lib].is_array(), "{given:#}");
        server.request(4, "shutdown", Value::Null);
        server.notify("exit", Value::Null);
    }
}

/// The rename of `alpha` in `lib` of `dir`, the only file that is open, by the editor that has `folder` open.
fn alone(dir: &Path, folder: &str, lib: &str) -> Value {
    beside(dir, folder, lib, &[])
}

/// As [`alone`], with the files `open` open too.
fn beside(dir: &Path, folder: &str, lib: &str, open: &[&str]) -> Value {
    let text = std::fs::read_to_string(dir.join(lib)).expect(lib);
    let lib = url(&dir.join(lib));
    let mut server = Server::start(dir);
    let init = json!({ "capabilities": {}, "rootUri": url(&dir.join(folder)) });
    server.request(1, "initialize", init);
    server.notify("initialized", json!({}));
    let doc = json!({ "uri": lib, "languageId": "velt", "version": 1, "text": text });
    server.notify("textDocument/didOpen", json!({ "textDocument": doc }));
    for name in open {
        let text = std::fs::read_to_string(dir.join(name)).expect(name);
        let uri = url(&dir.join(name));
        let doc = json!({ "uri": uri, "languageId": "velt", "version": 1, "text": text });
        server.notify("textDocument/didOpen", json!({ "textDocument": doc }));
    }
    let at = position(&text, text.find("alpha").expect("alpha"));
    let params = json!({ "textDocument": { "uri": lib }, "position": at, "newName": "renamed" });
    let answer = server.request(2, "textDocument/rename", params);
    server.request(3, "shutdown", Value::Null);
    server.notify("exit", Value::Null);
    answer
}

/// A file that a link leads to, or to a folder it is in, has other names, and an importer may be in a
/// folder that hides: the name stays.
#[cfg(unix)]
#[test]
fn a_link_or_a_hidden_importer_keeps_the_name() {
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir().expect("temp dir");
    let dir = |name: &str| {
        let dir = tmp.path().join(name);
        std::fs::create_dir_all(&dir).expect("directory");
        dir
    };
    let import = |spec: &str| format!("import {{ alpha }} from \"{spec}\";\nconsole.log(alpha);\n");
    let write = |path: &Path, text: &str| std::fs::write(path, text).expect("a file");
    let lib = "export const alpha = 1;\n";
    let cases = [
        ("file", "lib.velt", "`alias.velt`"),
        ("ws", "linked/lib.velt", "`linked`"),
        ("index", "src/index.velt", "`other`"),
        ("built", "lib.velt", "`target/use.velt`"),
    ];
    let file = dir("file");
    write(&file.join("lib.velt"), lib);
    let alias = file.join("alias.velt");
    symlink("lib.velt", &alias).expect("a link");
    write(&file.join("use.velt"), &import("./alias"));
    let real = dir("real");
    write(&real.join("lib.velt"), lib);
    write(&real.join("use.velt"), &import("./lib"));
    symlink("../real", dir("ws").join("linked")).expect("a link");
    let index = dir("index");
    write(&dir("index/src").join("index.velt"), lib);
    symlink("src", index.join("other")).expect("a link");
    write(&index.join("use.velt"), &import("./other"));
    write(&dir("built").join("lib.velt"), lib);
    write(&dir("built/target").join("use.velt"), &import("../lib"));
    for (folder, lib, why) in cases {
        let answer = alone(tmp.path(), folder, &format!("{folder}/{lib}"));
        let said = answer["error"]["message"].as_str().unwrap_or_default();
        assert!(said.contains(why), "{folder}: {answer:#}");
    }
    std::fs::remove_file(alias).expect("the link");
    // One in a folder that hides, and one in a package that depends on this one by its path.
    let package = |name: &str, more: &str| {
        format!("import type {{ Package }} from \"velt/package\";\nexport const pkg: Package = {{ name: \"{name}\", version: \"0.1.0\"{more} }};\n")
    };
    let core = dir("core");
    write(&core.join("package.velt"), &package("core", ""));
    write(&dir("core/src").join("lib.velt"), lib);
    write(
        &dir("core/.example").join("use.velt"),
        &import("../src/lib"),
    );
    let on_core = package("shown", ", dependencies: { core: { path: \"..\" } }");
    write(&dir("core/shown").join("package.velt"), &on_core);
    write(&dir("core/shown/src").join("main.velt"), &import("core"));
    let answer = alone(tmp.path(), "core", "core/src/lib.velt");
    for (user, spec) in [
        (".example/use.velt", "../src/lib"),
        ("shown/src/main.velt", "core"),
    ] {
        let changes = &answer["result"]["changes"][url(&core.join(user))];
        let after = applied(&import(spec), changes);
        assert_eq!(
            after,
            import(spec).replace("alpha", "renamed"),
            "{answer:#}"
        );
    }
    write(&file.join("use.velt"), &import("./other"));
    let answer = alone(tmp.path(), "file", "file/lib.velt");
    assert!(answer["result"]["changes"].is_object(), "{answer:#}");
}

/// Another project beside the workspace's folder imports the name from a package in it: known because a file
/// of it is open, or because a link leads there. It isn't changed, and the rename says so.
#[cfg(unix)]
#[test]
fn a_file_outside_the_folders_is_not_changed() {
    use std::os::unix::fs::symlink;
    let write = |path: std::path::PathBuf, text: &str| {
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("directory");
        std::fs::write(path, text).expect("a file");
    };
    let package = |name: &str, more: &str| {
        format!("import type {{ Package }} from \"velt/package\";\nexport const pkg: Package = {{ name: \"{name}\", version: \"0.1.0\"{more} }};\n")
    };
    let user = "import { alpha } from \"core\";\nconsole.log(alpha);\n";
    let made = |link: Option<&str>| {
        let tmp = tempfile::tempdir().expect("temp dir");
        let at = |name: &str| tmp.path().join(name);
        write(at("ws/core/package.velt"), &package("core", ""));
        write(at("ws/core/src/lib.velt"), "export const alpha = 1;\n");
        for (name, core) in [("ext", "../ws/core"), ("ws/app", "../core")] {
            let depends = format!(", dependencies: {{ core: {{ path: \"{core}\" }} }}");
            let name_of = name.rsplit('/').next().expect("a name");
            write(at(name).join("package.velt"), &package(name_of, &depends));
            write(at(name).join("src/main.velt"), user);
        }
        if let Some(link) = link {
            let link = at("ws").join(link);
            std::fs::create_dir_all(link.parent().expect("a folder")).expect("directory");
            symlink("../../ext", link).expect("a link");
        }
        tmp
    };
    let lib = "ws/core/src/lib.velt";
    let open: &[&str] = &["ext/src/main.velt"];
    for (link, open) in [
        (None, open),
        (Some("vendor/ext"), &[]),
        (Some("node_modules/ext"), &[]),
    ] {
        let tmp = made(link);
        let answer = beside(tmp.path(), "ws", lib, open);
        let said = answer["error"]["message"].as_str().unwrap_or_default();
        assert!(said.contains("ext/src/main.velt"), "{link:?}: {answer}");
    }
    // Without it, the package of the workspace that imports the name is changed.
    let tmp = made(None);
    let answer = alone(tmp.path(), "ws", lib);
    let changes = answer["result"]["changes"].as_object();
    assert_eq!(changes.map(|c| c.len()), Some(2), "{answer}");
}

/// A file that hands the name on is changed as well, so it has to be in the folder, and written by the user.
#[test]
fn a_relay_that_is_not_the_users_keeps_the_name() {
    for relay in [
        "target",
        "Target",
        "node_modules/x",
        "NODE_MODULES/x",
        "../ext/src",
        "src",
    ] {
        let tmp = tempfile::tempdir().expect("temp dir");
        let write = |name: &str, text: &str| {
            let path = tmp.path().join("ws").join(name);
            std::fs::create_dir_all(path.parent().expect("a folder")).expect("directory");
            std::fs::write(path, text).expect("a file");
        };
        let up = match relay {
            "../ext/src" => "../../ws/lib",
            "node_modules/x" | "NODE_MODULES/x" => "../../lib",
            _ => "../lib",
        };
        write("lib.velt", "export const alpha = 1;\n");
        write(
            &format!("{relay}/relay.velt"),
            &format!("export {{ alpha as b }} from \"{up}\";\n"),
        );
        let user = format!("import {{ alpha }} from \"./lib\";\nimport {{ b }} from \"./{relay}/relay\";\nconsole.log(alpha, b);\n");
        write("a.velt", &user);
        // From where it is declared, and from the program that has them all.
        for from in ["ws/lib.velt", "ws/a.velt"] {
            let answer = alone(tmp.path(), "ws", from);
            let said = answer["error"]["message"].as_str().unwrap_or_default();
            let changes = answer["result"]["changes"].as_object();
            match relay {
                "src" => assert_eq!(changes.map(|c| c.len()), Some(3), "{answer}"),
                _ => assert!(said.contains("relay.velt"), "{relay}, {from}: {answer}"),
            }
        }
    }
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

/// `src` with every `«x»` renamed to `new`, from each of them, and it prints what it did.
fn each_is_renamed(src: &str, new: &str) {
    let before = src.replace(['«', '»'], "");
    let mut after = String::new();
    let mut at = vec![];
    let mut len = 0;
    for part in src.split('«') {
        let rest = match part.split_once('»') {
            Some((name, rest)) => {
                at.push(len);
                len += name.len();
                after.push_str(new);
                rest
            }
            None => part,
        };
        after.push_str(rest);
        len += rest.len();
    }
    is_right(&before);
    is_right(&after);
    for lo in at {
        // The shortest text that is found there first.
        let from = &before[lo..];
        let end = (1..=from.len())
            .find(|&n| from.is_char_boundary(n) && before.find(&from[..n]) == Some(lo));
        let needle = &from[..end.expect("a text of its own")];
        let got = renamed(&before, needle, new);
        assert_eq!(got.as_deref(), Ok(after.as_str()), "from `{needle}`");
    }
}

#[test]
fn a_type_parameter_is_renamed_where_it_can_be_named() {
    each_is_renamed(
        "type T = string;
class Box<«T»> {
  private all: Map<string, «T»> = new Map<string, «T»>();
  constructor(first: «T») { this.all.set(\"first\", first); }
  map<U>(f: (x: «T») => U): Box<U> { return new Box<U>(f(this.first())); }
  other<T>(x: T): T { return x; }
  first(): «T» { return this.all.get(\"first\") as «T»; }
}
const t: T = new Box(1).other(\"a\");
console.log(t, new Box(2).map((x) => x + 1).first());
",
        "Item",
    );
}

/// `new X()` where a constant or a parameter holds the class: a value alone, no type of that name.
#[test]
fn a_variable_that_holds_a_class_is_renamed() {
    each_is_renamed(
        "class A { constructor(public n: number) {} }
const «kept»: new (n: number) => A = A;
function later(held: new (n: number) => A): A { return new held(4); }
console.log(new «kept»(1).n, later(«kept»).n);
",
        "maker",
    );
    each_is_renamed(
        "class A { constructor(public n: number) {} }
function later(«held»: new (n: number) => A): A { return new «held»(4); }
console.log(later(A).n);
",
        "maker",
    );
}

/// Uses the check records nothing for, or another thing: beside a value of an `any`, in the condition on a
/// cast of one, and the rest of one.
#[test]
fn a_use_beside_an_any_is_renamed() {
    each_is_renamed(
        "const held: any = { id: 1 };
function triple(this: any, «n»: number): number { return this.id * 3 + «n»; }
console.log(triple.call(held, 2));
",
        "more",
    );
    each_is_renamed(
        "const held: any = { id: 1 };
const «o» = held.id as number | undefined;
if («o») { console.log(«o»); }
",
        "one",
    );
    each_is_renamed(
        "const held: any = { id: 1, a: 2, b: 3 };
const { id, ...«rest» } = held;
console.log(id, «rest»);
",
        "others",
    );
}
