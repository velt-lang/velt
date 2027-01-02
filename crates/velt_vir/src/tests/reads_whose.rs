//! In which programs readers of an `RwLock` take turns, as a `read` changes an object that may be of the code
//! outside every read, and nothing tells whose it is (lower/rw_calls/whose.rs); in every other one they
//! run beside each other. One program a form: one that takes turns hides all others in it.

use super::counted_seed::{lower, reads, writes};

const HEAD: &str = "class Node { id: number; constructor(id: number) { this.id = id; } }
class Store { nodes: Node[] = [new Node(1), new Node(2)]; }
class Hold { n: Node | null = null; put(n: Node): void { this.n = n; } }
interface Box { put(n: Node): void; }
class Box1 implements Box { n: Node | null = null; put(n: Node): void { this.n = n; } }
class Box2 implements Box { all: Node[] = []; put(n: Node): void { this.all.push(n); } }
interface Runs { run(f: () => Node): void; list(l: Hold[], n: Node): void; each(f: (h: Hold) => void): void; }
class Runs1 implements Runs { n: Node | null = null; run(f: () => Node): void { this.n = f(); } list(l: Hold[], n: Node): void { l[0]!.n = n; } each(f: (h: Hold) => void): void { f(new Hold()); } }
type Row = { node: Node; rank: number };
function fresh(hs: Hold[], n: Node): Hold { const h = new Hold(); h.n = n; return hs.length > 9 ? hs[0]! : h; }
function first(hs: Hold[]): Hold { const h = hs[0]!; return h; }
function or(x: Hold | null, y: Hold): Hold { return x ?? y; }
function pair(h: Hold): [Hold, number] { return [h, 1]; }
function twins(h: Hold): Hold[] { return [h, h]; }
function set(hs: Hold[], n: Node): void { hs[0]!.n = n; }
function rank(rows: Row[]): void { for (const r of rows) r.rank++; }
class Count { n = 0; last: Node | null = null; rows(ns: Node[]): void { const l = [ns[0]!, ...ns]; this.n = l.length; } }
function tally(s: Store, c: Count): number { const l: Node[] = []; for (const x of s.nodes) l.push(x); c.n += l.length; return l.length; }
function pick(s: Store, c: Count): Node { c.n++; return s.nodes[1]!; }
function pairs(x: Node, c: Count): number { const l = [x, x]; c.n++; return l.length; }
function some<T extends { n: number }>(s: Store, c: T): number { const l = [s.nodes[0]!]; c.n++; return l.length; }
function table(s: Store, title: string): string { const rows: Row[] = []; for (const n of s.nodes) rows.push({ node: n, rank: 0 }); rows.sort((a, b) => a.node.id - b.node.id); rank(rows); return title + rows.map((r) => r.rank).join(); }
class Given { constructor(h: Hold, n: Node) { h.n = n; } }
class Held { constructor(public h: Hold, n: Node) { this.h.n = n; } }
class Derived extends Held { z = 1; constructor(h: Hold, n: Node) { super(h, n); this.z = 2; } }
class Base { constructor(public h: Hold, public n: Node) {} }
class Inits extends Base { z: Node = this.h.n = this.n; }
class Plain { z = 1; rows: Row[] = []; constructor(public h: Hold, n: Node) { this.rows = [{ node: n, rank: 1 }]; } }
class Steps { constructor(public h: Hold, public n: Node) {} *[Symbol.iterator](): Generator<number> { this.h.n = this.n; yield 1; } }
class Other { n: Node | null = null; m = 1; }
function into(h: Hold | Other, n: Node): void { h.n = n; }
function* taker(h: Hold): Generator<number, void, Node> { while (true) { h.n = yield 1; } }
function* echo(h: Hold): Generator<Node, void, number> { const n = yield h.n!; if (n > 0) yield h.n!; }
function* walk(h: Hold, n: Node): Generator<number> { h.n = n; yield 1; h.n = null; yield 2; }
";

