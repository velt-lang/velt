//! Functions that never get to a worker (`ownership::local_async::confined`, #5224): a handler that
//! changes what it captured is accepted only where every way it takes is seen to end in the
//! program. One put in an object that the program reaches in another way is refused, whether or not
//! that way is found.

mod common;

use common::programs::load_src;

const DECLS: &str = r#"import { installOnWorkers } from "velt/task";
type Handler = (n: number) => Promise<string>;
type Bx = { cb: Handler | null };
const theBox: Bx = { cb: null };
const getBox = (): Bx => theBox;
function boxOf(cb: Handler | null): Bx { return { cb }; }
const newBox = (): Bx => boxOf(null);
function via(get: () => Bx, f: Handler): void { get().cb = f; }
function fill(o: { b: Bx }, get: () => Bx): void { o.b = get(); }
function* gb(b: Bx): Generator<Bx> { yield b; }
async function* agb(b: Bx): AsyncGenerator<Bx> { yield b; }
async function* ag(f: Handler): AsyncGenerator<Handler> { yield f; }
class Holder { f: Handler | null = null; set(x: Handler): void { this.f = x; } }
function wrap(tag: string): (next: Handler) => Handler {
  return (next: Handler): Handler => async (n: number): Promise<string> => tag + await next(n);
}
"#;

/// A program whose handler `h` changes `c`, with `body` after a call of it.
fn program(body: &str) -> String {
    format!(
        "{DECLS}async function main() {{
  let c = 0;
  const h: Handler = async (n) => {{ c++; return \"\" + c; }};
  await h(0);
  const box: Bx = {{ cb: null }};
  {body}
  console.log(c);
}}
main();
"
    )
}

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
fn a_function_put_where_something_else_reaches_it_is_refused() {
    let bodies = [
        // What a function value returns.
        "const get = (): Bx => box; get().cb = h; installOnWorkers(box.cb!);",
        "const get = (): Bx => box; const g: Handler = async (n) => await box.cb!(n); get().cb = h; installOnWorkers(g);",
        "const boxes = new Map<string, Bx>(); boxes.set(\"x\", box); const find = (k: string): Bx => boxes.get(k)!; find(\"x\").cb = h; installOnWorkers(boxes.get(\"x\")!.cb!);",
        "const setIt = (get: () => Bx): void => { get().cb = h; }; setIt(() => box); installOnWorkers(box.cb!);",
        "const get = (): (() => Bx) => () => box; get()().cb = h; installOnWorkers(box.cb!);",
        "const l: Handler[] = []; const get = (): Handler[] => l; get().push(h); installOnWorkers(l[0]);",
        "const k = new Holder(); const get = (): Holder => k; get().set(h); installOnWorkers(k.f!);",
        // A module variable's object, by a function.
        "getBox().cb = h; installOnWorkers(theBox.cb!);",
        "const get = (): Bx => theBox; const l = get(); l.cb = h; installOnWorkers(theBox.cb!);",
        "via(() => theBox, h); installOnWorkers(theBox.cb!);",
        // Generators and async functions.
        "for (const b of gb(box)) b.cb = h; installOnWorkers(box.cb!);",
        "for await (const b of agb(box)) b.cb = h; installOnWorkers(box.cb!);",
        "const get = async (): Promise<Bx> => box; (await get()).cb = h; installOnWorkers(box.cb!);",
        "let g: Handler = async (n) => \"y\"; for await (const x of ag(h)) g = x; installOnWorkers(g);",
        // A collection that shows nothing of what it holds in its fields.
        "const k = {}; const w = new WeakMap<object, Handler>(); w.set(k, h); installOnWorkers(w.get(k)!);",
        // Another's object, put in this one's by a function or a closure.
        "const o = { b: boxOf(null) }; fill(o, () => box); o.b.cb = h; installOnWorkers(box.cb!);",
        "let o: Bx = boxOf(null); const swap = (): void => { o = getBox(); }; swap(); o.cb = h; installOnWorkers(theBox.cb!);",
        // A caught error's.
        "class E extends Error { constructor(readonly b: Bx) { super(\"e\"); } } try { throw new E(box); } catch (e) { if (e instanceof E) e.b.cb = h; } installOnWorkers(box.cb!);",
    ];
    // The workers run what is installed: one that nothing runs changes nothing.
    let run = |b: &str| {
        let kept = b.replacen("installOnWorkers(", "const inst = installOnWorkers(", 1);
        format!("{kept} await inst.spawnOn(0, async (f: Handler): Promise<string> => await f(1));")
    };
    check(true, bodies.into_iter().map(|b| (b, program(&run(b)))));
}

#[test]
fn a_function_that_stays_where_it_is_made_is_accepted() {
    let other = "installOnWorkers(async (n: number): Promise<string> => \"other\" + n);";
    let bodies = [
        // Called through what a function returns, given a new object.
        "console.log(await wrap(\"a\")(h)(1));",
        "const f = wrap(\"a\")(h); console.log(await f(1));",
        // Put in objects made here.
        "box.cb = h; console.log(await box.cb!(1));",
        "const b = boxOf(h); console.log(await b.cb!(1));",
        "const b = newBox(); b.cb = h; console.log(await b.cb!(1));",
        "const all: Handler[] = [h]; all.push(h); for (const f of all) console.log(await f(1));",
        "const k = new Holder(); k.set(h); console.log(await k.f!(1));",
    ];
    check(
        false,
        bodies
            .into_iter()
            .map(|b| (b, program(&format!("{other} {b}")))),
    );
}
