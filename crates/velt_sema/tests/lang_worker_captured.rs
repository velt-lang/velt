//! What a handler installed on the workers captured, changed by the program after the install
//! (`ownership::local_async::worker_captured`, #7376): refused whichever name and place the change
//! is made through, and accepted where it is shown to be made before.

mod common;

use common::installs::check;

const DECLS: &str = r#"import { installOnWorkers } from "velt/task";
import { BTreeMap } from "velt/collections";
interface Store { get(k: string): number; set(k: string, v: number): void; }
class Mem implements Store {
  vals = new Map<string, number>([["a", 1]]);
  get(k: string): number { return this.vals.get(k) ?? 0; }
  set(k: string, v: number): void { this.vals.set(k, v); }
}
interface Speaks { say(): string; }
function changer(t: C): () => number { return () => { t.v += 1; return t.v; }; }
class Loud implements Speaks { say(): string { return "a"; } }
async function speaker<S extends Speaks>(s: S): Promise<(c: WebCtx<Cfg>) => Promise<string>> { return async (c: WebCtx<Cfg>) => s.say() + c.vars.v; }
class Mid<V> {
  added: { route: WebRoute<V> }[] = [];
  arounds: ((c: WebCtx<V>, next: WebRoute<V>) => Promise<string>)[] = [];
  vars: () => V;
  constructor(vars: () => V) { this.vars = vars; }
  get(route: WebRoute<V>): void { this.added.push({ route }); }
  around(m: (c: WebCtx<V>, next: WebRoute<V>) => Promise<string>): void { this.arounds.push(m); }
  handler(): Handler {
    let run = this.added[0].route;
    for (const m of this.arounds) { const inner = run; run = async (c: WebCtx<V>) => await m(c, inner); }
    const done = run; const vars = this.vars;
    return async (n: number) => this.added.length > 0 ? await done(new WebCtx<V>(vars())) : "";
  }
}
function addTo<K, V>(m: Map<K, V>, k: K, v: V): void { m.set(k, v); }
function fillWith<M extends Map<string, number>>(m: M): void { m.set("z", 9); }
function fillStore(s: Store): void { s.set("z", 9); }
function fillAny<S extends Store>(s: S): void { s.set("z", 9); }
type Handler = (n: number) => Promise<string>;
type Cfg = { v: number };
class C { v: number = 1; set(v: number): void { this.v = v; } get(): number { return this.v; } }
class Bus {
  fs: ((v: number) => void)[] = [];
  on(f: (v: number) => void): void { this.fs.push(f); }
  emit(v: number): void { for (const f of this.fs) f(v); }
}
class Server {
  cfg: Cfg = { v: 1 };
  start(): void { installOnWorkers(async (n: number) => "" + this.cfg.v); }
  change(v: number): void { this.cfg.v = v; }
}
class App {
  cfgs: Cfg[] = [];
  use(c: Cfg): void { this.cfgs.push(c); }
  handler(): Handler { return async (n: number) => "" + this.cfgs.length; }
}
const all: Cfg[] = [];
const shared1: Cfg = { v: 1 };
function set(c: Cfg): void { c.v = 2; }
async function setLater(c: Cfg): Promise<void> { await Promise.resolve(1); c.v = 2; }
function read(c: Cfg): number { return c.v; }
function keep(c: Cfg): void { all.push(c); }
function put(list: Cfg[], c: Cfg): void { list.push(c); }
class Ctx { n: number = 0; }
type Route = (c: Ctx) => Promise<string>;
class Router {
  added: { route: Route; at: number }[] = [];
  get(route: Route): Router {
    this.added.push({ route: (c: Ctx): Promise<string> => route(c), at: this.added.length });
    return this;
  }
  mount(sub: Router): void {
    for (const a of sub.added) this.added.push({ route: (c: Ctx) => a.route(c), at: a.at });
  }
  handler(): Handler {
    const all = this.added;
    return async (n: number) => { const c = new Ctx(); for (const a of all) await a.route(c); return "" + c.n; };
  }
}
interface Keeper { keep(list: Cfg[], c: Cfg): void; }
class AnyCtx { vars: any = null; n: number = 0; }
type AnyRoute = (c: AnyCtx) => Promise<string>;
class AnyApp {
  added: { route: AnyRoute }[] = [];
  on(route: AnyRoute): void { this.added.push({ route: (c: AnyCtx): Promise<string> => route(c) }); }
  handler(): Handler { const t = this.added.slice(); return async (n: number) => await t[0].route(new AnyCtx()); }
}
type Around = (c: Ctx, next: Route) => Promise<string>;
function wrap(m: Around, next: Route): Route { return async (c: Ctx) => await m(c, next); }
class Onion<V> {
  routes: { route: Route }[] = [];
  arounds: Around[] = [];
  vars: () => V;
  constructor(vars: () => V) { this.vars = vars; }
  get(route: Route): void { this.routes.push({ route: (c: Ctx): Promise<string> => route(c) }); }
  around(m: Around): void { this.arounds.push(m); }
  handler(): Handler {
    let inner = this.routes[0].route;
    for (const m of this.arounds) inner = wrap(m, inner);
    const vars = this.vars;
    return async (n: number) => { vars(); const c = new Ctx(); return await inner(c); };
  }
}
class WebCtx<V> { names: string[] = []; vars: V; constructor(vars: V) { this.vars = vars; } }
type WebRoute<V> = (c: WebCtx<V>) => Promise<string>;
class Web<V> {
  added: { route: WebRoute<V>; name: string }[] = [];
  names: string[] = [];
  vars: () => V;
  constructor(vars: () => V) { this.vars = vars; }
  get(route: WebRoute<V>): Web<V> {
    this.added.push({ route: (c: WebCtx<V>): Promise<string> => route(c), name: "a" });
    return this;
  }
  handler(): Handler {
    const added = this.added.slice();
    const vars = this.vars;
    return async (n: number) => await added[0].route(new WebCtx<V>(vars()));
  }
}
class Res { sent: boolean = false; fail(): void { this.sent = true; } }
async function guard(f: () => Promise<void>): Promise<void> { await f(); }
function connection(h: (r: Res) => Promise<void>): Handler {
  return async (n: number) => {
    const res = new Res();
    try { await guard(async () => await h(res)); } catch (e) { res.fail(); }
    return "" + res.sent;
  };
}
class Items {
  list: Cfg[] = [{ v: 0 }];
  *all(): Generator<Cfg> { yield* this.list; }
  *each(): Generator<Cfg> { for (const c of this.list) yield c; }
  weak(f: (c: WeakRef<Items>) => void): void { f(new WeakRef(this)); }
  add(): void { this.list.push({ v: 1 }); }
}
async function it(name: string, f: () => Promise<void>): Promise<void> { await f(); }
async function serveApp(render: (p: string) => string): Promise<void> { installOnWorkers(async (n: number) => render("" + n)); }
function startLater(c: Cfg): void { c.v = 5; start(c); }
function start(c: Cfg): void { installOnWorkers(async (n: number) => "" + c.v); }
function handlerOf(c: Cfg): Handler { return async (n: number) => "" + c.v; }
class Counter {
  count = 0;
  onChange(): (n: number) => void { return (n: number) => { this.count += n; }; }
  around(h: Handler): Handler { return async (n: number) => { this.count++; return await h(n); }; }
}
class Failed extends Error { constructor(readonly cfg: Cfg) { super("failed"); } }
function fail(c: Cfg): void { throw new Failed(c); }
function failFor(c: Cfg): void { if (c.v > 0) fail(c); }
async function with1(f: (c: Cfg) => Promise<void>): Promise<void> { const c: Cfg = { v: 1 }; await f(c); c.v = 2; }
"#;