/// Do readers of the program's lock run beside each other, where its `read` runs `read`?
fn shares(read: &str) -> bool {
    let src = format!(
        "{HEAD}function main() {{
  const c = new Node(7);
  const hs: Hold[] = [new Hold(), new Hold()];
  const bs: Box[] = [new Box1(), new Box2()];
  const rs: Runs = new Runs1();
  const m = new Map<string, Hold>([[\"a\", hs[0]!]]);
  const t = new Count();
  const ids: number[] = [];
  const many = hs.length > 1;
  const tk = taker(hs[0]!), ec = echo(hs[0]!);
  const lk = new RwLock<Store>(new Store());
  console.log(lk.read((g) => {{ {read} return g.nodes.length; }}));
  console.log(hs.length + bs.length + m.size + t.n + ids.length);
  rs.run(() => c);
}}
"
    );
    let (v, _, _) = lower(&src, None);
    reads(&v) && !writes(&v)
}

#[test]
fn readers_take_turns_where_an_object_may_be_either_sides() {
    let found: Vec<&str> = [
        "const b: Box = many ? bs[0]! : new Box1(); b.put(c);",
        "const h = many ? hs[0]! : new Hold(); h.n = c;",
        "let b: Box = bs[0]!; b.put(c); b = new Box1(); b.put(c);",
        "const l: Box[] = [new Box1()]; l.push(bs[0]!); l[1]!.put(c);",
        "const o = { a: { h: hs[0]! } }; set([o.a.h], c);",
        "const l = [hs[0]!]; set(l, c);",
        "rs.list([hs[0]!], c);",
        "const h = fresh(hs, c); h.n = c;",
        "const h = or(hs[0]!, new Hold()); h.n = c;",
        "const p = pair(hs[0]!); p[0].n = c;",
        "const t = twins(hs[0]!); set(t, c);",
        "const t = Array.from(m); t[0]![1] = new Hold(); t[0]![1].n = c;",
        "const own = new Map<string, Hold>(); own.set(\"b\", hs[0]!); own.get(\"b\")!.n = c;",
        "const f = () => hs[0]!; f().n = c;",
        "rs.run(() => c);",
        "tally(g, t);",
        "pick(g, t);",
        "pairs(g.nodes[0]!, t);",
        "some(g, t);",
        "const f0 = () => { const b: Box = many ? bs[0]! : new Box1(); b.put(c); return 1; }; const fs = [f0]; fs[0]!();",
        "for (const x of walk(hs[0]!, c)) { if (x > 0) break; }",
        "[hs[0]!, new Hold()].forEach((h) => { h.n = c; });",
        "new Given(hs[0]!, c);",
        "new Held(hs[0]!, c);",
        "new Derived(hs[0]!, c);",
        "new Inits(hs[0]!, c);",
        "for (const x of new Steps(hs[0]!, c)) ids.push(x);",
        "into(hs[0]!, c);",
        "const ys = [new Box1(), bs[1]!]; ys[1]!.put(c);",
    ]
    .into_iter()
    .filter(|read| shares(read))
    .collect();
    assert!(found.is_empty(), "these share the lock: {found:#?}");
}

#[test]
fn readers_share_where_it_is_told() {
    let found: Vec<&str> = [
        "bs[0]!.put(c); hs[0]!.n = c; m.get(\"a\")!.n = c;",
        "let b = bs[0]!; b.put(c); b = bs[1]!; b.put(c);",
        "const [p, q] = hs; p!.n = c; q!.put(c);",
        "const f0 = () => { const b: Box = bs[0]!; b.put(c); return 1; }; const fs = [f0]; fs[0]!();",
        "const h = first(hs); h.n = c; h.put(c);",
        "ids.push(g.nodes[0]!.id); t.n = g.nodes.length; console.log(table(g, \"a\"));",
        "for (const x of g.nodes.filter((n) => n.id > 1)) ids.push(x.id); console.log(JSON.stringify(g.nodes[0]!));",
        "const o = new Plain(hs[0]!, c); ids.push(o.z); const b = new Base(hs[0]!, c); ids.push(b.n.id);",
        "into(new Hold(), c);",
        "let w = g.nodes[0]!; g.nodes.forEach((n) => { w = n; }); const b: Box = new Box1(); b.put(w); b.put(w);",
        "tk.next(c); const f = (n: Node) => { tk.next(n); }; f(c); ec.next(1);",
        "hs.forEach((h) => { h.n = c; }); bs.find((b) => many)?.put(c);",
        "for (const h of m.values()) { h.n = c; }",
        "const h = new Hold(); h.n = g.nodes[0]!; h.put(g.nodes[1]!); set([h], g.nodes[0]!);",
        "const rows: Row[] = []; for (const n of g.nodes) rows.push({ node: n, rank: 0 }); rows[0]!.rank = 2; rank(rows); for (const r of rows) r.rank++;",
        "const rows: Row[] = []; g.nodes.forEach((n) => { rows.push({ node: n, rank: 0 }); }); rows[0]!.rank = 2; rank(rows);",
        "const rows = g.nodes.map((n) => ({ node: n, rank: n.id })); rank(rows); rows[0]!.rank = 1;",
        "const by = new Map<number, Row[]>(); for (const n of g.nodes) { const l = by.get(n.id) ?? []; l.push({ node: n, rank: 1 }); by.set(n.id, l); } for (const l of by.values()) rank(l);",
    ]
    .into_iter()
    .filter(|read| !shares(read))
    .collect();
    assert!(found.is_empty(), "these take turns: {found:#?}");
}
