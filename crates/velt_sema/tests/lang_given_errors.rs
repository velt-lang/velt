//! What a program is given as an `Error`, from an `any` or a `T`, crosses to another thread as an
//! error alone (`ownership/local_async/as_error.rs`), and an error reported as uncaught, where the
//! program ends, to none (`local_async/graph/dynamic.rs`): neither takes what else the program
//! holds as `any` with it, for which it would be checked again. The process-wide round counter
//! (`velt_sema::check_rounds`) counts, so this file has one test.

mod common;

use common::programs::{err_src, ok_src};

/// `work` hands an error to a function that throws it, in a program that awaits a promise of
/// whatever a function held as `any` throws on another thread.
const GIVEN: &str = r#"
async function late(): Promise<i64> { const v = await (held as Load).load(); return v; }
type Load = { load: () => Promise<i64> };
const held: any = { load: async (): Promise<i64> => { if (Math.random() > 2.0) { throw new RangeError("late"); } return 5; } };
async function wait(): Promise<void> { await null; }
class Panel { constructor(public undo: () => Promise<void>) {} }
function reporter(): (error: Error) => never { return (error: Error) => { throw error; }; }
function each<T>(v: T, f: (v: T) => void): void { f(v); }
interface Sink { put(e: Error): void; }
class A implements Sink { put(e: Error): void { throw e; } }
class B implements Sink { put(e: Error): void { console.log(e.message); } }
const kept: any[] = [];
const box: { v: any } = { v: null };

async function work(): Promise<i64> { let n = 0; const up = async () => { await wait(); n += 1; }; await wait(); USE return 1; }
async function main() { try { console.log(await work(), await spawn(late(), { worker: 1 })); } catch (e) { console.log("caught"); } }
"#;

/// What some of the uses below need beside it.
const MORE: &str = r#"
class Stop extends Error { constructor(public undo: () => Promise<void>) { super("stop"); } }
class Hold<T> { constructor(public v: T) {} go(f: (v: T) => void): void { f(this.v); } }
function through<U>(v: U, f: (v: U) => void): void { each(v, f); }
function pass<T>(v: T): T { return v; }
"#;

/// An error with fields that hold anything, sent to another thread.
const KEEPS: &str = r#"
class Keeps extends Error { data: any = null; list: any[] = []; constructor() { super("keeps"); } }
async function message(e: Error): Promise<string> { return e.message; }
"#;

/// A typed proxy's field is read where nothing may be thrown: an error of its trap is reported as
/// uncaught.
const UNCAUGHT: &str = r#"
async function late(): Promise<i64> { const v = await (held as Load).load(); return v; }
type Load = { load: () => Promise<i64> };
const held: any = { load: async (): Promise<i64> => { if (Math.random() > 2.0) { throw new RangeError("late"); } return 5; } };
async function wait(): Promise<void> { await null; }
class Panel { constructor(public undo: () => Promise<void>) {} }
interface Row { n: number; }
const values = new Map<string, any>();
function view<T extends object>(): T {
  return new Proxy<T>({} as any as T, { get: (t: T, key: string | symbol, r: any): any => { const v = values.get(key as string); if (key === "call") { return v(); } return v; } });
}
function quiet(f: (r: Row) => number throws never, r: Row): number { return f(r); }
function read(r: Row): number { return r.n; }
function each<T>(v: T, f: (v: T) => void): void { f(v); }
async function work(): Promise<i64> {
  let n = 0; const up = async () => { await wait(); n += 1; };
  const a: any = new Panel(up);
  each(a, (x: any) => { x; });
  values.set("n", 3);
  console.log(quiet(read, view<Row>()));
  await up();
  return n;
}
async function main() { try { console.log(await work(), await spawn(late(), { worker: 1 })); } catch (e) { console.log("caught"); } }
"#;