/// A program that does `body` in `main`.
fn program(body: &str) -> String {
    format!("{DECLS}async function main() {{\n  {body}\n}}\nmain();\n")
}

const INSTALL: &str = "const cfg: Cfg = { v: 1 }; const h: Handler = async (n) => \"\" + cfg.v;";

#[test]
fn a_change_after_the_install_is_refused() {
    let bodies = [
        "installOnWorkers(h); cfg.v = 2;",
        "installOnWorkers(h); const c2 = cfg; c2.v = 2;",
        "const c2 = cfg; installOnWorkers(h); c2.v = 2;",
        "installOnWorkers(h); [cfg].forEach((c) => { c.v = 2; });",
        "installOnWorkers(h); set(cfg);",
        "installOnWorkers(h); const a: any = cfg; a.v = 2;",
        "installOnWorkers(h); setTimeout(() => { cfg.v = 2; }, 0);",
        "setTimeout(() => { cfg.v = 2; }, 0); installOnWorkers(h);",
        "const fs: (() => void)[] = []; fs.push(() => { cfg.v = 2; }); installOnWorkers(h); for (const f of fs) f();",
        "const m = new Map<string, () => void>(); m.set(\"a\", () => { cfg.v = 2; }); installOnWorkers(h); m.get(\"a\")!();",
        "const bus = new Bus(); bus.on((v) => { cfg.v = v; }); installOnWorkers(h); bus.emit(2);",
        "installOnWorkers(h); for (const c of [cfg]) c.v = 2;",
        "const fs: ((c: Cfg) => void)[] = []; fs.push((c) => { c.v = 2; }); installOnWorkers(h); for (const f of fs) f(cfg);",
        "const f = async (c: Cfg) => { await Promise.resolve(1); c.v = 2; }; const fs = [f]; fs[0](cfg); installOnWorkers(h);",
        "const fs: ((e: { c: Cfg }) => Promise<void>)[] = [async (e) => { await Promise.resolve(1); e.c.v = 2; }]; fs[0]({ c: cfg }); installOnWorkers(h);",
        "const later = (f: (c: Cfg) => void, c: Cfg): void => { setTimeout(() => f(c), 0); }; later((c) => { c.v = 2; }, cfg); installOnWorkers(h);",
        "const k: Keeper = { keep(l: Cfg[], c: Cfg): void { l.push(c); } }; const list: Cfg[] = []; k.keep(list, cfg); installOnWorkers(h); list[0].v = 2;",
        "installOnWorkers(h); await setLater(cfg);",
        "setLater(cfg); installOnWorkers(h);",
        "const bump = () => { cfg.v++; }; bump(); installOnWorkers(h); bump();",
        "for (let i = 0; i < 2; i++) { cfg.v = i; installOnWorkers(h); }",
        "const list: Cfg[] = []; list.push(cfg); installOnWorkers(h); list[0].v = 2;",
        "const list: Cfg[] = []; put(list, cfg); installOnWorkers(h); list[0].v = 2;",
        "keep(cfg); installOnWorkers(h); all[0].v = 2;",
        "installOnWorkers(handlerOf(cfg)); set(cfg);",
        "const g = handlerOf(cfg); installOnWorkers(g); set(cfg);",
        "start(cfg); set(cfg);",
        "const run = async () => { installOnWorkers(h); }; await run(); set(cfg);",
        "installOnWorkers(h); try { throw new Failed(cfg); } catch (e) { if (e instanceof Failed) e.cfg.v = 2; }",
        "installOnWorkers(h); try { fail(cfg); } catch (e) { if (e instanceof Failed) e.cfg.v = 2; }",
        "installOnWorkers(h); try { failFor(cfg); } catch (e) { if (e instanceof Failed) set(e.cfg); }",
        "const hs = [h, h]; for (const _ of [1, 2]) { installOnWorkers(hs.map((x) => { cfg.v++; return x; })[0]); }",
        "const m = new Map<string, () => void>([[\"a\", () => { cfg.v = 2; }]]); for (const f of m.values()) f(); installOnWorkers(h);",
    ];
    check(
        true,
        bodies
            .into_iter()
            .map(|b| (b, program(&format!("{INSTALL} {b}")))),
    );
    let bodies = [
        "const c = new C(); installOnWorkers(async (n: number) => \"\" + c.get()); const f = c.set.bind(c); f(2);",
        "const c = new C(); installOnWorkers(async (n: number) => \"\" + c.get()); c.set(2);",
        "const s = new Server(); s.start(); s.change(2);",
        "const app = new App(); installOnWorkers(app.handler()); app.use({ v: 1 });",
        "const make = (a: App): Handler => { const k = a.handler(); return k; }; const app = new App(); installOnWorkers(make(app)); app.use({ v: 1 });",
        "const app = new App(); const all: Handler[] = []; all.push(app.handler()); installOnWorkers(all[0]); app.use({ v: 1 });",
        "const app = new App(); const k = app.handler(); const pass = (h: Handler) => { installOnWorkers(h); }; pass(k); app.use({ v: 1 });",
        "const app = new App(); const c: Cfg = { v: 1 }; app.use(c); const h = app.handler(); installOnWorkers(h); c.v = 2;",
        "start(shared1); shared1.v = 2;",
        "const startFirst = (c: Cfg): void => { start(c); c.v = 5; }; const c: Cfg = { v: 1 }; startFirst(c);",
        "const app = new Router(); app.get(async (c) => \"\"); installOnWorkers(app.handler()); app.get(async (c) => \"\");",
        "const c: Cfg = { v: 1 }; const bump = (p: string): string => { c.v++; return p; }; await serveApp(bump);",
        "const app = new Items(); const w = new WeakRef(app); installOnWorkers(async (n: number) => \"\" + w.deref()!.list.length); app.add();",
        "const c = { v: 1, set(n: number): void { this.v = n; } }; installOnWorkers(async (n: number) => \"\" + c.v); c.set(2);",
        "const c = { v: 1, set(n: number): void { this.v = n; } }; installOnWorkers(async (n: number) => \"\" + c.v); c.v = 2;",
        "const app = new Onion<Cfg>(() => ({ v: 1 })); app.around(async (c, next) => { c.n++; return await next(c); }); app.get(async (c) => \"\" + c.n); const h = app.handler(); installOnWorkers((n: number) => h(n)); app.around(async (c, next) => await next(c));",
        "const app = new Onion<Cfg>(() => ({ v: 1 })); app.around(async (c, next) => { c.n++; return await next(c); }); app.get(async (c) => \"\" + c.n); const h = app.handler(); const give = (f: (a: Onion<Cfg>) => void): void => f(app); const late = (): void => give((a) => { a.arounds.pop(); }); setTimeout(() => late(), 0); installOnWorkers((n: number) => h(n));",
        "const app = new Onion<Cfg>(() => ({ v: 1 })); app.around(async (c, next) => { c.n++; return await next(c); }); app.get(async (c) => \"\" + c.n); const h = app.handler(); const go = (): void => { installOnWorkers((n: number) => h(n)); }; const gos = [go]; gos[0](); app.around(async (c, next) => await next(c));",
        "const box = new Onion<Cfg>(() => ({ v: 1 })); const names: string[] = [\"a\"]; const add = (n: string): void => { names.push(n); }; const kept: (() => void)[] = []; kept.push(() => add(\"b\")); installOnWorkers(async (n: number) => names[0]); for (const k of kept) k(); box.around(async (c, next) => await next(c));",
        "const run = async () => { installOnWorkers(handlerOf(all[0])); }; const c: Cfg = { v: 1 }; keep(c); await run(); c.v = 2;",
        "const box: Cfg[] = []; const run = async () => { installOnWorkers(handlerOf(box[0])); }; const c: Cfg = { v: 1 }; box.push(c); await run(); c.v = 2;",
        "await with1(async (c) => { installOnWorkers(async (n: number) => \"\" + c.v); });",
        "const s = new Counter(); const routes = { h: s.around(async (n: number) => \"\") }; installOnWorkers(routes.h);",
    ];
    check(true, bodies.into_iter().map(|b| (b, program(b))));
}

