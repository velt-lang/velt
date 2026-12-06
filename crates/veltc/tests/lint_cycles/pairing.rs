//! Which writes pair with the holding (velt_sema `back_links`): a write the holding may not
//! follow gets no edit, and an index write into the holding pairs as a `push` does.

use std::path::Path;

use crate::{at, findings, no_fix, test_dir, weak_edit, NODE};

/// A write the holding may not follow is no back link's, so no edit and no note about one: the
/// holder reassigned between the write and the `push`, a `push` under a condition, a method of
/// the program's own named `push` on another field, a field written both ways, a field only
/// ever written `null`, an index or a `Map` key that calls a closure reassigning the child. Made
/// weak, the first three print `none` where Node prints `a`, the last two `none` where Node
/// prints the parent.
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
    // The index runs a closure that reassigns `kid` before the write reads it: `p` holds the new
    // node, and the old one's link is all that keeps `p`.
    let index_swap = "function leaf(): Node {
  const p = new Node(\"p\");
  p.children.push(new Node(\"x\"));
  let kid = new Node(\"kid\");
  const old = kid;
  const swap = (): number => {
    kid = new Node(\"other\");
    return 0;
  };
  kid.parent = p;
  p.children[swap()] = kid;
  return old;
}

function main() {
  const old = leaf();
  console.log(old.parent?.name ?? \"none\", old.parent?.children.includes(old) ?? false);
}
";
    // The same through `Map.set`'s key.
    let key_swap = "class Registry {
  name: string = \"reg\";
  items: Map<string, Entry> = new Map();
}

class Entry {
  parent: Registry | null = null;
}

function make(): Entry {
  const r = new Registry();
  let e = new Entry();
  const old = e;
  const swap = (): string => {
    e = new Entry();
    return \"k\";
  };
  e.parent = r;
  r.items.set(swap(), e);
  return old;
}

function main() {
  console.log(make().parent?.name ?? \"none\");
}
";
    for body in [reassigned, conditional, both_ways, only_null, index_swap] {
        let src = format!("{NODE}\n{body}");
        no_edit_at_parent(dir.path(), &src);
    }
    no_edit_at_parent(dir.path(), user_push);
    no_edit_at_parent(dir.path(), key_swap);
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
