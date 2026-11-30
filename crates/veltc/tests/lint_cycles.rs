//! `perf/cycle-capable` (docs/internals/design/cycles.md "The lint"): `velt check --perf`
//! reports each cyclic component of the ownership graph once, at the field or capture of the
//! package that closes it, with an edit to `weak` on a nullable class field that only a person
//! applies: whether the holder outlives its children is not known to the compiler.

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

/// The finding's `weak` edit: offered as one to apply by hand, never by `--fix`.
fn weak_edit(d: &Value) -> &Value {
    assert_eq!(d["fixes"][0]["title"], "make the field `weak`", "{d}");
    assert_eq!(d["fixes"][0]["applicability"], "manual", "{d}");
    assert!(d["fix"].is_null(), "no `--fix` mode picks it: {d}");
    let notes = d["notes"].to_string();
    assert!(notes.contains("by hand: make the field `weak`"), "{d}");
    assert!(notes.contains("which the compiler cannot prove"), "{d}");
    &d["fixes"][0]["edits"][0]
}

/// `src` with edit `e` (a replacement at a line and column) applied.
fn by_hand(src: &str, e: &Value) -> String {
    let loc = &e["location"];
    let (line, col) = (
        loc["line"].as_u64().unwrap(),
        loc["column"].as_u64().unwrap(),
    );
    let (end_line, end_col) = (
        loc["endLine"].as_u64().unwrap(),
        loc["endColumn"].as_u64().unwrap(),
    );
    let offset = |l: u64, c: u64| {
        let start: usize = src
            .split_inclusive('\n')
            .take(l as usize - 1)
            .map(str::len)
            .sum();
        start + c as usize - 1
    };
    let (lo, hi) = (offset(line, col), offset(end_line, end_col));
    format!(
        "{}{}{}",
        &src[..lo],
        e["replacement"].as_str().unwrap(),
        &src[hi..]
    )
}