#[test]
fn a_change_before_the_install_or_a_read_after_it_is_accepted() {
    let bodies = [
        "set(cfg); installOnWorkers(h); console.log(read(cfg), cfg.v);",
        "const c2 = cfg; c2.v = 2; installOnWorkers(h); console.log(c2.v);",
        "await setLater(cfg); installOnWorkers(h);",
        "[cfg].forEach((c) => { c.v = 2; }); installOnWorkers(h);",
        "const bump = () => { set(cfg); }; bump(); installOnWorkers(h);",
        "installOnWorkers(h); const other: Cfg = { v: 1 }; set(other); console.log(other.v);",
        "const other: Cfg = { v: 1 }; installOnWorkers(h); set(other);",
        "installOnWorkers(h); const copy = { ...cfg }; copy.v = 2;",
        "installOnWorkers(h); const seen: number[] = []; seen.push(cfg.v);",
        "installOnWorkers(h); const res = await h(1); console.log(res);",
        "const routes = { h }; installOnWorkers(routes.h);",
        "const all = new Map<string, Handler>([[\"a\", h]]); installOnWorkers(all.get(\"a\")!);",
        "const routes = { h }; const s = new Counter(); s.onChange()(1); installOnWorkers(routes.h); console.log(s.count);",
        "const q: Handler[] = [h]; installOnWorkers(q.pop()!);",
        "const q: Handler[] = [h]; installOnWorkers(q.shift()!); console.log(q.length);",
        "const q = [h][Symbol.iterator](); installOnWorkers(q.next().value as Handler);",
        "const m = new Map<string, Handler>([[\"a\", h]]); installOnWorkers([...m.values()][0]);",
        "installOnWorkers(h); try { throw new Failed({ v: 1 }); } catch (e) { if (e instanceof Failed) e.cfg.v = 2; }",
        "installOnWorkers(h); try { fail({ v: cfg.v }); } catch (e) { if (e instanceof Failed) e.cfg.v = 2; }",
        "try { fail(cfg); } catch (e) { if (e instanceof Failed) e.cfg.v = 2; } installOnWorkers(h);",
        "installOnWorkers(h); try { fail(cfg); } catch (e) { if (e instanceof Failed) console.log(e.cfg.v, e.message); }",
    ];
    check(
        false,
        bodies
            .into_iter()
            .map(|b| (b, program(&format!("{INSTALL} {b}")))),
    );
    let bodies = [
        "for (let i = 0; i < 2; i++) { const c: Cfg = { v: 1 }; set(c); installOnWorkers(handlerOf(c)); }",
        "const a: Cfg = { v: 1 }; installOnWorkers(handlerOf(a)); const b: Cfg = { v: 1 }; set(b); installOnWorkers(handlerOf(b));",
        "const c: Cfg = { v: 1 }; startLater(c);",
        "const c: Cfg = { v: 1 }; const bump = (p: string): string => { c.v++; return p; }; console.log(bump(\"a\"), c.v);",
        "const c: Cfg = { v: 1 }; const bump = (p: string): string => { c.v++; return p; }; await serveApp((p) => p + \"!\"); console.log(bump(\"a\"));",
        "const app = new Router(); app.get(async (c) => { c.n++; return \"\"; }).get(async (c) => \"\"); installOnWorkers(app.handler());",
        "const app = new Web<number>(() => 0); app.get(async (c) => { c.names.push(\"a\"); return \"\"; }); const k = app.handler(); installOnWorkers((n: number) => k(n));",
        "await it(\"a\", async () => { const app = new Router(); app.get(async (c) => { c.n++; return \"\"; }); const h = app.handler(); installOnWorkers(h); });",
        "const api = new Router(); api.get(async (c) => { c.n++; return \"\"; }); const app = new Router(); app.mount(api); const h = app.handler(); installOnWorkers((n: number) => h(n));",
        "const app = new Onion<Cfg>(() => ({ v: 1 })); app.around(async (c, next) => { c.n++; return await next(c); }); app.get(async (c) => \"\" + c.n); const h = app.handler(); installOnWorkers((n: number) => h(n));",
        "const tests: (() => Promise<void>)[] = []; tests.push(async () => { const app = new Onion<Cfg>(() => ({ v: 1 })); app.around(async (c, next) => { c.n++; return await next(c); }); app.get(async (c) => \"\" + c.n); const h = app.handler(); console.log(await h(1)); app.get(async (c) => \"\"); }); tests.push(async () => { const app = new Onion<Cfg>(() => ({ v: 1 })); app.around(async (c, next) => { c.n++; return await next(c); }); app.get(async (c) => \"\" + c.n); const h = app.handler(); installOnWorkers((n: number) => h(n)); }); for (const t of tests) await t();",
        "const c = { v: 1, set(n: number): void { this.v = n; } }; c.set(2); installOnWorkers(async (n: number) => \"\" + c.v); console.log(c.v);",
        "const app = new AnyApp(); app.on(async (c) => { c.n++; return \"\" + c.n; }); const h = app.handler(); installOnWorkers(async (n: number) => await h(n));",
        "const read = (n: number): string => \"\" + n; const tests: (() => Promise<void>)[] = []; tests.push(async () => { const app = new App(); app.use({ v: 1 }); const h = app.handler(); installOnWorkers(async (n: number) => read(n) + await h(n)); }); tests.push(async () => { const app = new App(); const h = app.handler(); app.use({ v: 1 }); console.log(read(1), await h(1)); }); for (const t of tests) await t();",
        "const clock = (f: () => number): number => f(); const tests: (() => Promise<void>)[] = []; tests.push(async () => { const app = new App(); clock(() => 1); app.use({ v: 1 }); installOnWorkers(app.handler()); }); for (const t of tests) await t();",
        "installOnWorkers(connection(async (r) => { r.sent = true; }));",
        "const h = connection(async (r) => { r.sent = true; }); console.log(await h(1)); installOnWorkers(h);",
        "const app = new App(); app.use({ v: 1 }); installOnWorkers(app.handler()); console.log(app.cfgs.length);",
        "const app = new App(); installOnWorkers(app.handler()); const other = new App(); other.use({ v: 1 }); const k = other.handler(); console.log(await k(1)); other.use({ v: 2 });",
        "const make = (a: App): Handler => a.handler(); const app = new App(); installOnWorkers(make(app)); const other = new App(); const k = make(other); console.log(await k(1)); other.use({ v: 2 });",
    ];
    check(false, bodies.into_iter().map(|b| (b, program(b))));
}

