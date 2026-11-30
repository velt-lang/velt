//! `perf/cycle-capable` (docs/internals/design/cycles.md "The lint"): `velt check --perf`
//! reports each cyclic component of the ownership graph once, at the field or capture of the
//! package that closes it, with a fix-it to `weak` on a nullable class field.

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
fn a_back_reference_gets_the_weak_fix_and_the_rest_of_the_cycle_stays() {
    let dir = test_dir::TestDir::new();
    let found = findings(dir.path(), TREE);
    assert_eq!(found.len(), 1, "{found:#?}");
    let d = &found[0];
    assert_eq!(d["severity"], "note");
    assert!(at(TREE, d).starts_with("parent:"), "{d}");
    assert_eq!(
        message(d),
        "`TreeNode` can be part of a reference cycle through its field `parent`"
    );
    assert_eq!(d["fixes"][0]["title"], "make the field `weak`");
    assert_eq!(d["fixes"][0]["applicability"], "review");
    assert_eq!(d["fix"]["replacement"], "weak ");
    // With `parent` weak, `children` still closes a cycle (a node may be among its own
    // children): reported there, with no fix.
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
        "  parent: TreeNode | null = null;",
        "  // velt-allow(perf/cycle-capable): the tree lives as long as the program\n  parent: TreeNode | null = null;",
    );
    assert!(findings(dir.path(), &src).is_empty());
    std::fs::write(dir.path().join("main.velt"), TREE).unwrap();
    let o = velt(dir.path(), &["check", "--json", "main.velt"]);
    assert!(o.status.success());
    assert!(!String::from_utf8_lossy(&o.stdout).contains(CODE));
}

