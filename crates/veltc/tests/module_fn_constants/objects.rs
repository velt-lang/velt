//! Objects that constants hold, and what the rest of the program does with their classes: closes a ring
//! through them, shares them many times over, moves a value out of a field of that name.

use super::*;

/// Functions a call made, each with an object it captured: one of a class with a base and a type
/// parameter that holds another of its kind, and one that gives its object away.
const MADE: &str = "class Kind {
  readonly name: string;
  constructor(name: string) {
    this.name = name;
  }
}
class KindOf<P> extends Kind {
  readonly setup: (props: P) => number;
  readonly outer: KindOf<P> | null;
  constructor(name: string, setup: (props: P) => number, outer: KindOf<P> | null) {
    super(name);
    this.setup = setup;
    this.outer = outer;
  }
}
function component<P>(name: string, setup: (props: P) => number): (props: P) => number {
  const kind = new KindOf<P>(name, setup, new KindOf<P>(\"outer\", setup, null));
  return (props: P) => kind.setup(props) + kind.outer!.setup(props) + kind.name.length;
}
class Box {
  readonly text: string;
  constructor(text: string) {
    this.text = text;
  }
}
function giver(text: string): () => Box {
  const box = new Box(text);
  return () => box;
}
const page = component<{ n: number }>(\"page\", (p) => p.n + 1);
const box = giver(\"a\" + process.argv.length);
";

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

#[test]
fn tasks_that_read_a_function_with_an_object_run_beside_each_other() {
    meets(MADE, "page({ n: 2 })", "10");
    meets(MADE, "box().text.length", "2");
}

/// An object that may change keeps the lock, held by a function as by the constant itself.
#[test]
fn a_function_with_an_object_that_may_change_is_read_with_the_lock() {
    let declared = "class Count {\n  n = 0;\n}\n\
                    function counter(): () => number {\n  const c = new Count();\n  return () => ++c.n;\n}\n\
                    const next = counter();";
    let source = MEET
        .replace("DECLARED", declared)
        .replace("USE", "next()")
        .replace("10_000", "300");
    let out = said(&source, &[]);
    assert!(out.contains("alone"), "{out}");
}

/// Eight tasks on four workers keep the object the function gives them, and the last is the constant's.
#[test]
fn no_count_of_an_object_a_function_captured_is_lost() {
    let work = "function keep<T>(x: T): T {
  return x;
}
async function work(k: number): Promise<number> {
  let s = 0;
  const kept: Box[] = [];
  for (let i = 0; i < 20000; i++) {
    const b = keep(box());
    kept[i % 7] = b;
    s += b.text.length + page({ n: 0 });
    if (i % 64 === 0) {
      await yieldNow();
    }
  }
  return s + kept.length + k;
}
async function main() {
  const tasks: Promise<number>[] = [];
  for (let w: i64 = 0; w < 8; w++) {
    tasks.push(spawn(work(w as number), { worker: w % 4 }));
  }
  console.log((await Promise.all(tasks)).join(\" \"), box().text);
}
main();
";
    let source = format!("{MADE}{work}");
    for _ in 0..3 {
        let (said, _) = checked(&source, &[]);
        assert_eq!(
            said,
            "160007 160008 160009 160010 160011 160012 160013 160014 a2"
        );
    }
    let (_, told) = checked(&source, &[("VELT_RC_STATS", "1")]);
    let (made, freed) = blocks(&told);
    assert_eq!(made, freed, "{told}");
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

/// A tree whose two sides are one and the same, sixty times over: walked for each way to it, it would be
/// walked for years.
#[test]
fn an_object_that_others_share_is_walked_once() {
    meets(
        &format!("{TREE}const root = deep(60, false);"),
        "root.f()",
        "60",
    );
}

/// A chain in the first of two fields of its class, which a walk goes into one call for each: one of a hundred
/// is free, and one of a hundred thousand keeps the lock, and its program runs.
#[test]
fn a_chain_too_deep_to_walk_is_read_with_the_lock() {
    meets(
        &format!("{TREE}const root = deep(100, true);"),
        "root.f()",
        "100",
    );
    let source = MEET
        .replace(
            "DECLARED",
            &format!("{TREE}const root = deep(100_000, true);"),
        )
        .replace("USE", "root.f()")
        .replace("10_000", "300");
    let out = said(&source, &[]);
    assert!(out.contains("alone 100000"), "{out}");
}

/// A tree `n` levels deep, whose two sides are the same one, or whose right ones are empty.
const TREE: &str = "class Tree {
  readonly left: Tree | null;
  readonly right: Tree | null;
  readonly f: () => number;
  constructor(left: Tree | null, right: Tree | null, f: () => number) {
    this.left = left;
    this.right = right;
    this.f = f;
  }
}
function deep(n: number, chain: boolean): Tree {
  let t = new Tree(null, null, () => n);
  for (let i = 1; i <= n; i++) {
    const x = t;
    t = new Tree(x, chain ? null : x, () => i);
  }
  return t;
}
";

/// What else holds an object when its constant is made, a variable and a list of the module, a task that waits,
/// gives its reference back later, when the object already lasts; and a task that is sent one has the
/// constant's own.
#[test]
fn an_object_held_elsewhere_before_it_lasts_is_whole() {
    let source = "class Node {
  readonly text: string;
  readonly next: Node | null;
  constructor(text: string, next: Node | null) {
    this.text = text;
    this.next = next;
  }
}
let also: Node | null = null;
const list: (Node | null)[] = [];
const go = new Atomic<i32>(0);
async function waits(n: Node): Promise<number> {
  const mine: Node[] = [n, n];
  while (go.load() === 0) {
    await yieldNow();
  }
  return mine[1].text.length + mine.length;
}
const early: Promise<number>[] = [];
function make(): Node {
  const inner = new Node(\"inner\" + process.argv.length, null);
  const made = new Node(\"made\" + process.argv.length, inner);
  also = made;
  for (let i = 0; i < 50; i++) {
    list.push(i % 2 === 0 ? made : inner);
  }
  for (let i: i64 = 0; i < 4; i++) {
    early.push(spawn(waits(made), { worker: i }));
  }
  return made;
}
const kept = make();
async function work(k: number, sent: Node): Promise<number> {
  let s = 0;
  const own: Node[] = [];
  for (let i = 0; i < 5000; i++) {
    const n = i % 2 === 0 ? kept : kept.next!;
    own[i % 5] = n;
    s += n.text.length + (sent === kept ? 1 : 0);
    if (i % 64 === 0) {
      await yieldNow();
    }
  }
  return s + k;
}
async function main() {
  go.store(1);
  const tasks: Promise<number>[] = [];
  for (let w: i64 = 0; w < 8; w++) {
    tasks.push(spawn(work(w as number, kept), { worker: w % 4 }));
  }
  also = null;
  while (list.length > 0) {
    list.pop();
  }
  console.log((await Promise.all(tasks)).join(\" \"), (await Promise.all(early)).join(\" \"));
  console.log(kept.text, kept.next!.text);
}
main();
";
    let wanted = "32500 32501 32502 32503 32504 32505 32506 32507 7 7 7 7\nmade2 inner2";
    for _ in 0..3 {
        assert_eq!(checked(source, &[]).0, wanted);
    }
    // With the leak counters on nothing lasts, and what is sent is copied.
    let (_, told) = checked(source, &[("VELT_RC_STATS", "1")]);
    let (made, freed) = blocks(&told);
    assert_eq!(made, freed, "{told}");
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

/// Lists nobody writes in a field, of a class and of those around it, and what a generic class holds: the walk knows
/// what it is in each object.
#[test]
fn tasks_that_read_lists_and_what_generic_classes_hold_run_beside_each_other() {
    let list = "class B {\n  readonly all: number[] = [2];\n}\nclass D extends B {}\nclass E extends B {}\n\
                const d = new D();\nconst e: B = new E();";
    meets(list, "d.all.length + e.all.length", "2");
    let generic = "type Given<T> = { kind: \"one\"; of: T } | { kind: \"all\"; list: T[] };
class Foo {
  readonly n: number;
  constructor(n: number) {
    this.n = n;
  }
}
class Pages<T> {
  readonly given: Given<T> | null;
  readonly first: T;
  constructor(given: Given<T> | null, first: T) {
    this.given = given;
    this.first = first;
  }
}
const n = process.argv.length;
const foos = new Pages<Foo>({ kind: \"all\", list: [new Foo(n), new Foo(3)] }, new Foo(4));
const texts = new Pages<string>({ kind: \"one\", of: \"a\" + n }, \"b\");
function told<T>(p: Pages<T>, as: (x: T) => number): number {
  const g = p.given;
  return as(p.first) + (g === null ? 0 : g.kind === \"one\" ? as(g.of) : as(g.list[1]));
}";
    meets(
        generic,
        "told(foos, (f) => f.n) + told(texts, (t) => t.length)",
        "10",
    );
}

/// What a server's own code writes of `Headers`, a URL, its query and a printed object is no list of the
/// program's: a list of objects with a `string[]` each is still read without the lock.
#[test]
fn tasks_that_read_lists_of_texts_beside_a_server_s_own_run_beside_each_other() {
    let items = "type Item = { id: number; tags: string[] };
function makeItems(): Item[] {
  const out: Item[] = [];
  for (let i = 0; i < 60; i++) {
    out.push({ id: i, tags: [\"new\", `t${i}`] });
  }
  return out;
}
const ITEMS: Item[] = makeItems();
function page(items: readonly Item[]): number {
  let n = 0;
  for (const it of items) {
    n += it.tags.join(\", \").length;
  }
  return n;
}
function server(): string {
  const h = new Headers({ a: \"1\" });
  h.append(\"a\", \"2\");
  h.set(\"b\", \"3\");
  h.delete(\"b\");
  const u = new URL(\"../c?x=1&y=2\", \"http://h/a/b\");
  u.searchParams.append(\"z\", \"3\");
  return `${h.get(\"a\")} ${u.pathname} ${[...u.searchParams.keys()].join()}`;
}
console.error({ text: server(), list: [\"x\".repeat(90), \"y\"] });";
    meets(items, "`${page(ITEMS)} ${server()}`", "470 1, 2 /c x,y,z");
}

/// Objects of an object type that the program compares, so that they are counted, in a list and as a tree.
#[test]
fn tasks_that_read_objects_of_an_object_type_run_beside_each_other() {
    let declared = "type Item = { text: string; items: Item[] };
const n = process.argv.length;
const items: Item[] = [{ text: \"a\" + n, items: [{ text: \"b\", items: [] }] }, { text: \"c\", items: [] }];
function same(x: Item, y: Item): boolean {
  return x === y;
}
function size(i: Item): number {
  let s = i.text.length;
  for (const x of i.items) {
    s += size(x);
  }
  return s;
}
const first = (): Item => items[0];";
    meets(
        declared,
        "size(first()) + (same(first(), items[0]) ? 1 : 0)",
        "4",
    );
}

/// A constant that is a view of another object, a proxy, or an object with keys its type does not have: what it
/// shows is not its own, so that it is read with the lock. One of the same type without that lasts.
#[test]
fn a_view_a_proxy_and_an_object_with_more_keys_are_read_with_the_lock() {
    let shape = "type Shape = { name: string; n: number };\nconst n = process.argv.length;\n";
    let each = [
        ("const c = ([`a${n}`, 5] as any) as string[];", "c[0].length", "a view as a list"),
        ("const c = ([`a${n}`, { name: \"b\", n }] as any) as [string, Shape];", "c[0].length", "a view as a tuple"),
        ("const c = { name: \"a\", n, more: `b${n}` } as any as Shape;", "c.name.length + Object.keys(c).length", "more keys"),
        ("const c = new Proxy<Shape>({ name: \"a\", n }, { get: (t: any, k: any) => t[k] });", "c.name.length", "a proxy"),
        ("class Box {\n  readonly all: string[];\n  constructor(all: string[]) {\n    this.all = all;\n  }\n}\nconst c = new Box(([`a${n}`, 5] as any) as string[]);", "c.all[0].length", "a view in an object"),
        ("const c: Shape[] = [{ name: \"a\", n }, { name: \"b\", n, more: `b${n}` } as any as Shape];", "c[1].name.length + Object.keys(c[1]).length", "more keys in a list"),
    ];
    std::thread::scope(|all| {
        for (declared, used, what) in each {
            all.spawn(move || {
                let source = super::MEET
                    .replace("DECLARED", &format!("{shape}{declared}"))
                    .replace("USE", used)
                    .replace("10_000", "300");
                let out = super::said(&source, &[]);
                assert!(out.contains("alone"), "{what}: {out}");
            });
        }
    });
}
