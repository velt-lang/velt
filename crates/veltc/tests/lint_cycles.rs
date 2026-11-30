//! `perf/cycle-capable` (docs/internals/design/cycles.md "The lint"): `velt check --perf`
//! reports each cyclic component of the ownership graph once, at the field or capture of the
//! package that closes it, with no fix-it (a note says how a `weak` back reference breaks it).

use std::path::Path;
use std::process::Output;

use serde_json::Value;

mod no_window;
mod test_dir;

const CODE: &str = "perf/cycle-capable";

fn velt(cwd: &Path, args: &[&str]) -> Output {
    crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .current_dir(cwd)
        .env("VELT_HOME", cwd.join(".velt-home"))
        .output()
        .unwrap()
}

/// The `perf/cycle-capable` diagnostics of `velt check --perf --json` of `src` (`main.velt`).
fn findings(dir: &Path, src: &str) -> Vec<Value> {
    std::fs::write(dir.join("main.velt"), src).unwrap();
    let o = velt(dir, &["check", "--perf", "--json", "main.velt"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let report: Value = serde_json::from_slice(&o.stdout).unwrap();
    (report["diagnostics"].as_array().unwrap().iter())
        .filter(|d| d["code"] == CODE)
        .cloned()
        .collect()
}

/// The source text a finding points at, from its line and column (1-based).
fn at(src: &str, d: &Value) -> String {
    let line = d["location"]["line"].as_u64().unwrap() as usize;
    let col = d["location"]["column"].as_u64().unwrap() as usize;
    let text = src.lines().nth(line - 1).unwrap();
    text[col - 1..].to_string()
}

fn message(d: &Value) -> &str {
    d["message"].as_str().unwrap()
}

fn no_fix(d: &Value) -> bool {
    d["fixes"].as_array().is_none_or(|f| f.is_empty())
}

fn write(dir: &Path, rel: &str, text: &str) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The `perf/cycle-capable` diagnostics of `velt check --perf --json` with `extra` arguments in
/// the package at `dir`.
fn package_findings(dir: &Path, extra: &[&str]) -> Vec<Value> {
    let mut args = vec!["check", "--perf", "--json"];
    args.extend(extra);
    let o = velt(dir, &args);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let report: Value = serde_json::from_slice(&o.stdout).unwrap();
    (report["diagnostics"].as_array().unwrap().iter())
        .filter(|d| d["code"] == CODE)
        .cloned()
        .collect()
}

fn file_of(d: &Value) -> String {
    d["location"]["file"].as_str().unwrap().replace('\\', "/")
}

const TREE: &str = "class TreeNode {
  name: string;
  children: TreeNode[] = [];
  parent: TreeNode | null = null;
  constructor(name: string) {
    this.name = name;
  }
}

function main() {
  const root = new TreeNode(\"root\");
  const kid = new TreeNode(\"kid\");
  kid.parent = root;
  root.children.push(kid);
  console.log(root.children.length);
}
";

#[test]
fn a_tree_is_reported_once_and_with_a_weak_parent_still_at_children() {
    let dir = test_dir::TestDir::new();
    let found = findings(dir.path(), TREE);
    assert_eq!(found.len(), 1, "{found:#?}");
    let d = &found[0];
    assert_eq!(d["severity"], "note");
    assert!(at(TREE, d).starts_with("children:"), "{d}");
    assert_eq!(
        message(d),
        "`TreeNode` can be part of a reference cycle through its field `children`"
    );
    assert!(no_fix(d), "{d}");
    // With `parent` weak, `children` still closes a cycle (a node may be among its own
    // children): reported there all the same.
    let weak = TREE.replace("parent: TreeNode | null", "parent: weak TreeNode | null");
    let found = findings(dir.path(), &weak);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(
        at(&weak, &found[0]).starts_with("children:"),
        "{:#?}",
        found[0]
    );
    assert!(found[0]["fixes"].as_array().is_none_or(|f| f.is_empty()));
}

#[test]
fn closures_lists_subclasses_and_acyclic_types() {
    let dir = test_dir::TestDir::new();
    let src = "class Subject {
  listeners: (() => void)[] = [];
}

function watch(s: Subject): void {
  const f = () => console.log(s.listeners.length);
  s.listeners.push(f);
}

class ListNode {
  value: number = 0;
  prev: ListNode | null = null;
  next: ListNode | null = null;
}

class Shape {}

class Group extends Shape {
  owner: Shape | null = null;
}

class Point {
  x: number = 0;
}

class Line {
  from: Point = new Point();
  to: Point = new Point();
}

class Registry {
  byName: Map<string, Registry> = new Map();
}

function main() {
  const s = new Subject();
  watch(s);
  const a = new ListNode();
  const b = new ListNode();
  a.next = b;
  b.prev = a;
  const g = new Group();
  const h = new Group();
  g.owner = h;
  h.owner = g;
  const l = new Line();
  const r = new Registry();
  r.byName.set(\"self\", new Registry());
  console.log(s.listeners.length, a.value, l.from.x, r.byName.size, g.owner != null);
}
";
    let found = findings(dir.path(), src);
    let place = |d: &Value| at(src, d);
    let find = |prefix: &str| {
        (found.iter())
            .find(|d| place(d).starts_with(prefix))
            .unwrap_or_else(|| panic!("nothing at `{prefix}`: {found:#?}"))
    };
    // The observer: at the closure, which captures its subject.
    let observer = find("() => console.log");
    assert_eq!(
        message(observer),
        "`Subject` can be part of a reference cycle through this closure's capture of `s`"
    );
    // A doubly linked list: one finding, at its first field. No fix: `prev` and `next` have the
    // same type, and `next` may be the only reference to the rest of the list.
    let list = find("prev:");
    assert!(no_fix(list), "{list}");
    // Through a subclass: a `Shape` may be a `Group`, which holds a `Shape`. `owner` may be what
    // keeps its target alive: no fix.
    let group = find("owner:");
    assert!(message(group).contains("`Group`"), "{group}");
    assert!(no_fix(group), "{group}");
    // Through a std type: at the program's field, never inside std.
    let registry = find("byName:");
    assert!(message(registry).contains("`Registry`"), "{registry}");
    assert!(!message(registry).contains("std/"), "{registry}");
    for d in &found {
        let file = d["location"]["file"].as_str().unwrap();
        assert!(file.ends_with("main.velt"), "{d}");
        assert!(
            !message(d).contains("`Point`") && !message(d).contains("`Line`"),
            "{d}"
        );
    }
    assert_eq!(found.len(), 4, "{found:#?}");
}

#[test]
fn an_allow_comment_acknowledges_a_cycle_and_plain_check_says_nothing() {
    let dir = test_dir::TestDir::new();
    let src = TREE.replace(
        "  children: TreeNode[] = [];",
        "  // velt-allow(perf/cycle-capable): the tree lives as long as the program\n  children: TreeNode[] = [];",
    );
    assert!(findings(dir.path(), &src).is_empty());
    std::fs::write(dir.path().join("main.velt"), TREE).unwrap();
    let o = velt(dir.path(), &["check", "--json", "main.velt"]);
    assert!(o.status.success());
    assert!(!String::from_utf8_lossy(&o.stdout).contains(CODE));
}

const LIB_TREE: &str = "export class TreeNode {
  parent: TreeNode | null = null;
  children: TreeNode[] = [];
}

export function grow(): number {
  const root = new TreeNode();
  const kid = new TreeNode();
  kid.parent = root;
  root.children.push(kid);
  return root.children.length;
}
";

/// A class of another file of the program is placed at its field, without a fix, and named as
/// declared; one of a dependency only with `--deps`, as a note there, without a fix.
#[test]
fn classes_of_other_files_and_of_dependencies() {
    let dir = test_dir::TestDir::new();
    write(dir.path(), "tree.velt", LIB_TREE);
    let main = "import { grow } from \"./tree\";\n\nfunction main() {\n  console.log(grow());\n}\n";
    let found = findings(dir.path(), main);
    assert_eq!(found.len(), 1, "{found:#?}");
    let d = &found[0];
    assert!(file_of(d).ends_with("tree.velt"), "{d}");
    assert_eq!(d["location"]["line"], 2, "{d}");
    assert_eq!(
        message(d),
        "`TreeNode` can be part of a reference cycle through its field `parent`"
    );
    assert!(no_fix(d), "{d}");

    let pkg = |name: &str, deps: &str| {
        format!(
            "import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ name: \"{name}\", version: \"0.1.0\"{deps} }};\n"
        )
    };
    write(dir.path(), "plain/package.velt", &pkg("plain", ""));
    write(dir.path(), "plain/src/lib.velt", LIB_TREE);
    let app = dir.path().join("app");
    write(
        &app,
        "package.velt",
        &pkg("app", ", dependencies: { plain: { path: \"../plain\" } }"),
    );
    write(
        &app,
        "src/main.velt",
        "import { grow } from \"plain\";\n\nfunction main() {\n  console.log(grow());\n}\n",
    );
    assert!(package_findings(&app, &[]).is_empty());
    let found = package_findings(&app, &["--deps"]);
    assert_eq!(found.len(), 1, "{found:#?}");
    let d = &found[0];
    assert!(file_of(d).ends_with("plain/src/lib.velt"), "{d}");
    assert_eq!(d["location"]["line"], 2, "{d}");
    assert_eq!(d["severity"], "note");
    assert!(no_fix(d), "{d}");
}

/// A cycle of std's types that a closure of the program closes (a map holding a closure that
/// reads the map) is no type of the program's: nothing, also with `--deps`, never a place in std.
#[test]
fn a_cycle_of_std_types_is_not_the_programs() {
    let dir = test_dir::TestDir::new();
    let src = "function main() {\n  const m = new Map<string, () => number>();\n  const size = () => m.size;\n  m.set(\"size\", size);\n  console.log(size());\n}\n";
    assert!(findings(dir.path(), src).is_empty());
    let o = velt(
        dir.path(),
        &["check", "--perf", "--deps", "--json", "main.velt"],
    );
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(!String::from_utf8_lossy(&o.stdout).contains(CODE));
}

/// An async local passed as a `() => void` callback is wrapped in an adapter closure the
/// compiler makes (its capture `#adapted…`): the finding names the source's capture.
#[test]
fn an_adapter_closure_is_not_named() {
    let dir = test_dir::TestDir::new();
    let src = "class Btn {\n  count: number = 0;\n  onClick: () => void = () => {};\n  on(f: () => void): void {\n    this.onClick = f;\n  }\n}\n\nfunction wire(b: Btn): void {\n  const go = async () => {\n    b.count++;\n  };\n  b.on(go);\n}\n\nfunction main() {\n  const b = new Btn();\n  wire(b);\n  b.onClick();\n  console.log(b.count);\n}\n";
    let found = findings(dir.path(), src);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert_eq!(
        message(&found[0]),
        "`Btn` can be part of a reference cycle through this closure's capture of `b`"
    );
}

/// A component of the package's own class with a dependency's generic class: reported at the
/// package's field that closes it, with `--deps` too, never moved into the dependency.
#[test]
fn a_cycle_of_the_package_through_a_dependency_class_stays_in_the_package() {
    let dir = test_dir::TestDir::new();
    let pkg = |name: &str, deps: &str| {
        format!(
            "import type {{ Package }} from \"velt/package\";\n\nexport const pkg: Package = {{ name: \"{name}\", version: \"0.1.0\"{deps} }};\n"
        )
    };
    write(dir.path(), "plain/package.velt", &pkg("plain", ""));
    write(
        dir.path(),
        "plain/src/lib.velt",
        "export class Cell<T> {\n  v: T | null = null;\n}\n",
    );
    let app = dir.path().join("app");
    write(
        &app,
        "package.velt",
        &pkg("app", ", dependencies: { plain: { path: \"../plain\" } }"),
    );
    write(
        &app,
        "src/main.velt",
        "import { Cell } from \"plain\";\n\nclass zed {\n  c: Cell<zed> = new Cell<zed>();\n}\n\nfunction main() {\n  const shared = new Cell<zed>();\n  const a = new zed();\n  const b = new zed();\n  a.c = shared;\n  b.c = shared;\n  shared.v = a;\n  console.log(shared.v !== null);\n}\n",
    );
    for extra in [&[][..], &["--deps"][..]] {
        let found = package_findings(&app, extra);
        assert_eq!(found.len(), 1, "{extra:?}: {found:#?}");
        let d = &found[0];
        assert!(file_of(d).ends_with("src/main.velt"), "{extra:?}: {d}");
        assert_eq!(d["location"]["line"], 4, "{extra:?}: {d}");
        assert!(message(d).ends_with("through its field `c`"), "{d}");
    }
}

/// A `weak` field is no edge of the ownership graph: the cycle is placed at the strong one, even
/// where the weak one comes first.
#[test]
fn a_weak_field_is_not_where_the_cycle_is_placed() {
    let dir = test_dir::TestDir::new();
    let src = "class N {\n  parent: weak N | null = null;\n  next: N | null = null;\n}\n\nfunction main() {\n  const a = new N();\n  const b = new N();\n  a.next = b;\n  b.parent = a;\n  b.next = a;\n  console.log(a.next !== null);\n}\n";
    let found = findings(dir.path(), src);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(at(src, &found[0]).starts_with("next:"), "{:#?}", found[0]);
}
