//! What a value reaches (`ownership::local_async::{reach, put_out, thrown, worker_aliases}`, #7376):
//! a change made through a generator, an error, a weak reference or a module variable that holds a part of
//! it is a change of the value, in a handler installed on the workers and after its install.

mod common;

use common::installs::check;

const DECLS: &str = r#"import { installOnWorkers } from "velt/task";
type Handler = (n: number) => Promise<string>;
type Cfg = { v: number };
const shared1: Cfg = { v: 1 };
class Items {
  list: Cfg[] = [{ v: 0 }];
  *all(): Generator<Cfg> { yield* this.list; }
  *each(): Generator<Cfg> { for (const c of this.list) yield c; }
  weak(f: (c: WeakRef<Items>) => void): void { f(new WeakRef(this)); }
  add(): void { this.list.push({ v: 1 }); }
}
class Failed extends Error { constructor(readonly cfg: Cfg) { super("failed"); } }
function fail(c: Cfg): void { throw new Failed(c); }
"#;

/// A program that does `body` in `main`.
fn program(body: &str) -> String {
    format!("{DECLS}async function main() {{\n  {body}\n}}\nmain();\n")
}

#[test]
fn a_change_through_what_gives_the_value_back_is_refused() {
    let bodies = [
        "const app = new Items(); installOnWorkers(async (n: number) => { for (const x of app.all()) x.v++; return \"\"; });",
        "const app = new Items(); installOnWorkers(async (n: number) => { for (const x of app.each()) x.v++; return \"\"; });",
        "const app = new Items(); installOnWorkers(async (n: number) => { app.weak((c) => { c.deref()!.add(); }); return \"\"; });",
        "let c = 0; const h: Handler = async (n) => { c++; return \"\" + c; }; let g: Handler = async (n) => \"y\"; new Set([h]).forEach((x) => { g = x; }); installOnWorkers(g);",
        "installOnWorkers(async (n: number) => \"\" + shared1.v); try { throw new Failed(shared1); } catch (e) { if (e instanceof Failed) e.cfg.v = 2; }",
        "const c: Cfg = { v: 1 }; installOnWorkers(async (n: number) => { try { throw new Failed(c); } catch (e) { if (e instanceof Failed) e.cfg.v++; } return \"\" + c.v; });",
        "const c: Cfg = { v: 1 }; installOnWorkers(async (n: number) => { try { fail(c); } catch (e) { if (e instanceof Failed) e.cfg.v++; } return \"\" + c.v; });",
        "const c: Cfg = { v: 1 }; installOnWorkers(async (n: number) => { function* each() { yield c; } for (const x of each()) x.v++; return \"\" + c.v; });",
        "const c: Cfg = { v: 1 }; installOnWorkers(async (n: number) => { const k = {}; const m = new WeakMap<object, Cfg>(); m.set(k, c); m.get(k)!.v++; return \"\" + c.v; });",
        "const c: Cfg = { v: 1 }; installOnWorkers(async (n: number) => { const k = {}; const m = new WeakMap<object, Cfg>(); m.set(k, c); const x = m.get(k); if (x) x.v++; return \"\" + c.v; });",
    ];
    check(true, bodies.into_iter().map(|b| (b, program(b))));
}

#[test]
fn a_change_of_the_handlers_own_values_is_accepted() {
    let bodies = [
        "const app = new Items(); installOnWorkers(async (n: number) => { let s = 0; for (const x of app.all()) s += x.v; app.weak((c) => { s += c.deref()!.list.length; }); return \"\" + s; });",
        "installOnWorkers(async (n: number) => { const own = new Items(); for (const x of own.each()) x.v++; own.weak((c) => { c.deref()!.add(); }); return \"\" + own.list.length; });",
        "const c: Cfg = { v: 1 }; installOnWorkers(async (n: number) => { function* each() { yield { v: c.v }; } let s = 0; for (const x of each()) { x.v++; s += x.v; } return \"\" + s; });",
        "const c: Cfg = { v: 1 }; installOnWorkers(async (n: number) => { const k = {}; const m = new WeakMap<object, Cfg>(); m.set(k, { v: c.v }); m.get(k)!.v++; return \"\" + c.v; });",
        "const c: Cfg = { v: 1 }; installOnWorkers(async (n: number) => { try { fail({ v: c.v }); } catch (e) { if (e instanceof Failed) e.cfg.v++; } return \"\" + c.v; });",
    ];
    check(false, bodies.into_iter().map(|b| (b, program(b))));
}

