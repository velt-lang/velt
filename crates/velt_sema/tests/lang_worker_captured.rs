//! What a handler installed on the workers captured, changed by the program after the install
//! (`ownership::local_async::worker_captured`, #7376): refused whichever name and place the change
//! is made through, and accepted where it is shown to be made before.

mod common;

use common::programs::load_src;

const DECLS: &str = r#"import { installOnWorkers } from "velt/task";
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

/// Fails with each of `programs` that is refused, or, with `refused`, accepted.
fn check(refused: bool, programs: impl Iterator<Item = (&'static str, String)>) {
    let programs: Vec<_> = programs.collect();
    let wrong = |(body, src): &(&str, String)| {
        let mut l = load_src(src);
        // The class the loader gives the program's own modules.
        let own = l.modules.iter_mut().filter(|m| !m.is_std);
        own.for_each(|m| m.worker_class = velt_sema::WorkerClass::App);
        let (_, d) = l.check();
        let right = match refused {
            true => d
                .iter()
                .any(|d| d.is_error() && l.render(&vec![d.clone()]).contains("each worker")),
            false => !d.iter().any(|d| d.is_error()),
        };
        (!right).then(|| format!("WRONG {body}\n{}\n", l.render(&d)))
    };
    // A few at a time: each checks a program of its own.
    let wrong: Vec<String> = std::thread::scope(|s| {
        let parts = programs.chunks(programs.len().div_ceil(4));
        let runs: Vec<_> = parts
            .map(|p| s.spawn(move || p.iter().filter_map(wrong).collect::<Vec<_>>()))
            .collect();
        (runs.into_iter()).flat_map(|r| r.join().unwrap()).collect()
    });
    assert!(wrong.is_empty(), "\n{}", wrong.concat());
}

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
        "const app = new Items(); installOnWorkers(async (n: number) => { for (const x of app.all()) x.v++; return \"\"; });",
        "const app = new Items(); installOnWorkers(async (n: number) => { for (const x of app.each()) x.v++; return \"\"; });",
        "const app = new Items(); installOnWorkers(async (n: number) => { app.weak((c) => { c.deref()!.add(); }); return \"\"; });",
        "const c: Cfg = { v: 1 }; const bump = (p: string): string => { c.v++; return p; }; await serveApp(bump);",
        "const app = new Items(); const w = new WeakRef(app); installOnWorkers(async (n: number) => \"\" + w.deref()!.list.length); app.add();",
        "let c = 0; const h: Handler = async (n) => { c++; return \"\" + c; }; let g: Handler = async (n) => \"y\"; new Set([h]).forEach((x) => { g = x; }); installOnWorkers(g);",
        "const c = { v: 1, set(n: number): void { this.v = n; } }; installOnWorkers(async (n: number) => \"\" + c.v); c.set(2);",
        "const c = { v: 1, set(n: number): void { this.v = n; } }; installOnWorkers(async (n: number) => \"\" + c.v); c.v = 2;",
        "const app = new Onion<Cfg>(() => ({ v: 1 })); app.around(async (c, next) => { c.n++; return await next(c); }); app.get(async (c) => \"\" + c.n); const h = app.handler(); installOnWorkers((n: number) => h(n)); app.around(async (c, next) => await next(c));",
        "const app = new Onion<Cfg>(() => ({ v: 1 })); app.around(async (c, next) => { c.n++; return await next(c); }); app.get(async (c) => \"\" + c.n); const h = app.handler(); const give = (f: (a: Onion<Cfg>) => void): void => f(app); const late = (): void => give((a) => { a.arounds.pop(); }); setTimeout(() => late(), 0); installOnWorkers((n: number) => h(n));",
        "const app = new Onion<Cfg>(() => ({ v: 1 })); app.around(async (c, next) => { c.n++; return await next(c); }); app.get(async (c) => \"\" + c.n); const h = app.handler(); const go = (): void => { installOnWorkers((n: number) => h(n)); }; const gos = [go]; gos[0](); app.around(async (c, next) => await next(c));",
        "const box = new Onion<Cfg>(() => ({ v: 1 })); const names: string[] = [\"a\"]; const add = (n: string): void => { names.push(n); }; const kept: (() => void)[] = []; kept.push(() => add(\"b\")); installOnWorkers(async (n: number) => names[0]); for (const k of kept) k(); box.around(async (c, next) => await next(c));",
        "const run = async () => { installOnWorkers(handlerOf(all[0])); }; const c: Cfg = { v: 1 }; keep(c); await run(); c.v = 2;",
        "const box: Cfg[] = []; const run = async () => { installOnWorkers(handlerOf(box[0])); }; const c: Cfg = { v: 1 }; box.push(c); await run(); c.v = 2;",
        "await with1(async (c) => { installOnWorkers(async (n: number) => \"\" + c.v); });",
        "installOnWorkers(async (n: number) => \"\" + shared1.v); try { throw new Failed(shared1); } catch (e) { if (e instanceof Failed) e.cfg.v = 2; }",
        "const c: Cfg = { v: 1 }; installOnWorkers(async (n: number) => { try { throw new Failed(c); } catch (e) { if (e instanceof Failed) e.cfg.v++; } return \"\" + c.v; });",
        "const c: Cfg = { v: 1 }; installOnWorkers(async (n: number) => { try { fail(c); } catch (e) { if (e instanceof Failed) e.cfg.v++; } return \"\" + c.v; });",
        "const c: Cfg = { v: 1 }; installOnWorkers(async (n: number) => { function* each() { yield c; } for (const x of each()) x.v++; return \"\" + c.v; });",
        "const c: Cfg = { v: 1 }; installOnWorkers(async (n: number) => { const k = {}; const m = new WeakMap<object, Cfg>(); m.set(k, c); m.get(k)!.v++; return \"\" + c.v; });",
        "const c: Cfg = { v: 1 }; installOnWorkers(async (n: number) => { const k = {}; const m = new WeakMap<object, Cfg>(); m.set(k, c); const x = m.get(k); if (x) x.v++; return \"\" + c.v; });",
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
        // A variable that only held what is installed: another value in it changes nothing there.
        "[h].forEach(reg); installOnWorkers(got!);",
        "let g: H = h; installOnWorkers(g); g = async (n) => \"other\";",
    ];
    check(false, bodies.iter().map(|&b| (b, at_module_level(b))));
}