/// A method of std's, of a class behind an interface, and one that a generic function calls.
#[test]
fn a_change_by_a_method_after_the_install_is_refused() {
    let bodies = [
        "const m = new Map<string, number>([[\"a\", 1]]); installOnWorkers(async (n: number) => \"\" + [...m].length); m.set(\"b\", 2);",
        "const m = new Map<string, number>([[\"a\", 1]]); installOnWorkers(async (n: number) => \"\" + m.size); m.delete(\"a\");",
        "const m = new Map<string, number>([[\"a\", 1]]); installOnWorkers(async (n: number) => \"\" + m.size); m.clear();",
        "const m = new BTreeMap<string, number>(); installOnWorkers(async (n: number) => \"\" + m.size); m.set(\"b\", 2);",
        "const m = new Set<string>(); installOnWorkers(async (n: number) => \"\" + m.size); m.add(\"b\");",
        "const l: number[] = [3, 1, 2]; installOnWorkers(async (n: number) => \"\" + l.length); l.push(4);",
        "const l: number[] = [3, 1, 2]; installOnWorkers(async (n: number) => \"\" + l.length); l.splice(0, 1);",
        "const l: number[] = [3, 1, 2]; installOnWorkers(async (n: number) => \"\" + l[0]); l.sort();",
        "const l: number[] = [3, 1, 2]; installOnWorkers(async (n: number) => \"\" + l[0]); l.reverse();",
        "const l: number[] = [3, 1, 2]; installOnWorkers(async (n: number) => \"\" + l[0]); l.fill(0);",
        "const m = new Map<string, number>([[\"a\", 1]]); installOnWorkers(async (n: number) => \"\" + m.size); addTo(m, \"b\", 2);",
        "const m = new Map<string, number>([[\"a\", 1]]); installOnWorkers(async (n: number) => \"\" + m.size); fillWith(m);",
        "const m = new Map<string, number>([[\"a\", 1]]); installOnWorkers(async (n: number) => \"\" + m.size); m.forEach((v, k) => { m.set(k, v + 1); });",
        "const s: Store = new Mem(); installOnWorkers(async (n: number) => \"\" + s.get(\"a\")); s.set(\"a\", 2);",
        "const s: Store = new Mem(); installOnWorkers(async (n: number) => \"\" + s.get(\"a\")); fillStore(s);",
        "const s: Store = new Mem(); installOnWorkers(async (n: number) => \"\" + s.get(\"a\")); fillAny(s);",
        "const c = new Mem(); installOnWorkers(async (n: number) => \"\" + c.get(\"a\")); fillStore(c);",
    ];
    check(true, bodies.into_iter().map(|b| (b, program(b))));
}