/// The fix, applied by `--fix=review`, gives a program that prints what Node prints (`1`) and
/// puts `weak` before the type.
#[test]
fn the_applied_fix_runs_as_node_does() {
    let dir = test_dir::TestDir::new();
    write(dir.path(), "main.velt", TREE);
    let o = velt(
        dir.path(),
        &["check", "--perf", "--fix=review", "main.velt"],
    );
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let fixed = std::fs::read_to_string(dir.path().join("main.velt")).unwrap();
    assert!(
        fixed.contains("\n  parent: weak TreeNode | null = null;\n"),
        "{fixed}"
    );
    let o = velt(dir.path(), &["run", "main.velt"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(String::from_utf8_lossy(&o.stdout), "1\n");
}

/// No fix where `weak` would not compile as written (an alias, `null | C`, `C | undefined`), nor
/// where the field may be the only reference to its target (an owner's `pet`, a list's `next`):
/// made weak, those print other values than Node.
#[test]
fn no_fix_where_weak_does_not_compile_or_frees_what_is_read() {
    let dir = test_dir::TestDir::new();
    let tree = |parent: &str, pre: &str| {
        format!(
            "{pre}class Tree {{\n  {parent}\n  children: Tree[] = [];\n}}\n\nfunction main() {{\n  const root = new Tree();\n  const kid = new Tree();\n  kid.parent = root;\n  root.children.push(kid);\n  console.log(root.children.length);\n}}\n"
        )
    };
    let cases = [
        tree("parent: Up = null;", "type Up = Tree | null;\n\n"),
        tree("parent: null | Tree = null;", ""),
        tree("parent: Tree | undefined = undefined;", ""),
        tree("parent: (Tree | null) = null;", ""),
        "class Owner {\n  name: string = \"ann\";\n  pet: Pet | null = null;\n}\n\nclass Pet {\n  name: string = \"rex\";\n  owner: Owner | null = null;\n}\n\nfunction adopt(): Owner {\n  const o = new Owner();\n  const p = new Pet();\n  p.owner = o;\n  o.pet = p;\n  return o;\n}\n\nfunction main() {\n  const o = adopt();\n  console.log(o.name, o.pet?.name ?? \"no pet\");\n}\n".to_string(),
        "class Cell {\n  value: number;\n  next: Cell | null = null;\n  constructor(value: number) {\n    this.value = value;\n  }\n}\n\nfunction main() {\n  let head: Cell | null = null;\n  for (let i = 1; i <= 5; i++) {\n    const c = new Cell(i);\n    c.next = head;\n    head = c;\n  }\n  const first = head;\n  if (first !== null) {\n    first.next = first;\n  }\n  console.log(first?.value ?? 0);\n}\n".to_string(),
    ];
    for src in &cases {
        let found = findings(dir.path(), src);
        assert!(!found.is_empty(), "{src}");
        for d in &found {
            assert!(no_fix(d), "{src}\n{d}");
        }
    }
    // A strong field beside a `weak` one of the same type: the weak one is no edge.
    let src = "class Node {\n  prev: weak Node | null = null;\n  next: Node | null = null;\n}\n\nfunction main() {\n  const a = new Node();\n  const b = new Node();\n  a.next = b;\n  b.prev = a;\n  b.next = a;\n  console.log(a.next !== null);\n}\n";
    let found = findings(dir.path(), src);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(at(src, &found[0]).starts_with("next:"), "{:#?}", found[0]);
    assert!(no_fix(&found[0]), "{:#?}", found[0]);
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

/// A class of another file of the program is placed at its field, with the fix, and named as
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
    assert_eq!(d["fix"]["replacement"], "weak ");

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

/// A tree class with another field of the parent's type (a sibling chain, `next`): which of the
/// two is the back reference the types do not tell, so neither gets the fix, in either order.
#[test]
fn no_fix_beside_another_field_of_the_same_type() {
    let dir = test_dir::TestDir::new();
    for fields in [
        "  next: Node | null = null;\n  parent: Node | null = null;\n",
        "  parent: Node | null = null;\n  next: Node | null = null;\n",
    ] {
        let src = format!(
            "class Node {{\n  name: string;\n{fields}  children: Node[] = [];\n  constructor(name: string) {{\n    this.name = name;\n  }}\n}}\n\nfunction main() {{\n  const root = new Node(\"r\");\n  const a = new Node(\"a\");\n  const b = new Node(\"b\");\n  a.parent = root;\n  b.parent = root;\n  root.children = [a];\n  a.next = b;\n  let s = \"\";\n  let n: Node | null = a;\n  while (n !== null) {{\n    s += n.name;\n    n = n.next;\n  }}\n  console.log(s);\n}}\n"
        );
        let found = findings(dir.path(), &src);
        assert!(!found.is_empty(), "{src}");
        for d in &found {
            assert!(no_fix(d), "{src}\n{d}");
        }
    }
}

/// A fix after which the program does not check (a test of a `weak` field narrows nothing) is
/// not offered: the note says why.
#[test]
fn no_fix_where_the_program_would_not_check_with_it() {
    let dir = test_dir::TestDir::new();
    let src = TREE.replace(
        "  constructor(name: string) {",
        "  path(): string {\n    if (this.parent !== null) return this.parent.path() + \"/\" + this.name;\n    return this.name;\n  }\n  constructor(name: string) {",
    );
    let found = findings(dir.path(), &src);
    assert_eq!(found.len(), 1, "{found:#?}");
    let d = &found[0];
    assert!(at(&src, d).starts_with("parent:"), "{d}");
    assert!(no_fix(d), "{d}");
    let notes = d["notes"].to_string();
    assert!(
        notes.contains("no fix: with the field `weak` the program would not check"),
        "{d}"
    );
    assert!(!notes.contains("fix: make the field"), "{d}");
}

/// A `Map`'s values and a `Set`'s members hold their class back as an array does: the fix goes
/// on the back reference, and the fixed program prints what Node prints.
#[test]
fn map_and_set_holders_get_the_fix() {
    let dir = test_dir::TestDir::new();
    let map = "class Registry {\n  items: Map<string, Entry> = new Map();\n}\n\nclass Entry {\n  name: string;\n  owner: Registry | null = null;\n  constructor(name: string) {\n    this.name = name;\n  }\n}\n\nfunction main() {\n  const r = new Registry();\n  const e = new Entry(\"e\");\n  e.owner = r;\n  r.items.set(\"e\", e);\n  console.log(r.items.size, e.owner !== null);\n}\n";
    let set = "class Room {\n  members: Set<Member> = new Set();\n}\n\nclass Member {\n  room: Room | null = null;\n}\n\nfunction main() {\n  const r = new Room();\n  const m = new Member();\n  m.room = r;\n  r.members.add(m);\n  console.log(r.members.size, m.room !== null);\n}\n";
    for (src, field) in [(map, "owner:"), (set, "room:")] {
        let found = findings(dir.path(), src);
        let d = (found.iter())
            .find(|d| at(src, d).starts_with(field))
            .unwrap_or_else(|| panic!("nothing at `{field}`: {found:#?}"));
        assert_eq!(d["fix"]["replacement"], "weak ", "{d}");
        let o = velt(
            dir.path(),
            &["check", "--perf", "--fix=review", "main.velt"],
        );
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let o = velt(dir.path(), &["run", "main.velt"]);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(String::from_utf8_lossy(&o.stdout), "1 true\n", "{src}");
    }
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
