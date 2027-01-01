//! `velt build --js` through the `velt` binary: a page's first file and what it imports as
//! JavaScript modules, run by Node (where there is one), the list and the names of the files, and
//! what may not reach a page.

use std::path::Path;
use std::process::{Command, Output};

mod no_window;
mod test_dir;

use test_dir::TestDir;

const PACKAGE: &str = "import type { Package } from \"velt/package\";
export const pkg: Package = {
  name: \"shop\",
  version: \"0.1.0\",
  dependencies: { ui: { path: \"./ui\" } },
  jsx: { importSource: \"ui\" },
  define: { __MODE__: '\"page\"' },
  imports: {
    \"#clock\": { browser: \"./src/clock.browser.ts\", default: \"./src/clock.velt\" },
  },
};
";

/// A runtime for TSX with a file of its own for a page, which no program could compile.
const RUNTIME: &str = "export interface Node { text: string }
export namespace JSX {
  export type Element = Node;
  export interface IntrinsicElements { [name: string]: any }
}
export function jsx(tag: any, props: any, key?: any): Node { return make(tag, props); }
export function jsxs(tag: any, props: any, key?: any): Node { return make(tag, props); }
export const Fragment: string = \"\";
";

const PAGE: &str = "import { List } from \"./list\";
import { now } from \"#clock\";
declare const document: any;
const out = <main><List items={[\"a\", \"b\"]} />{now()}</main>;
console.log(out.text, typeof document, __MODE__);
";

const LIST: &str = "import type { Item } from \"./api/books\";
import type { Node } from \"ui\";
import { shout } from \"./text\";
export function List(props: { items: Item[] }): Node {
  return <ul>{props.items.map((i) => <li key={i}>{shout(i)}</li>)}</ul>;
}
";

fn write(dir: &Path, rel: &str, text: &str) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn shop() -> TestDir {
    let made = TestDir::new();
    let dir = made.path();
    write(dir, "package.velt", PACKAGE);
    write(
        dir,
        "ui/package.velt",
        "import type { Package } from \"velt/package\";
export const pkg: Package = {
  name: \"ui\",
  version: \"0.1.0\",
  imports: { \"#rt\": { browser: \"./src/rt.browser.ts\", default: \"./src/rt.velt\" } },
};
",
    );
    let exports =
        "export { jsx, jsxs, Fragment } from \"#rt\";\nexport type { Node, JSX } from \"#rt\";\n";
    write(dir, "ui/src/lib.velt", exports);
    write(dir, "ui/src/jsx-runtime.velt", exports);
    let server = "function make(tag: any, props: any): Node { return { text: \"server\" }; }\n";
    write(dir, "ui/src/rt.velt", &format!("{RUNTIME}{server}"));
    let page = "function make(tag: any, props: any): Node {
  const all = [props.children].flat(9).map((c: any) => c?.text ?? c).join(\"\");
  return typeof tag === \"function\" ? tag(props) : { text: `<${tag}>${all}</${tag}>` };
}
const unused = class { n = 10n; };
";
    write(dir, "ui/src/rt.browser.ts", &format!("{RUNTIME}{page}"));
    write(dir, "src/page.tsx", PAGE);
    write(dir, "src/list.tsx", LIST);
    write(
        dir,
        "src/text.ts",
        "export function shout(s: string): string { return s.toUpperCase() + \"!\"; }\n",
    );
    write(
        dir,
        "src/api/books.velt",
        "import { readFileSync } from \"velt/fs\";
export type Item = string;
const SECRET = \"s3cret\";
export function books(): string { return SECRET + readFileSync(\"x\"); }
",
    );
    let clock = |text: &str| format!("export function now(): string {{ return \"{text}\"; }}\n");
    write(dir, "src/clock.velt", &clock("server time"));
    write(dir, "src/clock.browser.ts", &clock("page time"));
    made
}

fn build(dir: &Path) -> Output {
    no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--js", "src/page.tsx", "-o", "dist"])
        .current_dir(dir)
        .output()
        .unwrap()
}

/// The list a build that succeeds wrote.
#[track_caller]
fn built(dir: &Path) -> serde_json::Value {
    let o = build(dir);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let text = std::fs::read_to_string(dir.join("dist/js.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

/// What a build that fails says; it writes nothing.
#[track_caller]
fn refused(dir: &Path) -> String {
    let o = build(dir);
    let stderr = String::from_utf8_lossy(&o.stderr).replace('\\', "/");
    assert_eq!(o.status.code(), Some(1), "{stderr}");
    assert!(!dir.join("dist").exists());
    stderr
}

/// What the page's first file prints in Node; `None` without Node 22 or newer.
fn printed(dir: &Path, list: &serde_json::Value) -> Option<String> {
    let version = Command::new("node").arg("--version").output().ok()?;
    let version = String::from_utf8_lossy(&version.stdout).into_owned();
    let major = version.trim_start_matches('v').split('.').next()?;
    if major.parse::<u32>().ok()? < 22 {
        eprintln!("skipped: Node {version} is older than 22");
        return None;
    }
    write(dir, "dist/package.json", "{ \"type\": \"module\" }");
    let entry = dir.join("dist").join(list["entry"].as_str().unwrap());
    let o = Command::new("node").arg(entry).output().unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    Some(String::from_utf8_lossy(&o.stdout).into_owned())
}

fn names(dir: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(dir.join("dist")).unwrap();
    let mut names: Vec<String> = entries
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_page_gets_its_own_halves_and_nothing_of_the_server() {
    let made = shop();
    let dir = made.path();
    let list = built(dir);
    let sources: Vec<&String> = list["files"].as_object().unwrap().keys().collect();
    assert_eq!(
        sources,
        [
            "src/clock.browser.ts",
            "src/list.tsx",
            "src/page.tsx",
            "src/text.ts",
            "ui/jsx-runtime",
            "ui/rt.browser",
        ]
    );
    // The maps hold the sources: a server is told which files they are.
    let maps: Vec<String> = (names(dir).into_iter())
        .filter(|n| n.ends_with(".map"))
        .collect();
    assert_eq!((maps.len(), &list["maps"]), (6, &serde_json::json!(maps)));
    if let Some(out) = printed(dir, &list) {
        assert_eq!(
            out,
            "<main><ul><li>A!</li><li>B!</li></ul>page time</main> undefined page\n"
        );
    }
    for name in names(dir) {
        let text = std::fs::read_to_string(dir.join("dist").join(&name)).unwrap();
        assert!(
            !text.contains("s3cret") && !text.contains("server time"),
            "{name}"
        );
    }
}

#[test]
fn a_name_changes_with_what_a_file_says_or_reaches() {
    let made = shop();
    let dir = made.path();
    let before = built(dir);
    assert_eq!(built(dir), before);
    let text = "export function shout(s: string): string { return s + \"?\"; }\n";
    write(dir, "src/text.ts", text);
    let after = built(dir);
    for (source, changes) in [
        ("src/text.ts", true),
        ("src/list.tsx", true),
        ("src/page.tsx", true),
        ("src/clock.browser.ts", false),
        ("ui/rt.browser", false),
    ] {
        let name = |list: &serde_json::Value| list["files"][source].clone();
        assert_eq!(name(&before) != name(&after), changes, "{source}");
    }
    // Six modules, a map each and the list: the old ones are gone.
    assert_eq!(names(dir).len(), 13, "{:?}", names(dir));
}

/// Two files with one text that import others of the same names, and two that trade their texts.
#[test]
fn a_name_never_stands_for_two_texts() {
    let made = shop();
    let dir = made.path();
    let index = "import { v as x } from \"./x\";
import { v as y } from \"./y\";
export const both: string = x + y;
";
    let set = |file: &str, text: &str| {
        let text = format!("export const v: string = \"{text}\";\n");
        write(dir, &format!("src/{file}.ts"), &text);
    };
    for (file, text) in [("a/x", "P"), ("a/y", "Q"), ("b/x", "Q"), ("b/y", "P")] {
        set(file, text);
        write(dir, &format!("src/{}/index.ts", &file[..1]), index);
    }
    let page = "import { both as a } from \"./a/index\";
import { both as b } from \"./b/index\";
console.log(a, b);
";
    write(dir, "src/page.tsx", page);
    let before = built(dir);
    if let Some(out) = printed(dir, &before) {
        assert_eq!(out, "PQ QP\n");
    }
    set("a/x", "Q");
    set("a/y", "P");
    let after = built(dir);
    assert_ne!(
        before["files"]["src/a/index.ts"],
        after["files"]["src/a/index.ts"]
    );
    assert_ne!(before["entry"], after["entry"]);
}

#[test]
fn modules_in_a_circle_and_ones_loaded_later() {
    let made = shop();
    let dir = made.path();
    write(
        dir,
        "src/page.tsx",
        "import { a } from \"./a\";
const later = await import(\"./later\");
console.log(a(3), later.name);
",
    );
    write(
        dir,
        "src/a.ts",
        "import { b } from \"./b\";
export function a(n: number): string { return n === 0 ? \"\" : \"a\" + b(n - 1); }
",
    );
    write(
        dir,
        "src/b.ts",
        "import { a } from \"./a\";
export function b(n: number): string { return n === 0 ? \"\" : \"b\" + a(n - 1); }
",
    );
    write(
        dir,
        "src/later.ts",
        "export const name: string = \"later\";\n",
    );
    let list = built(dir);
    if let Some(out) = printed(dir, &list) {
        assert_eq!(out, "aba later\n");
    }
}

#[test]
fn std_is_refused_with_the_way_there() {
    let made = shop();
    let dir = made.path();
    let text = LIST.replace("import type { Item }", "import { books, type Item }");
    write(
        dir,
        "src/list.tsx",
        &text.replace("{shout(i)}", "{shout(i + books())}"),
    );
    let said = refused(dir);
    assert!(
        said.contains("src/api/books.velt:1:30: error: `velt/fs` is Velt's standard library, which a page hasn't"),
        "{said}"
    );
    assert!(
        said.contains("in the page by src/page.tsx -> src/list.tsx -> src/api/books.velt"),
        "{said}"
    );
    // By `import()` too, each once and at its place.
    write(dir, "src/list.tsx", LIST);
    let clock = "export const now = () => import(\"./late\");\n";
    write(dir, "src/clock.browser.ts", clock);
    write(dir, "src/late.ts", "export * from \"./api/books\";\n");
    write(
        dir,
        "src/page.tsx",
        &PAGE.replace("declare", "import \"./late\";\ndeclare"),
    );
    let said = refused(dir);
    assert_eq!(said.matches("error:").count(), 1, "{said}");
    write(dir, "src/late.ts", "export const a: string = \"\";\n");
    let clock = "export const now = () => import(\"velt/fs\");\n";
    write(dir, "src/clock.browser.ts", clock);
    assert!(refused(dir).contains("src/clock.browser.ts:1:33: error: `velt/fs`"));
}

#[test]
fn a_file_for_another_build_is_refused() {
    let made = shop();
    let dir = made.path();
    write(dir, "src/page.tsx", &PAGE.replace("#clock", "./clock"));
    let said = refused(dir);
    assert!(
        said.contains("src/page.tsx:2:21: error: `src/clock.velt` is the `default` file of `#clock`: it is no part of a page"),
        "{said}"
    );
}

#[test]
fn a_name_the_page_s_file_lacks_is_an_error() {
    let made = shop();
    let dir = made.path();
    write(
        dir,
        "src/clock.browser.ts",
        "export const other: number = 1;\n",
    );
    let said = refused(dir);
    assert!(
        said.contains(
            "src/page.tsx:2:10: error: `src/clock.browser.ts` has no `now` that a page can import"
        ),
        "{said}"
    );
    // By `export *` it has it.
    write(
        dir,
        "src/clock.browser.ts",
        "export * from \"./clock.now\";\n",
    );
    let now = "export function now(): string { return \"star\"; }\n";
    write(dir, "src/clock.now.ts", now);
    built(dir);
}

#[test]
fn a_page_doesn_t_begin_with_another_build_s_file() {
    let made = shop();
    let dir = made.path();
    let o = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--js", "src/clock.velt", "-o", "dist"])
        .current_dir(dir)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(
        said.contains("`src/clock.velt` is the `default` file of `#clock`"),
        "{said}"
    );
}

/// A runtime that has templates gets shapes, and only what is called is imported.
#[test]
fn a_runtime_with_templates_gets_shapes() {
    let made = shop();
    let dir = made.path();
    write(
        dir,
        "ui/src/rt.browser.ts",
        "export const template = (spec: any, kinds: any) => ({ spec, kinds, still: { text: spec[0] } });
export const block = (t: any, values: any[]) => ({ text: `<${t.spec[0]} ${t.kinds}>${values.map((v) => v.text ?? v.map?.((x: any) => x.text) ?? v)}` });
export const child = (c: any, props: any) => c(props);
export const spread = (v: any) => v;
export const model = 0, style = 0, attributes = 0;
",
    );
    write(dir, "ui/src/jsx-runtime.velt", "export * from \"#rt\";\n");
    let list = built(dir);
    if let Some(out) = printed(dir, &list) {
        assert_eq!(
            out,
            "<main 0,0><ul 0><li 0>A!,<li 0>B!,page time undefined page\n"
        );
    }
    let page = list["entry"].as_str().unwrap();
    let text = std::fs::read_to_string(dir.join("dist").join(page)).unwrap();
    assert!(
        text.starts_with("import { block as _block, child as _child, template as _template } from"),
        "{text}"
    );
}

#[test]
fn a_shared_file_must_mean_the_same_in_both() {
    let made = shop();
    let dir = made.path();
    let text = "export function shout(s: string): string { const n: i32 = 7; return s + n / 2; }\n";
    write(dir, "src/text.ts", text);
    let said = refused(dir);
    assert!(said.contains("ts-compat(velt-number-type)"), "{said}");
    // And a type error in it is one.
    let text = "export function shout(s: string): string { return s.length; }\n";
    write(dir, "src/text.ts", text);
    assert!(refused(dir).contains("src/text.ts:1:51: error:"));
    // So is a `.velt` file that only the page's own files import: `7 / 2` is 3 in it.
    write(
        dir,
        "src/text.ts",
        "export function shout(s: string): string { return s; }\n",
    );
    let clock = "import { half } from \"./half\";
export function now(): string { return \"\" + half(); }
";
    write(dir, "src/clock.browser.ts", clock);
    let half = "export function half(): i32 { const a: i32 = 7; return a / 2; }\n";
    write(dir, "src/half.velt", half);
    let said = refused(dir);
    assert!(said.contains("src/half.velt:1:25: error"), "{said}");
    // The page's own files are not looked at so.
    write(
        dir,
        "src/text.ts",
        "export function shout(s: string): string { return s; }\n",
    );
    let clock = "export function now(): string { const n: i32 = 1; return \"\" + n; }\n";
    write(dir, "src/clock.browser.ts", clock);
    built(dir);
}

#[test]
fn tsx_needs_a_runtime_a_page_has() {
    let made = shop();
    let dir = made.path();
    write(
        dir,
        "package.velt",
        &PACKAGE.replace("  jsx: { importSource: \"ui\" },\n", ""),
    );
    let said = refused(dir);
    assert!(
        said.contains("error: the TSX here has no runtime for a page"),
        "{said}"
    );
}

#[test]
fn a_runtime_that_is_not_found_is_one_error() {
    let made = shop();
    let dir = made.path();
    let source =
        |s: &str| PACKAGE.replace("importSource: \"ui\"", &format!("importSource: \"{s}\""));
    write(dir, "package.velt", &source("nope"));
    let said = refused(dir);
    assert!(said.contains("`nope/jsx-runtime`"), "{said}");
    assert!(!said.contains("has no runtime for a page"), "{said}");
    // Std's own is one that a page hasn't, also when it is asked for.
    write(dir, "package.velt", &source("velt/jsx"));
    let said = refused(dir);
    assert!(said.contains("has no runtime for a page"), "{said}");
}

#[test]
fn a_style_or_data_is_no_module() {
    let made = shop();
    let dir = made.path();
    write(dir, "src/page.css", "p { color: red }\n");
    for (file, note) in [
        ("./page.css", "link the style in the page's HTML"),
        ("./data.json", "`fetch` it"),
        ("./logo.svg", "the address that the server gives it"),
    ] {
        write(dir, "src/page.tsx", &format!("import \"{file}\";\n{PAGE}"));
        let said = refused(dir);
        let message = format!("`{file}` is no module: a page's script imports modules only");
        assert!(said.contains(&message) && said.contains(note), "{said}");
        assert!(!said.contains("tried `"), "{said}");
    }
}

#[test]
fn what_is_said_of_a_program_is_refused() {
    let made = shop();
    let dir = made.path();
    for (args, message) in [
        (
            vec!["src/page.tsx", "--target", "wasm32-wasip1"],
            "`--target` says how a program is compiled",
        ),
        (
            vec!["src/page.tsx", "--backend", "llvm"],
            "`--backend` says how a program is compiled",
        ),
        (vec![], "`velt build --js` needs the page's first file"),
    ] {
        let o = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["build", "--js"])
            .args(&args)
            .current_dir(dir)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&o.stderr);
        assert!(
            !o.status.success() && said.contains(message),
            "{args:?}: {said}"
        );
    }
}

/// `--release` writes what a page ships: no comments, no white space that nothing needs, every
/// text as it was, and it runs as the other form does.
#[test]
fn a_release_build_is_small_and_runs_the_same() {
    let made = shop();
    let dir = made.path();
    let text = "// Shouting.
/** `s`, louder. */
export function shout(s: string): string {
  const marks: string = \"!  //  !\"; /* two blanks and a comment's sign stay in the text */
  return s.toUpperCase() + marks.replace(/  \\/\\/  /, \"\");
}
";
    write(dir, "src/text.ts", text);
    let plain = built(dir);
    let printed_plain = printed(dir, &plain);
    let size = |dir: &Path| -> u64 {
        let files = names(dir).into_iter().filter(|n| n.ends_with(".js"));
        files
            .map(|n| std::fs::metadata(dir.join("dist").join(n)).unwrap().len())
            .sum()
    };
    let plain_size = size(dir);
    std::fs::remove_dir_all(dir.join("dist")).unwrap();
    let o = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(["build", "--js", "--release", "src/page.tsx", "-o", "dist"])
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let list = std::fs::read_to_string(dir.join("dist/js.json")).unwrap();
    let list: serde_json::Value = serde_json::from_str(&list).unwrap();
    assert!(
        size(dir) * 10 < plain_size * 8,
        "{} of {plain_size}",
        size(dir)
    );
    let file = list["files"]["src/text.ts"].as_str().unwrap();
    let written = std::fs::read_to_string(dir.join("dist").join(file)).unwrap();
    let (code, map) = written
        .split_once("\n//# sourceMappingURL=")
        .expect("a map");
    assert_eq!(
        code,
        "export function shout(s){const marks=\"!  //  !\";return s.toUpperCase()+marks.replace(/  \\/\\/  /,\"\");}"
    );
    let map = std::fs::read_to_string(dir.join("dist").join(map.trim())).unwrap();
    let map: serde_json::Value = serde_json::from_str(&map).unwrap();
    assert_eq!(map["sourcesContent"][0].as_str(), Some(text));
    if let Some(out) = printed(dir, &list) {
        assert_eq!(Some(&out), printed_plain.as_ref());
        assert_eq!(
            out,
            "<main><ul><li>A!!</li><li>B!!</li></ul>page time</main> undefined page\n"
        );
    }
}

/// A runtime with some of what shapes need and not all got `jsx` calls and no word; it is told
/// which are missing.
#[test]
fn a_runtime_with_half_of_the_shapes_is_told_what_it_lacks() {
    let made = shop();
    let dir = made.path();
    write(
        dir,
        "ui/src/rt.browser.ts",
        "export const template = (spec: any, kinds: any) => ({ spec, kinds });
export const block = (t: any, values: any[]) => ({ text: \"\" });
export const child = (c: any, props: any) => c(props);
export const spread = (v: any) => v;
export const jsx = (t: any, p: any) => ({ text: \"\" }), jsxs = jsx, Fragment = \"\";
",
    );
    write(dir, "ui/src/jsx-runtime.velt", "export * from \"#rt\";\n");
    let said = refused(dir);
    assert!(
        said.contains(
            "error: this runtime gives a page `template`, `block`, `child`, `spread` but not \
             `model`, `style`, `attributes`"
        ),
        "{said}"
    );
    assert!(said.contains("ui/src/jsx-runtime.velt:1:1"), "{said}");
    // One that has a `style` or a `child` of its own and nothing else of them is no such runtime.
    let own = format!(
        "{RUNTIME}function make(tag: any, props: any): Node {{ return {{ text: \"page\" }}; }}\n"
    );
    write(dir, "ui/src/rt.browser.ts", &own);
    write(
        dir,
        "ui/src/jsx-runtime.velt",
        "export { jsx, jsxs, Fragment } from \"#rt\";\nexport type { Node, JSX } from \"#rt\";\n\
         export const style: number = 1, child: number = 2;\n",
    );
    built(dir);
}

/// What only JavaScript has is read in a page's own file: a class as a value, also one returned,
/// and `new` of an expression.
#[test]
fn a_page_s_own_file_may_have_classes_as_values() {
    let made = shop();
    let dir = made.path();
    let page = format!(
        "{PAGE}class Props {{ a = 1; }}
function part(v: any, at: number): any {{
  return new (v.c as any).part(v, at);
}}
function props() {{
  return class extends Props {{
    b = 2;
  }};
}}
const K = props();
const made = part({{ c: {{ part: class {{ constructor(public v: any, public at: number) {{}} }} }} }}, 3);
console.log(new K().a, new K().b, made.at);
"
    );
    write(dir, "src/page.tsx", &page);
    let list = built(dir);
    if let Some(out) = printed(dir, &list) {
        assert!(out.ends_with("undefined page\n1 2 3\n"), "{out}");
    }
}