/// What such a method only reads, or changes before the install.
#[test]
fn a_method_that_only_reads_or_runs_before_the_install_is_accepted() {
    let bodies = [
        "const m = new Map<string, number>([[\"a\", 1]]); installOnWorkers(async (n: number) => \"\" + m.size); console.log(m.get(\"a\"), m.has(\"a\"), [...m.keys()].length, m.size);",
        "const m = new Map<string, number>([[\"a\", 1]]); m.set(\"b\", 2); addTo(m, \"c\", 3); fillWith(m); installOnWorkers(async (n: number) => \"\" + m.size);",
        "const l: number[] = [3, 1, 2]; l.push(4); l.sort(); installOnWorkers(async (n: number) => \"\" + l.length); console.log(l.slice(1).length, l.indexOf(4), l.map((x) => x + 1).length);",
        "const l: number[] = [3, 1, 2]; installOnWorkers(async (n: number) => \"\" + l.length); const own = l.slice(); own.push(5); own.sort();",
        "const s: Store = new Mem(); s.set(\"a\", 2); fillStore(s); installOnWorkers(async (n: number) => \"\" + s.get(\"a\")); console.log(s.get(\"a\"));",
        "const m = new Map<string, number>([[\"a\", 1]]); installOnWorkers(async (n: number) => \"\" + m.size); const own = new Map(m); own.set(\"b\", 2); addTo(own, \"c\", 3);",
    ];
    check(false, bodies.into_iter().map(|b| (b, program(b))));
}

