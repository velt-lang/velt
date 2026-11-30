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
    // A doubly linked list: one finding, at the first back reference, with the fix.
    let list = find("prev:");
    assert_eq!(list["fix"]["replacement"], "weak ");
    // Through a subclass: a `Shape` may be a `Group`, which holds a `Shape`.
    let group = find("owner:");
    assert!(message(group).contains("`Group`"), "{group}");
    assert_eq!(group["fix"]["replacement"], "weak ");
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
