//! Objects that constants hold, and what the rest of the program does with their classes: closes a ring
//! through them, shares them many times over, moves a value out of a field of that name.

use super::*;

/// The program `source`, built, and run with `env` and the checking allocator: what it prints, and what
/// it says on stderr.
fn checked(source: &str, env: &[(&str, &str)]) -> (String, String) {
    let dir = test_dir::TestDir::new();
    std::fs::write(dir.path().join("main.velt"), source).unwrap();
    let mut run = crate::no_window::command(env!("CARGO_BIN_EXE_velt"));
    run.args(["run", "main.velt"])
        .env("VELT_THREADS", "4")
        .env("VELT_DEBUG_ALLOC", "1")
        .envs(env.iter().copied())
        .current_dir(dir.path());
    let out = run.output().unwrap();
    let told = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        out.status.success() && !told.contains("debug-alloc:"),
        "{told}"
    );
    (
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
        told,
    )
}

fn blocks(told: &str) -> (&str, &str) {
    (told.split_whitespace())
        .find_map(|w| w.strip_prefix("blocks=")?.split_once('/'))
        .expect("the block counts")
}

/// A ring that goes through an object of a constant's class, and the one that holds, and that one's
/// function, back to an object that changes: the collector still follows all of it.
#[test]
fn a_ring_through_objects_of_a_constant_s_classes_is_collected() {
    let source = "class Node {
  readonly f: () => number;
  constructor(f: () => number) {
    this.f = f;
  }
}
class Holder {
  readonly node: Node;
  constructor(node: Node) {
    this.node = node;
  }
}
const held = new Holder(new Node(() => 1));
class Model {
  holder: Holder | null = null;
  n: number = 0;
}
function ring(i: number): number {
  const m = new Model();
  m.n = i;
  m.holder = new Holder(new Node(() => m.n));
  return m.holder!.node.f();
}
async function work(): Promise<number> {
  let s = 0;
  for (let i = 0; i < 2000; i++) {
    s += ring(i) + held.node.f();
  }
  return s;
}
async function main() {
  console.log(await spawn(() => work()));
}
main();
";
    let (said, told) = checked(source, &[("VELT_RC_STATS", "1")]);
    assert_eq!(said, "2001000");
    let (made, freed) = blocks(&told);
    assert_eq!(made, freed, "{told}");
}

/// A tree whose two sides are one and the same, sixty times over: asked for each way to it, its
/// functions would be asked for years. It keeps the lock instead; a small one doesn't.
#[test]
fn an_object_that_others_share_is_not_walked_without_end() {
    let declared = |depth: u32| {
        format!(
            "class Tree {{
  readonly left: Tree | null;
  readonly right: Tree | null;
  readonly f: () => number;
  constructor(left: Tree | null, right: Tree | null, f: () => number) {{
    this.left = left;
    this.right = right;
    this.f = f;
  }}
}}
function deep(n: number): Tree {{
  let t = new Tree(null, null, () => n);
  for (let i = 1; i <= n; i++) {{
    const x = t;
    t = new Tree(x, x, () => i);
  }}
  return t;
}}
const root = deep({depth});"
        )
    };
    meets(&declared(8), "root.f()", "8");
    let source = MEET
        .replace("DECLARED", &declared(60))
        .replace("USE", "root.f()")
        .replace("10_000", "300");
    let out = said(&source, &[]);
    assert!(out.contains("alone 60"), "{out}");
}

/// A value moved out of a field of an object that ends there is no change of one that a constant holds: not
/// of another class with a field of that name, nor of the same class.
#[test]
fn a_field_moved_out_of_elsewhere_is_no_change() {
    let class = |name: &str| {
        format!(
            "class {name} {{\n  readonly text: string;\n  constructor(text: string) {{\n    \
             this.text = text;\n  }}\n}}\n"
        )
    };
    let declared = format!(
        "{}{}type Plain = {{ text: string }};
function texts(s: string): string {{
  const a = new Other(s + \"1\");
  const b = new Word(s + \"2\");
  const c: Plain = {{ text: s + \"3\" }};
  const given = [a.text, b.text];
  given.push(c.text);
  return given.join(\"\");
}}
const word = new Word(\"w\");",
        class("Word"),
        class("Other")
    );
    meets(&declared, "word.text + texts(word.text)", "ww1w2w3");
}