#[test]
fn an_error_alone_crosses() {
    let rounds = |src: &str| {
        let before = velt_sema::check_rounds();
        ok_src(src);
        velt_sema::check_rounds() - before
    };
    let panel = "const a: any = new Panel(up); kept.push(a); each(a, (x: any) => { x; }); ";
    let given = |uses: &str| GIVEN.replace("USE", uses);
    let thrown = format!(r#"{panel}each(new Error("e"), reporter());"#);
    assert_eq!(rounds(&given(&thrown)), rounds(&given(panel)));
    // Neither does what is stored in an object that goes the same way and is no error, nor what a
    // promise or a union on that way holds.
    let held = "const a: any = new Panel(up); ";
    for beside in [
        "const t: any = { data: null }; t.data = a; each(t, (x: any) => { x; });",
        r#"const t: any = { data: null }; Reflect.set(t, "data", a); each(t, (x: any) => { x; });"#,
        "const p = Promise.resolve<any>(a); const q: any = await p; each(q, (x: any) => { x; });",
        "const u: Error | any[] = kept.length > 9 ? new Error(\"u\") : [1]; kept.push(a); const w: any = u; each(w, (x: any) => { x; });",
    ] {
        let without = rounds(&given(&format!("{held}{beside}")));
        let with = format!(r#"{held}{beside} each(new Error("e"), reporter());"#);
        assert_eq!(rounds(&given(&with)), without, "{beside}");
    }
    let uncaught = UNCAUGHT.replace("console.log(quiet(read, view<Row>()));", "view<Row>();");
    assert_ne!(uncaught, UNCAUGHT);
    assert_eq!(rounds(UNCAUGHT), rounds(&uncaught));

    // An error that holds what changes a variable of its task stays, however it is given.
    for uses in [
        r#"reporter()(e as Error);"#,
        r#"reporter()(e);"#,
        r#"kept.push(e); reporter()(kept[0] as Error);"#,
        r#"box.v = e; reporter()(box.v as Error);"#,
        r#"const m = new Map<string, any>(); m.set("a", e); reporter()(m.get("a") as Error);"#,
        r#"each(e as Error, reporter());"#,
        r#"each<any>(e, reporter());"#,
        r#"[e as Error].forEach(reporter());"#,
        r#"const xs: any[] = [e]; xs.forEach((x: any) => { reporter()(x as Error); });"#,
        r#"const s: Sink = up.name === "" ? new A() : new B(); s.put(e as Error);"#,
        r#"const r: any = reporter(); r(e);"#,
        r#"const f = (): any => e; reporter()(f() as Error);"#,
        r#"const p = Promise.resolve<any>(e); p.then((x: any) => { reporter()(x as Error); }); await p;"#,
        r#"try { throw e; } catch (x) { reporter()(x as Error); }"#,
        r#"const h = new Hold<any>(e); h.go(reporter());"#,
        r#"through(e, reporter());"#,
        r#"const u: Error | string = e as Error; if (typeof u !== "string") { reporter()(u); }"#,
        r#"const r = [1].reduce<any>((acc: any, x) => acc, e); reporter()(r as Error);"#,
        r#"const { q } = { q: e }; reporter()(q as Error);"#,
        r#"const g = pass<any>(e); reporter()(g as Error);"#,
    ] {
        let stop = format!("const e: any = new Stop(up); {uses}");
        let err = err_src(&(given(&stop) + MORE));
        assert!(err.contains("must stay on the task"), "{uses}: {err}");
    }
    // So does one that is given it later, in a field of its own, whichever way.
    for store in [
        "e.data = up;",
        r#"Reflect.set(e, "data", { up });"#,
        r#"const k = "da" + (n === 0 ? "ta" : ""); e[k] = up;"#,
        "e.list.push(up);",
    ] {
        let kept = format!("const e: any = new Keeps(); {store} await spawn(message(e));");
        let err = err_src(&(given(&kept) + KEEPS));
        assert!(err.contains("must stay on the task"), "{store}: {err}");
    }
}