/// What only a function given to `spawnOn` has is copied when that is called, and a value of a type
/// parameter is one of what bounds it.
#[test]
fn what_an_install_did_not_copy_may_change() {
    let refused = [
        "const c: Cfg = { v: 1 }; const w = installOnWorkers({ get: async (n: number): Promise<string> => \"\" + c.v }); c.v = 2; await w.spawnOn(0, async (x): Promise<string> => await x.get(1));",
    ];
    check(true, refused.into_iter().map(|b| (b, program(b))));
    let accepted = [
        "const say = await speaker(new Loud()); const app = new Mid<Cfg>(() => ({ v: 1 })); app.around(async (c, next) => { c.vars.v = 2; return await next(c); }); app.get(async (c) => \"\" + c.vars.v); app.get(say); const h = app.handler(); installOnWorkers((n: number) => h(n));",
        "const w = installOnWorkers({ n: 1 }); const c: Cfg = { v: 1 }; c.v = 2; console.log(await w.spawnOn(0, async (x): Promise<number> => c.v + x.n));",
        "const at = installOnWorkers({ n: 1 }); const f = changer(new C()); console.log(f()); const p = Promise.resolve(() => 4); console.log(await at.spawnOn(0, async (x) => (await p)()));",
        "const at = installOnWorkers({ n: 1 }); const c = new C(); const f = changer(c); console.log(f(), c.v); const run = (h: () => number) => at.spawnOn(0, async (x) => h()); console.log(await run((): number => 4));",
        "const w = installOnWorkers({ n: 1 }); const c = new C(); c.set(2); const job = async (): Promise<number> => c.get(); console.log(await w.spawnOn(0, async (x): Promise<number> => await job()));",
    ];
    check(false, accepted.into_iter().map(|b| (b, program(b))));
}