/// Module state that a handler `h` reads, and what keeps parts of it.
const STATE: &str = r#"
import { installOnWorkers } from "velt/task";
type H = (n: number) => Promise<string>;
class Kid { v = 1; }
class Box { v = 1; kids: Kid[] = [new Kid()]; each(f: (k: Kid) => void): void { for (const k of this.kids) f(k); } }
const st = new Box();
const h: H = async (n) => `${st.v} ${st.kids[0].v}`;
let kp: Kid | null = null;
function keep(k: Kid): void { kp = k; }
function copy(k: Kid): void { const c = new Kid(); c.v = k.v; kp = c; }
let picked: Kid | null = null;
function pick(): void { picked = st.kids[0]; }
const first = st.kids[0];
let second: Kid | null = null;
const cache = new Map<string, Kid>();
function use(): void { console.log(first.v, second?.v, cache.size); }
function store(k: Kid): void { cache.set("a", k); }
class Broken extends Error { constructor(readonly box: Box) { super("broken"); } }
function fail(b: Box): void { throw new Broken(b); }
function* all(): Generator<Box> { yield st; }
function* counts(): Generator<number> { for (const k of st.kids) yield k.v; }
function* fresh(): Generator<Box> { for (const k of st.kids) yield new Box(); }
let got: H | null = null;
const reg = (x: H): void => { got = x; };
"#;

fn at_module_level(body: &str) -> String {
    format!("{STATE}{body}\nexport {{}};\n")
}

#[test]
fn a_change_of_module_state_through_what_keeps_or_yields_it_is_refused() {
    let bodies = [
        "installOnWorkers(h); st.each((k) => { kp = k; }); kp!.v = 5;",
        "installOnWorkers(h); st.kids.forEach((k) => { kp = k; }); kp!.v = 5;",
        "installOnWorkers(h); st.kids.forEach(keep); kp!.v = 5;",
        "installOnWorkers(h); keep(st.kids[0]); kp!.v = 5;",
        "installOnWorkers(h); st.each((k) => keep(k)); kp!.v = 5;",
        "installOnWorkers(h); pick(); picked!.v = 5;",
        "installOnWorkers(h); first.v = 5; use();",
        "installOnWorkers(h); try { throw new Broken(st); } catch (e) { if (e instanceof Broken) e.box.v = 5; }",
        "installOnWorkers(h); try { fail(st); } catch (e) { if (e instanceof Broken) e.box.v = 5; }",
        "const hs = [h, h]; for (const _ of [1, 2]) { installOnWorkers(hs.map((x) => { st.v++; return x; })[0]); }",
        "installOnWorkers(h); pick(); second = picked; use(); second!.v = 5;",
        "installOnWorkers(h); for (const b of all()) b.v = 5;",
        "const w: H = async (n) => { for (const b of all()) b.v = 5; return `${st.v}`; }; const i = installOnWorkers(w); await i.spawnOn(0, async (f: H): Promise<string> => await f(1));",
        "const w: H = async (n) => { function* own() { yield st; } for (const b of own()) b.v = 5; return `${st.v}`; }; const i = installOnWorkers(w); await i.spawnOn(0, async (f: H): Promise<string> => await f(1));",
    ];
    check(true, bodies.iter().map(|&b| (b, at_module_level(b))));
}

#[test]
fn a_change_of_what_only_looks_like_module_state_is_accepted() {
    let bodies = [
        "installOnWorkers(h); keep(new Kid()); kp!.v = 5;",
        "installOnWorkers(h); st.kids.forEach(copy); kp!.v = 5;",
        "installOnWorkers(h); keep(st.kids[0]); console.log(kp!.v);",
        "installOnWorkers(h); [new Kid()].forEach((k) => { kp = k; }); kp!.v = 5;",
        "store(st.kids[0]); installOnWorkers(h); store(new Kid()); cache.clear(); use();",
        "pick(); installOnWorkers(h); picked = new Kid(); picked = null; use();",
        "installOnWorkers(h); let t = 0; for (const n of counts()) t += n; t++;",
        "installOnWorkers(h); for (const b of fresh()) b.v = 5;",
        "try { fail(st); } catch (e) { if (e instanceof Broken) e.box.v = 5; } installOnWorkers(h);",
        "installOnWorkers(h); try { fail(new Box()); } catch (e) { if (e instanceof Broken) e.box.v = 5; }",
        "const hs = [h]; installOnWorkers(hs.map((x) => { st.v++; return x; })[0]);",
        "[h].forEach(reg); installOnWorkers(got!);",
        "let g: H = h; installOnWorkers(g); g = async (n) => \"other\";",
    ];
    check(false, bodies.iter().map(|&b| (b, at_module_level(b))));
}
