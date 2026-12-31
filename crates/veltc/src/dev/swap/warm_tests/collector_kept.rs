//! Warm reloads of edits that take out what a program collects cycles for: it goes on with the collector.

use super::differential::{edit, refused};
use super::Reload;

const BUS: &str = "class Bus {
  subs: (() => void)[] = [];
  add(f: () => void): void { this.subs.push(f); }
  fire(): void { for (const f of this.subs.slice()) f(); }
}
function build(bus: Bus): number {
  let n = 0;
  bus.add(() => { n += 1; bus.fire(); });
  return n;
}
function main() {
  const bus = new Bus();
  console.log(build(bus));
}
main();
";

/// The last closure that may be part of a cycle goes, and comes back.
#[test]
fn an_edit_of_the_last_closure_on_a_cycle() {
    let out = edit(BUS, " bus.fire(); }", " }");
    assert!(
        out.iter().all(|r| !matches!(r, Reload::Refused(_))),
        "{out:?}"
    );
}

/// The same of the last class on one, which another front end checks.
#[test]
fn an_edit_of_the_last_class_on_a_cycle() {
    let node = "class Node { next: Node | null = null; }
function part(): number { const n = new Node(); n.next = n; return 2; }
function main() { console.log(part()); }
main();
";
    let out = edit(node, "const n = new Node(); n.next = n; ", "");
    refused(&out, "the program's types' marks");
}
