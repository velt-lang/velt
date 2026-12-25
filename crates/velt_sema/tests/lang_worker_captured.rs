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
function start(c: Cfg): void { installOnWorkers(async (n: number) => "" + c.v); }
function handlerOf(c: Cfg): Handler { return async (n: number) => "" + c.v; }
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
        "const app = new App(); const c: Cfg = { v: 1 }; app.use(c); const h = app.handler(); installOnWorkers(h); c.v = 2;",
        "start(shared1); shared1.v = 2;",
        "await with1(async (c) => { installOnWorkers(async (n: number) => \"\" + c.v); });",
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
        "const app = new App(); app.use({ v: 1 }); installOnWorkers(app.handler()); console.log(app.cfgs.length);",
    ];
    check(false, bodies.into_iter().map(|b| (b, program(b))));
}