/// `velt check --perf --fix=review` of `main.velt` (`src`) succeeds and leaves no `weak` written.
fn not_written_by_fix(dir: &Path, src: &str) {
    write(dir, "main.velt", src);
    let o = velt(dir, &["check", "--perf", "--fix=review", "main.velt"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let after = std::fs::read_to_string(dir.join("main.velt")).unwrap();
    assert!(!after.contains("weak "), "{after}");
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
fn a_back_reference_gets_the_weak_edit_and_the_rest_of_the_cycle_stays() {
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
    assert_eq!(weak_edit(d)["replacement"], "weak ");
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

/// No `--fix` mode writes the `weak` edit; applied by hand it puts `weak` before the type, and the
/// program prints what Node prints (`1`).
#[test]
fn the_weak_edit_is_applied_only_by_hand() {
    let dir = test_dir::TestDir::new();
    let found = findings(dir.path(), TREE);
    let fixed = by_hand(TREE, weak_edit(&found[0]));
    for mode in ["--fix", "--fix=review"] {
        write(dir.path(), "main.velt", TREE);
        let o = velt(dir.path(), &["check", "--perf", mode, "main.velt"]);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let after = std::fs::read_to_string(dir.path().join("main.velt")).unwrap();
        assert_eq!(after, TREE, "{mode}");
    }
    assert!(
        fixed.contains("\n  parent: weak TreeNode | null = null;\n"),
        "{fixed}"
    );
    write(dir.path(), "main.velt", &fixed);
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
            // Not where the program stops it (those say so): the shapes and the owning links
            // get no word about a fix.
            assert!(!d["notes"].to_string().contains("no fix:"), "{src}\n{d}");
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
    assert_eq!(weak_edit(d)["replacement"], "weak ");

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
            "class Node {{\n  name: string;\n{fields}  children: Node[] = [];\n  constructor(name: string) {{\n    this.name = name;\n  }}\n}}\n\nfunction main() {{\n  const root = new Node(\"r\");\n  const a = new Node(\"a\");\n  const b = new Node(\"b\");\n  a.parent = root;\n  root.children.push(a);\n  b.parent = root;\n  root.children.push(b);\n  a.next = b;\n  let s = \"\";\n  let n: Node | null = a;\n  while (n !== null) {{\n    s += n.name;\n    n = n.next;\n  }}\n  console.log(s);\n}}\n"
        );
        let found = findings(dir.path(), &src);
        assert!(!found.is_empty(), "{src}");
        for d in &found {
            assert!(no_fix(d), "{src}\n{d}");
        }
    }
}

/// A back link `weak` would not check on as the program stands gets no fix, and a note saying
/// why: a test narrows a read of it (where), it is destructured (where), or a value of its class
/// goes to another task or into a lock, also behind an interface value.
#[test]
fn a_back_link_the_program_keeps_from_being_weak_says_why() {
    let dir = test_dir::TestDir::new();
    let narrowed = TREE.replace(
        "  constructor(name: string) {",
        "  path(): string {\n    if (this.parent !== null) return this.parent.path() + \"/\" + this.name;\n    return this.name;\n  }\n  constructor(name: string) {",
    );
    let line = 1 + narrowed
        .lines()
        .position(|l| l.contains("this.parent.path()"))
        .unwrap();
    let col = 1 + narrowed
        .lines()
        .nth(line - 1)
        .unwrap()
        .find("this.parent.path")
        .unwrap();
    let tree = |body: &str, after: &str| {
        TREE.replace(
            "  console.log(root.children.length);\n}\n",
            &format!("{body}}}\n{after}"),
        )
    };
    let cases = [
        (
            narrowed.clone(),
            format!("no fix: a test narrows the read of `parent` at main.velt:{line}:{col}, which it does not for a `weak` field"),
        ),
        (
            tree("  const { parent } = kid;\n  console.log(parent?.name ?? \"-\");\n", ""),
            "no fix: `parent` is destructured at main.velt:".to_string(),
        ),
        (
            tree(
                "  console.log(await spawn(count(root)));\n",
                "\nasync function count(n: TreeNode): Promise<number> {\n  return n.children.length;\n}\n",
            )
            .replace("function main()", "async function main()"),
            "no fix: a value of `TreeNode` goes to another task".to_string(),
        ),
        (
            tree(
                "  const m = shared(new Mutex<TreeNode>(root));\n  console.log(m.with((r) => r.children.length));\n",
                "",
            ),
            "no fix: a value of `TreeNode` goes to another task, into a lock".to_string(),
        ),
        // Shared between threads: only the check where it is written sees it.
        (
            tree("  const s = shared(kid);\n  console.log(s.name);\n", ""),
            "no fix: a value of `TreeNode` goes to another task".to_string(),
        ),
        // A spawned task's result: only the whole-program check of crossings sees it.
        (
            tree(
                "  console.log((await spawn(grow())).name);\n",
                "\nasync function grow(): Promise<TreeNode> {\n  const r = new TreeNode(\"r\");\n  const k = new TreeNode(\"k\");\n  k.parent = r;\n  r.children.push(k);\n  return k;\n}\n",
            )
            .replace("function main()", "async function main()"),
            "no fix: a value of `TreeNode` goes to another task".to_string(),
        ),
        (
            tree(
                "  const b = new Box(kid);\n  console.log(await spawn(show(b)));\n",
                "\ninterface Named {\n  label(): string;\n}\n\nclass Box {\n  item: Named;\n  constructor(item: Named) {\n    this.item = item;\n  }\n}\n\nasync function show(b: Box): Promise<string> {\n  return b.item.label();\n}\n",
            )
            .replace("class TreeNode {", "class TreeNode implements Named {\n  label(): string {\n    return this.name;\n  }")
            .replace("function main()", "async function main()"),
            "no fix: a value of `TreeNode` goes to another task".to_string(),
        ),
    ];
    for (src, why) in &cases {
        let found = findings(dir.path(), src);
        let d = (found.iter())
            .find(|d| at(src, d).starts_with("parent:"))
            .unwrap_or_else(|| panic!("nothing at `parent`: {src}\n{found:#?}"));
        assert!(no_fix(d), "{src}\n{d}");
        let notes = d["notes"].to_string();
        assert!(notes.contains(why.as_str()), "{why}\n{src}\n{d}");
        assert!(!notes.contains("fix: make the field"), "{d}");
        // With `weak` written, the program does not check: the reason is real.
        let weak = src.replace("parent: TreeNode | null", "parent: weak TreeNode | null");
        std::fs::write(dir.path().join("main.velt"), &weak).unwrap();
        let o = velt(dir.path(), &["check", "main.velt"]);
        assert!(!o.status.success(), "checks with `weak`:\n{weak}");
    }
}

/// An owning link is no back link, whatever its types say: a trie's `param`, made through
/// `n.param ?? new Node()`, and a nested document's `sub`, written a new `Doc`, own what they
/// point at, as do a field written through `??` and one written in another function than the
/// holding. None gets the fix, nor a note about one; made weak, the first two print other values
/// than Node (`-1 -1` for `1 2`, `-1` for `1`).
#[test]
fn an_owning_link_gets_no_fix() {
    let dir = test_dir::TestDir::new();
    let trie = "class Node {\n  literals: Map<string, Node> = new Map();\n  param: Node | null = null;\n  route: number = -1;\n}\n\nfunction add(root: Node, segs: string[], id: number): void {\n  let n = root;\n  for (const s of segs) {\n    if (s.startsWith(\":\")) {\n      n.param = n.param ?? new Node();\n      n = n.param!;\n    } else {\n      let next = n.literals.get(s);\n      if (next === undefined) {\n        next = new Node();\n        n.literals.set(s, next);\n      }\n      n = next;\n    }\n  }\n  n.route = id;\n}\n\nfunction main() {\n  const root = new Node();\n  add(root, [\"users\", \":id\"], 1);\n  add(root, [\"users\", \":id\", \"posts\"], 2);\n  console.log(root.literals.size);\n}\n";
    let doc = "class Doc {\n  parts: Part[] = [];\n}\n\nclass Part {\n  text: string = \"\";\n  sub: Doc | null = null;\n}\n\nfunction main() {\n  const d = new Doc();\n  const p = new Part();\n  p.sub = new Doc();\n  d.parts.push(p);\n  const s = p.sub;\n  if (s !== null) s.parts.push(new Part());\n  const t = d.parts[0].sub;\n  console.log(t === null ? -1 : t.parts.length, d === d);\n}\n";
    // Beside a write paired with the holding: one unpaired write is enough.
    let coalesce = TREE.replace(
        "  root.children.push(kid);\n",
        "  root.children.push(kid);\n  kid.parent = kid.parent ?? root;\n",
    );
    let elsewhere = TREE
        .replace("  kid.parent = root;\n", "  kid.adopt(root);\n")
        .replace("  constructor(name: string) {", "  adopt(p: TreeNode): void {\n    this.parent = p;\n  }\n  constructor(name: string) {");
    for src in [trie, doc, coalesce.as_str(), elsewhere.as_str()] {
        let found = findings(dir.path(), src);
        assert!(!found.is_empty(), "{src}");
        for d in &found {
            assert!(no_fix(d), "{src}\n{d}");
            assert!(!d["notes"].to_string().contains("no fix:"), "{src}\n{d}");
        }
    }
}

/// The constructor and a method of the class each pair the write of `parent` with the holding,
/// the parent's `push` of `this` (or of the new child) as the next statement: the edit, and the
/// program with it prints what Node prints.
#[test]
fn writes_paired_with_the_holding_in_a_constructor_and_a_method_get_the_edit() {
    let dir = test_dir::TestDir::new();
    let src = "class Tree {\n  name: string;\n  parent: Tree | null = null;\n  children: Tree[] = [];\n  constructor(name: string) {\n    this.name = name;\n  }\n  attach(p: Tree): void {\n    this.parent = p;\n    p.children.push(this);\n  }\n  add(name: string): Tree {\n    const k = new Tree(name);\n    k.parent = this;\n    this.children.push(k);\n    return k;\n  }\n}\n\nfunction main() {\n  const root = new Tree(\"root\");\n  const a = new Tree(\"a\");\n  a.attach(root);\n  const b = root.add(\"b\");\n  console.log(root.children.length, a.parent?.name ?? \"-\", b.parent?.name ?? \"-\");\n}\n";
    let found = findings(dir.path(), src);
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(at(src, &found[0]).starts_with("parent:"), "{:#?}", found[0]);
    let fixed = by_hand(src, weak_edit(&found[0]));
    not_written_by_fix(dir.path(), src);
    assert!(
        fixed.contains("  parent: weak Tree | null = null;\n"),
        "{fixed}"
    );
    write(dir.path(), "main.velt", &fixed);
    let o = velt(dir.path(), &["run", "main.velt"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(String::from_utf8_lossy(&o.stdout), "2 root root\n");
}

/// A `Map`'s values and a `Set`'s members hold their class back as an array does: the fix goes
/// on the back reference, and the fixed program prints what Node prints.
#[test]
fn map_and_set_holders_get_the_edit() {
    let dir = test_dir::TestDir::new();
    let map = "class Registry {\n  items: Map<string, Entry> = new Map();\n}\n\nclass Entry {\n  name: string;\n  owner: Registry | null = null;\n  constructor(name: string) {\n    this.name = name;\n  }\n}\n\nfunction main() {\n  const r = new Registry();\n  const e = new Entry(\"e\");\n  e.owner = r;\n  r.items.set(\"e\", e);\n  console.log(r.items.size, e.owner !== null);\n}\n";
    let set = "class Room {\n  members: Set<Member> = new Set();\n}\n\nclass Member {\n  room: Room | null = null;\n}\n\nfunction main() {\n  const r = new Room();\n  const m = new Member();\n  m.room = r;\n  r.members.add(m);\n  console.log(r.members.size, m.room !== null);\n}\n";
    for (src, field) in [(map, "owner:"), (set, "room:")] {
        let found = findings(dir.path(), src);
        let d = (found.iter())
            .find(|d| at(src, d).starts_with(field))
            .unwrap_or_else(|| panic!("nothing at `{field}`: {found:#?}"));
        let fixed = by_hand(src, weak_edit(d));
        not_written_by_fix(dir.path(), src);
        write(dir.path(), "main.velt", &fixed);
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

/// A tree class whose `parent` the cases below write.
const NODE: &str = "class Node {
  name: string;
  parent: Node | null = null;
  children: Node[] = [];
  constructor(name: string) {
    this.name = name;
  }
}
";

/// A write the holding may not follow is no back link's, so no edit and no note about one: the
/// holder reassigned between the write and the `push`, a `push` under a condition, a method of
/// the program's own named `push` on another field, a field written both ways, a field only
/// ever written `null`. Made weak, the first three print `none` where Node prints `a`.
#[test]
fn a_write_the_holding_may_not_follow_gets_no_edit() {
    let dir = test_dir::TestDir::new();
    let reassigned = "function main() {
  let p = new Node(\"a\");
  const kid = new Node(\"kid\");
  kid.parent = p;
  p = new Node(\"b\");
  p.children.push(kid);
  console.log(kid.parent?.name ?? \"none\", p.children.length);
}
";
    let conditional = "function attach(kid: Node, p: Node, keep: boolean): void {
  kid.parent = p;
  if (keep) p.children.push(kid);
}

function main() {
  const kid = new Node(\"kid\");
  attach(kid, new Node(\"a\"), false);
  console.log(kid.parent?.name ?? \"none\");
}
";
    let user_push = "class Log {
  count = 0;
  push(n: Node): void {
    this.count++;
  }
}

class Node {
  name: string;
  parent: Node | null = null;
  children: Node[] = [];
  log: Log = new Log();
  constructor(name: string) {
    this.name = name;
  }
}

function main() {
  const kid = new Node(\"kid\");
  const p = new Node(\"a\");
  kid.parent = p;
  p.log.push(kid);
  console.log(kid.parent?.name ?? \"none\", p.log.count);
}
";
    let both_ways = "function main() {
  const a = new Node(\"a\");
  const b = new Node(\"b\");
  a.parent = b;
  b.parent = a;
  console.log(a.parent?.name ?? \"none\", b.children.length);
}
";
    let only_null = "function main() {
  const p = new Node(\"a\");
  const kid = new Node(\"kid\");
  p.children.push(kid);
  kid.parent = null;
  console.log(p.children.length);
}
";
    for body in [reassigned, conditional, both_ways, only_null] {
        let src = format!("{NODE}\n{body}");
        no_edit_at_parent(dir.path(), &src);
    }
    no_edit_at_parent(dir.path(), user_push);
}

/// The finding at `parent:` in `src` has no edit and no note about one.
fn no_edit_at_parent(dir: &Path, src: &str) {
    let found = findings(dir, src);
    let d = (found.iter())
        .find(|d| at(src, d).starts_with("parent:"))
        .unwrap_or_else(|| panic!("nothing at `parent`: {src}\n{found:#?}"));
    assert!(no_fix(d), "{src}\n{d}");
    assert!(!d["notes"].to_string().contains("no fix:"), "{src}\n{d}");
}

/// An index write into the holding (`p.children[0] = kid`) holds as a `push` does.
#[test]
fn an_index_write_into_the_holding_pairs() {
    let dir = test_dir::TestDir::new();
    let src = format!(
        "{NODE}
function main() {{
  const p = new Node(\"p\");
  p.children.push(new Node(\"x\"));
  const kid = new Node(\"kid\");
  kid.parent = p;
  p.children[0] = kid;
  console.log(p.children[0].parent?.name ?? \"none\");
}}
"
    );
    let found = findings(dir.path(), &src);
    let d = (found.iter())
        .find(|d| at(&src, d).starts_with("parent:"))
        .unwrap_or_else(|| panic!("nothing at `parent`: {found:#?}"));
    assert_eq!(weak_edit(d)["replacement"], "weak ");
}

/// A holder only its children keep, which a `weak` back link frees: a child returned (of a plain,
/// a generic and a subclass tree), captured by a returned closure, passed to an async function
/// awaited later, children of loop-local parents, a `Map` entry returned. Each gets the edit
/// only as one to apply by hand: no `--fix` mode writes it, and the program prints Node's output.
#[test]
fn a_holder_only_its_children_keep_is_never_made_weak_by_fix() {
    let dir = test_dir::TestDir::new();
    let leaf = format!(
        "{NODE}
function leaf(): Node {{
  const root = new Node(\"root\");
  const kid = new Node(\"kid\");
  kid.parent = root;
  root.children.push(kid);
  return kid;
}}

function main() {{
  console.log(leaf().parent?.name ?? \"none\");
}}
"
    );
    let generic = "class TNode<T> {
  value: T;
  parent: TNode<T> | null = null;
  children: TNode<T>[] = [];
  constructor(value: T) {
    this.value = value;
  }
}

function leaf(): TNode<string> {
  const root = new TNode(\"root\");
  const kid = new TNode(\"kid\");
  kid.parent = root;
  root.children.push(kid);
  return kid;
}

function main() {
  console.log(leaf().parent?.value ?? \"none\");
}
"
    .to_string();
    let subclass = "class Item {
  name: string;
  parent: Folder | null = null;
  constructor(name: string) {
    this.name = name;
  }
}

class Folder extends Item {
  children: Item[] = [];
}

function leaf(): Item {
  const root = new Folder(\"root\");
  const kid = new Item(\"kid\");
  kid.parent = root;
  root.children.push(kid);
  return kid;
}

function main() {
  console.log(leaf().parent?.name ?? \"none\");
}
"
    .to_string();
    let closure = format!(
        "{NODE}
function make(): () => string {{
  const root = new Node(\"root\");
  const kid = new Node(\"kid\");
  kid.parent = root;
  root.children.push(kid);
  return () => kid.parent?.name ?? \"none\";
}}

function main() {{
  console.log(make()());
}}
"
    );
    let later = format!(
        "{NODE}
async function show(k: Node): Promise<void> {{
  await null;
  console.log(k.parent?.name ?? \"none\");
}}

function start(): Promise<void> {{
  const root = new Node(\"root\");
  const kid = new Node(\"kid\");
  kid.parent = root;
  root.children.push(kid);
  return show(kid);
}}

async function main() {{
  await start();
}}
"
    );
    let loop_locals = format!(
        "{NODE}
function build(): Node[] {{
  const kids: Node[] = [];
  for (let i = 0; i < 3; i++) {{
    const p = new Node(\"p\" + i);
    const kid = new Node(\"k\");
    kid.parent = p;
    p.children.push(kid);
    kids.push(kid);
  }}
  return kids;
}}

function main() {{
  console.log(build().map((k) => k.parent?.name ?? \"none\").join(\",\"));
}}
"
    );
    let map = "class Registry {
  name: string = \"reg\";
  items: Map<string, Entry> = new Map();
}

class Entry {
  owner: Registry | null = null;
}

function make(): Entry {
  const r = new Registry();
  const e = new Entry();
  e.owner = r;
  r.items.set(\"e\", e);
  return e;
}

function main() {
  console.log(make().owner?.name ?? \"none\");
}
"
    .to_string();
    for (src, field, out) in [
        (leaf, "parent:", "root"),
        (generic, "parent:", "root"),
        (subclass, "parent:", "root"),
        (closure, "parent:", "root"),
        (later, "parent:", "root"),
        (loop_locals, "parent:", "p0,p1,p2"),
        (map, "owner:", "reg"),
    ] {
        let found = findings(dir.path(), &src);
        let d = (found.iter())
            .find(|d| at(&src, d).starts_with(field))
            .unwrap_or_else(|| panic!("nothing at `{field}`: {src}\n{found:#?}"));
        weak_edit(d);
        not_written_by_fix(dir.path(), &src);
        write(dir.path(), "main.velt", &src);
        let o = velt(dir.path(), &["run", "main.velt"]);
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        assert_eq!(
            String::from_utf8_lossy(&o.stdout),
            format!("{out}\n"),
            "{src}"
        );
    }
}

/// An optional field written `parent?: Node | null` gets no edit: `weak` goes on a field that is
/// always there.
#[test]
fn an_optional_back_link_gets_no_edit() {
    let dir = test_dir::TestDir::new();
    let src = "class Node {
  name: string;
  parent?: Node | null;
  children: Node[] = [];
  constructor(name: string) {
    this.name = name;
  }
}

function main() {
  const p = new Node(\"p\");
  const kid = new Node(\"kid\");
  kid.parent = p;
  p.children.push(kid);
  console.log(kid.parent?.name ?? \"none\");
}
";
    let found = findings(dir.path(), src);
    let d = (found.iter())
        .find(|d| at(src, d).starts_with("parent?:"))
        .unwrap_or_else(|| panic!("nothing at `parent?`: {found:#?}"));
    assert!(no_fix(d), "{d}");
}
