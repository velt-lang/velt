//! An object cast from what `JSON.parse` gave as an `any` (`const o = a as P`) shows every later
//! change of the object, however the program makes it (#8452, velt_sema
//! `record_cast_views/changed.rs`): a cast that stays a copy keeps the old values. Whether it does is
//! decided for a whole program, so each way is a program of its own. What is expected is what Node 22
//! prints.

use std::path::Path;

mod no_window;
mod test_dir;

const START: &str = r#"type P = { n: number; s?: string; in: { k: number } };
function set(x: any) { x.n = 6; }
function setKey(x: any, k: string, v: any) { x[k] = v; }
function id(x: any): any { return x; }
function inner(x: any): any { return x.in; }
function twice(x: any) { set(x); }
function looks(x: any): boolean { return typeof x.n === "number"; }
function cast(x: any): P { return x as P; }
class Keeper { held: any = null; keep(x: any) { this.held = x; } bump() { this.held.n = 6; } write(x: any) { x.n = 6; } }
const kept: any[] = [];
function keep(x: any) { kept.push(x); }
function bumpKept() { kept[0].n = 6; }
async function later(x: any): Promise<void> { await Promise.resolve(); x.n = 6; }
const TEXT = '{"n":1,"s":"a","in":{"k":2}}';
"#;

/// The body of `main`, after `const a: any = JSON.parse(TEXT); const o = a as P;`, and what it prints
/// with `console.log(o.n, o.s, o.in.k)` at its end.
const CHANGES: [(&str, &str); 43] = [
    ("a.n = 6;", "6 a 2"),
    ("let x = 0; x = a.n = 6;", "6 a 2"),
    ("if ((a.n = 6) < 2) return;", "6 a 2"),
    ("const r = a.n++; if (r !== 1) return;", "2 a 2"),
    ("const r = (a.n += 5); if (r !== 6) return;", "6 a 2"),
    ("const r = (a.n &&= 9); if (r !== 9) return;", "9 a 2"),
    ("const r = (a[\"n\"] = 6); if (r !== 6) return;", "6 a 2"),
    ("const r = (a.in.k = 6); if (r !== 6) return;", "1 a 6"),
    ("const f = () => (a.n = 6); f();", "6 a 2"),
    (
        "const f = () => { const g = () => (a.n = 6); g(); }; f();",
        "6 a 2",
    ),
    (
        "for (const x of [5, 6]) if ((a.n = x) < 2) return;",
        "6 a 2",
    ),
    (
        "const k: string = [\"n\"][0]; if ((a[k] = 6) < 2) return;",
        "6 a 2",
    ),
    ("const r = delete a.s; if (!r) return;", "1 undefined 2"),
    ("const f = () => delete a.s; f();", "1 undefined 2"),
    ("const b = a; b.n = 6;", "6 a 2"),
    ("const b: any = a; const c = b; c.n = 6;", "6 a 2"),
    ("let b: any = null; b = a; b.n = 6;", "6 a 2"),
    ("const i: any = a.in; i.k = 6;", "1 a 6"),
    ("set(a);", "6 a 2"),
    ("set(a.in); setKey(a.in, \"k\", 6);", "1 a 6"),
    ("setKey(a, \"n\", 6);", "6 a 2"),
    ("const f = (x: any) => { x.n = 6; }; f(a);", "6 a 2"),
    ("id(a).n = 6;", "6 a 2"),
    ("Reflect.set(a, \"n\", 6);", "6 a 2"),
    ("Reflect.deleteProperty(a, \"s\");", "1 undefined 2"),
    ("const h = { a }; h.a.n = 6;", "6 a 2"),
    ("const h: any[] = [a]; h[0].n = 6;", "6 a 2"),
    (
        "const h = new Map<string, any>(); h.set(\"a\", a); h.get(\"a\").n = 6;",
        "6 a 2",
    ),
    ("for (const x of [a]) x.n = 6;", "6 a 2"),
    ("const r = a as Record<string, any>; r.n = 6;", "6 a 2"),
    (
        "const r = a as Record<string, any>; const v = r.n++; if (v !== 1) return;",
        "2 a 2",
    ),
    (
        "const r = a as Record<string, any>; delete r.s;",
        "1 undefined 2",
    ),
    ("twice(a);", "6 a 2"),
    ("inner(a).k = 6;", "1 a 6"),
    ("if (looks(a)) set(a);", "6 a 2"),
    ("const k = new Keeper(); k.keep(a); k.bump();", "6 a 2"),
    ("const k = new Keeper(); k.write(a);", "6 a 2"),
    ("keep(a); bumpKept();", "6 a 2"),
    ("const f = set; f(a);", "6 a 2"),
    ("for (let i = 0; i < 2; i++) { const q = a as P; if (q.n === 6) console.log(\"again\"); set(a); }", "again\n6 a 2"),
    ("const q = cast(a); set(a); if (q.n !== 6) return;", "6 a 2"),
    ("const q = cast(a); a.n = 5; set(a); if (q.n !== 6) return;", "6 a 2"),
    ("[a].forEach((x) => { x.n = 6; });", "6 a 2"),
];

/// Bodies of `main` of their own: what changes the object is on its way before the cast, or the object is
/// in another when it is changed.
const WAYS: [(&str, &str); 37] = [
    ("const a: any = JSON.parse(TEXT); const o = a as P; kept.push(id(a)); bumpKept(); console.log(o.n);", "6"),
    ("const a: any = JSON.parse(TEXT); const o = a as P; const h = { x: id(a) }; h.x.n = 6; console.log(o.n);", "6"),
    ("const a: any = JSON.parse(TEXT); const o = a as P; const l = [inner(a)]; l[0].k = 6; console.log(o.in.k);", "6"),
    ("const a: any = JSON.parse(TEXT); const o = a as P; const b = await Promise.all([given(a)]); b[0].n = 6; console.log(o.n);", "6"),
    ("const a: any = JSON.parse(TEXT); const o = a as P; const f = (): any => a; f().n = 6; console.log(o.n);", "6"),
    ("const a: any = JSON.parse(TEXT); const o = a as P; [1].map(() => a)[0].n = 6; console.log(o.n);", "6"),
    ("const a: any = JSON.parse(TEXT); const o = a as P; const f = (): any => a.in; f().k = 6; console.log(o.in.k);", "6"),
    ("const a: any = JSON.parse(TEXT); const p = given(a); const o = a as P; (await p).n = 6; console.log(o.n);", "6"),
    ("const a: any = JSON.parse(TEXT); const p = given(a); const o = a as P; const b = await p; b.n = 6; console.log(o.n);", "6"),
    ("const a: any = JSON.parse(TEXT); const p = given(a); const o = a as P; (await p).in.k = 6; console.log(o.in.k);", "6"),
    ("const a: any = JSON.parse(TEXT); const o = a as P; (await given(a)).n = 6; console.log(o.n);", "6"),
    ("const a: any = JSON.parse(TEXT); const o = a as P; await given(a).then((b) => { b.n = 6; }); console.log(o.n);", "6"),
    ("const a: any = JSON.parse(TEXT); const p = later(a); const o = a as P; await p; console.log(o.n);", "6"),
    ("const a: any = JSON.parse(TEXT); const p = viaLater(a); const o = a as P; await p; console.log(o.n);", "6"),
    ("const a: any = JSON.parse(TEXT); timer(a); const o = a as P; await sleep(30); console.log(o.n);", "6"),
    ("const a: any = JSON.parse(TEXT); const f = setter(a); const o = a as P; f(); console.log(o.n);", "6"),
    ("const a: any = JSON.parse(TEXT); keepSetter(a); const o = a as P; for (const f of setters) f(); console.log(o.n);", "6"),
    ("const a: any = JSON.parse(TEXT); const g = steps(a); const o = a as P; for (const s of g) if (s > 9) return; console.log(o.n);", "6"),
    ("const a: any = JSON.parse(TEXT); const b = id(a); const o = a as P; b.n = 6; console.log(o.n);", "6"),
    ("const a: any = JSON.parse(TEXT); const i = inner(a); const o = a as P; i.k = 6; console.log(o.in.k);", "6"),
    ("const a: any = JSON.parse(TEXT); const o = a as P; const b: any = a ?? null; b.n = 6; console.log(o.n);", "6"),
    ("const a: any = JSON.parse(TEXT); const o = a as P; const b: any = a || {}; b.n = 6; console.log(o.n);", "6"),
    ("const a: any = JSON.parse(TEXT); const o = a as P; const b: any = o.n > 9 ? null : a; b.n = 6; console.log(o.n);", "6"),
    ("const a: any = JSON.parse(TEXT); const o = a as P; (a ?? {}).n = 6; console.log(o.n);", "6"),
    ("const u: unknown = JSON.parse(TEXT); const o = u as P; (u as any).n = 6; console.log(o.n);", "6"),
    ("const u: unknown = JSON.parse(TEXT); const o = u as P; set(u); console.log(o.n);", "6"),
    ("const a: any = JSON.parse(TEXT); const o = a as P; (a as any).n = 6; console.log(o.n);", "6"),
    ("const u: unknown = JSON.parse(TEXT); const o = u as P; const b = u as any; b.n = 6; console.log(o.n);", "6"),
    ("const u: unknown = JSON.parse(TEXT); const o = u as P; kept.push(u as any); bumpKept(); console.log(o.n);", "6"),
    ("const a: any = JSON.parse(TEXT); const o = a as P; const b: any = [a]; b[0].in.k++; console.log(o.in.k);", "3"),
    ("const a: any = JSON.parse(TEXT); const o = a as P; const b: any = { x: a }; b.x.n = 6; console.log(o.n);", "6"),
    ("const a: any = JSON.parse(TEXT); const o = a as P; const list = [a]; const b: any = list; b[0].n = 6; console.log(o.n);", "6"),
    ("const a: any = JSON.parse(TEXT); const o = a as P; const b: any = []; b.push(a); b[0].n = 6; console.log(o.n);", "6"),
    ("const a: any = JSON.parse(TEXT); const o = a as P; const b: any = { x: null }; b.x = a; b.x.n = 6; console.log(o.n);", "6"),
    ("const a: any = JSON.parse(TEXT); const o = a as P; const b: any = { x: null }; setKey(b, \"x\", a); b.x.n = 6; console.log(o.n);", "6"),
    ("const a: any = JSON.parse(TEXT); const o = a as P; const r: Record<string, any> = { x: a }; r.x.n = 6; console.log(o.n);", "6"),
    ("const a: any = JSON.parse(TEXT); const o = a as P; const r: Record<string, any> = {}; r.x = a; r.x.n = 6; console.log(o.n);", "6"),
];

const LEAVING: &str = r#"const sleep = (ms: number) => new Promise<void>((done) => setTimeout(() => done(), ms));
async function viaLater(x: any): Promise<void> { await later(x); }
async function given(x: any): Promise<any> { return x; }
function timer(x: any) { setTimeout(() => { x.n = 6; }, 1); }
function setter(x: any): () => void { return () => { x.n = 6; }; }
const setters: (() => void)[] = [];
function keepSetter(x: any) { setters.push(() => { x.n = 6; }); }
function* steps(x: any): Generator<number> { yield 1; x.n = 6; yield 2; }
"#;

fn velt(dir: &Path, args: &[&str]) -> (bool, String, String) {
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .env(
            "VELT_STD",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
        )
        .env("VELT_HOME", dir.join("home"))
        .env("VELT_CACHE_WARM", "off")
        .env("VELT_BUILD_CACHE", "off")
        .current_dir(dir)
        .output()
        .unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    (out.status.success(), text(&out.stdout), text(&out.stderr))
}

fn program(change: &str) -> String {
    format!(
        "{START}function main() {{\n  const a: any = JSON.parse(TEXT);\n  const o = a as P;\n  {change}\n  \
         console.log(o.n, o.s, o.in.k);\n}}\nmain();\n"
    )
}

/// Runs each program, with what it prints, and fails with those that print something else.
fn all_print(programs: Vec<(String, &str)>) {
    let wrong: Vec<String> = std::thread::scope(|s| {
        let parts = programs.chunks(programs.len().div_ceil(4));
        let all: Vec<_> = parts
            .map(|part| {
                s.spawn(move || {
                    let dir = test_dir::TestDir::new();
                    let mut wrong = vec![];
                    for (text, expected) in part {
                        std::fs::write(dir.path().join("main.velt"), text).unwrap();
                        let (ok, out, err) = velt(dir.path(), &["run", "main.velt"]);
                        if !ok || out.trim_end() != *expected {
                            let body = text.split("function main()").nth(1).unwrap_or_default();
                            wrong.push(format!("{body}\n  {out}  not {expected}\n{err}"));
                        }
                    }
                    wrong
                })
            })
            .collect();
        all.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_cast_parsed_object_shows_each_later_change() {
    all_print((CHANGES.iter()).map(|(c, e)| (program(c), *e)).collect());
}

#[test]
fn a_cast_parsed_object_shows_what_a_call_before_it_changes_later() {
    let program = |body: &str| {
        format!("{START}{LEAVING}async function main(): Promise<void> {{\n  {body}\n}}\nawait main();\n")
    };
    all_print((WAYS.iter()).map(|(w, e)| (program(w), *e)).collect());
}

/// Programs that parse, look at, cast and read: a copy is read faster, and no one can tell.
const READ: [&str; 5] = [
    "const a: any = JSON.parse(TEXT); const o = a as P; console.log(o.n);",
    // A function looks at it first, another writes an object of the program's.
    "const c: any = { n: 0 }; set(c); const a: any = JSON.parse(TEXT); if (!looks(a)) return; const o = a as P; console.log(o.n, c.n);",
    // Changed before the cast: the copy has it.
    "const a: any = JSON.parse(TEXT); set(a); const o = a as P; console.log(o.n);",
    "const c: any = { n: 0 }; setKey(c, \"n\", 2); const a: any = JSON.parse(TEXT); if (!looks(a)) return; const o = a as P; console.log(o.n, c.n);",
    "const a: any = JSON.parse(TEXT); const o = cast(a); console.log(o.n, looks(a));",
];

/// What of [`START`] a program without classes and lists of `any` has.
fn start_of_readers() -> String {
    let own = |l: &&str| !l.contains("kept") && !l.contains("class ") && !l.contains("async ");
    START
        .lines()
        .filter(own)
        .fold(String::new(), |s, l| s + l + "\n")
}

#[test]
fn a_cast_parsed_object_that_is_only_read_stays_a_copy() {
    let start = start_of_readers();
    let program = |body: &&str| format!("{start}function main() {{\n  {body}\n}}\nmain();\n");
    all_copies(&READ.iter().map(program).collect::<Vec<_>>());
}

/// Checks each program, and fails with those in which a cast is a view.
fn all_copies(programs: &[String]) {
    let dir = test_dir::TestDir::new();
    let mut views = vec![];
    for text in programs {
        std::fs::write(dir.path().join("main.velt"), text).unwrap();
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["check", "main.velt"])
            .env(
                "VELT_STD",
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
            )
            .env("VELT_HOME", dir.path().join("home"))
            .env("VELT_CACHE_WARM", "off")
            .env("VELT_BUILD_CACHE", "off")
            .env("VELT_SEMA_TIMINGS", "1")
            .current_dir(dir.path())
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(
            out.status.success() && err.contains("round 1 starts"),
            "{err}"
        );
        // (Said where a check finds that casts make views: velt_sema `view_refusal.rs`.)
        if err.contains("views: first true") {
            views.push(text.as_str());
        }
    }
    assert!(
        views.is_empty(),
        "casts are views in:\n{}",
        views.join("\n")
    );
}

/// The object comes from a function run as a value, a method or an interface, or only a part of it is
/// handed on: declarations, the body of `main`, and what it prints.
const THROUGH: [(&str, &str, &str); 61] = [
    ("class C { get(): any { const x: any = JSON.parse(TEXT); kept.push(x); return x; } }", "const o = new C().get() as P; kept[0].n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("class C { x: any = JSON.parse(TEXT); get(): any { return this.x; } bump() { this.x.n = 6; } }", "const c = new C(); const o = c.get() as P; c.bump(); console.log(o.n, o.in.k);", "6 2"),
    ("class C { x: any = JSON.parse(TEXT); get(): any { return this.x; } }", "const c = new C(); const o = c.get() as P; c.get().n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("interface G { get(): any }\nclass C implements G { x: any = JSON.parse(TEXT); get(): any { return this.x; } }", "const c: G = new C(); const o = c.get() as P; c.get().n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("interface G { get(): any }\nclass C implements G { x: any = JSON.parse(TEXT); get(): any { return this.x; } }", "const c = new C(); const g: G = c; const o = c.get() as P; g.get().n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("class C { x: any = JSON.parse(TEXT); get(): any { return this.x; } }", "const c = new C(); const o = c.get() as P; const z: any = c; z.get().n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("class B { }\nclass C extends B { x: any = JSON.parse(TEXT); get(): any { return this.x; } }", "const c = new C(); const b: B = c; const o = c.get() as P; const z: any = b; z.get().n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("class C { y: any = JSON.parse(TEXT); get x(): any { return this.y; } }", "const c = new C(); const o = c.x as P; c.x.n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("const x: any = JSON.parse(TEXT); const get = (): any => x;", "const o = get() as P; get().n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("const x: any = JSON.parse(TEXT); const fs: (() => any)[] = [() => x, () => x];", "const o = fs[0]() as P; fs[1]().n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("const x: any = JSON.parse(TEXT); const get = (): any => x;", "const o = get() as P; const g: any = get; g().n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("const x: any = JSON.parse(TEXT); const api = { get: (): any => x };", "const o = api.get() as P; const g: any = api; g.get().n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("const x: any = JSON.parse(TEXT); const get = (i: number): any => x;", "const o = get(1) as P; [1].map(get)[0].n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("const x: any = JSON.parse(TEXT); const get = (i: number): any => x;", "const o = get(1) as P; const all = [1, 2].map((i) => get(i)); for (const y of all) y.n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("const x: any = JSON.parse(TEXT); const get = (): any => x;\nfunction run<T>(f: () => T): T { return f(); }", "const o = get() as P; run(get).n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("const x: any = JSON.parse(TEXT); const get = (): any => x;\nfunction run<T>(f: () => T): T { return f(); }", "const o = run(get) as P; get().n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("class Box<T> { v: T; constructor(v: T) { this.v = v; } get(): T { return this.v; } }", "const x: any = JSON.parse(TEXT); const b = new Box<any>(x); const o = b.get() as P; b.get().n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("function push<T>(l: T[], v: T): T { l.push(v); return v; }", "const x: any = JSON.parse(TEXT); const o = push<any>(kept, x) as P; kept[0].n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("function id(x: any): any { return x; }\nclass H { x: any = null; }", "const a: any = JSON.parse(TEXT); const o = a as P; const h = new H(); h.x = id(a); h.x.n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("function id(x: any): any { return x; }", "const a: any = JSON.parse(TEXT); const o = a as P; kept.push(null); kept[0] = id(a); kept[0].n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("function rec(x: any): Record<string, any> { return x as Record<string, any>; }", "const a: any = JSON.parse(TEXT); const o = a as P; const r = rec(a); r.n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("function rec(x: any): Record<string, any> { return x as Record<string, any>; }", "const a: any = JSON.parse(TEXT); const o = a as P; rec(a).n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("", "const a: any = JSON.parse(TEXT); const i = a.in; const o = a as P; kept.push(i); kept[0].k = 6; console.log(o.n, o.in.k);", "1 6"),
    ("", "const a: any = JSON.parse(TEXT); const i = a.in; const j = a.in; kept.push(i); const o = kept[0] as { k: number }; j.k = 6; console.log(o.k);", "6"),
    ("", "const a: any = JSON.parse(TEXT); a.in.me = a; kept.push(a.in); const o = kept[0].me as P; a.n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("", "const a: any = JSON.parse(TEXT); const i = a.in; i.me = a; kept.push(a.in); const o = kept[0].me as P; a.n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("", "const a: any = [JSON.parse(TEXT)]; kept.push(a[0]); const o = kept[0] as P; a[0].n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("", "const t: any = JSON.parse(TEXT); const a: any = { t }; kept.push(a.t); const o = kept[0] as P; t.n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("", "const a: any = JSON.parse(TEXT); const b = a; kept.push(b.in, b); const o = kept[1] as P; a.n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("const x: any = JSON.parse(TEXT); const load = async (): Promise<any> => x;", "const o = (await load()) as P; await load().then((y) => { y.n = 6; }); console.log(o.n, o.in.k);", "6 2"),
    ("const x: any = JSON.parse(TEXT); const load = async (): Promise<any> => x;", "const o = (await load()) as P; const [y] = await Promise.all([load()]); y.n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("const x: any = JSON.parse(TEXT); const get = (): any => x;", "const o = get() as P; const p = new Promise<any>((done) => done(get())); (await p).n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("const x: any = JSON.parse(TEXT); const get = (): any => x;", "const o = get() as P; kept.push(w.q ? get() : null); kept[0].n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("const x: any = JSON.parse(TEXT); const get = (): any => x;", "const o = get() as P; try { throw get(); } catch (e) { (e as any).n = 6; } console.log(o.n, o.in.k);", "6 2"),
    ("const x: any = JSON.parse(TEXT); const get = (): any => x;\nfunction* g(): Generator<any> { yield get(); }", "const o = get() as P; for (const y of g()) y.n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("function once(f: () => any): () => any { let v: any = null; return () => { if (v === null) v = f(); return v; }; }", "const get = once(() => JSON.parse(TEXT)); const o = get() as P; get().n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("abstract class A { abstract get(): any; bump() { this.get().n = 6; } }\nclass D extends A { x: any = JSON.parse(TEXT); get(): any { return this.x; } }", "const d = new D(); const o = d.get() as P; d.bump(); console.log(o.n, o.in.k);", "6 2"),
    ("class C { take(x: any): any { return x; } }", "const a: any = JSON.parse(TEXT); const o = new C().take(a) as P; a.n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("class C { x: any = JSON.parse(TEXT); get(): any { return this.x; } }", "const c = new C(); const o = c.get() as P; const g = c.get.bind(c); g().n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("const x: any = JSON.parse(TEXT); function get(): any { return x; }", "const o = get() as P; get.call(null).n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("const x: any = JSON.parse(TEXT); const get = (): any => ({ a: x });", "const o = x as P; const { a } = get(); a.n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("const x: any = JSON.parse(TEXT); const get = (): unknown => x;", "const o = get() as P; (get() as any).n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("const x: any = JSON.parse(TEXT); const fetchers: Record<string, () => any> = { a: () => x };", "const o = fetchers[\"a\"]() as P; fetchers[\"a\"]().n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("const x: any = JSON.parse(TEXT); const fs = new Map<string, () => any>(); fs.set(\"a\", () => x);", "const o = fs.get(\"a\")!() as P; for (const f of fs.values()) f().n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("interface G { get(): Promise<any> }\nclass C implements G { x: any = JSON.parse(TEXT); async get(): Promise<any> { return this.x; } }", "const c: G = new C(); const o = (await c.get()) as P; const y = await c.get(); y.n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("const x: any = JSON.parse(TEXT); const get = (): any => x; async function slow(): Promise<any> { await Promise.resolve(); get().n = 6; return 1; }", "const p = slow(); const o = get() as P; await p; console.log(o.n, o.in.k);", "6 2"),
    ("const x: any = JSON.parse(TEXT); const get = (): any => x;", "const all: P[] = []; for (let i = 0; i < 2; i++) { get().n = 5 + i; all.push(get() as P); } const o = all[0]; console.log(o.n, o.in.k);", "6 2"),
    ("const x: any = JSON.parse(TEXT); const get = (): any => x;\nconst all: P[] = []; function step(i: number) { get().n = i; all.push(get() as P); }", "step(5); step(6); const o = all[0]; console.log(o.n, o.in.k);", "6 2"),
    ("const all: P[] = []; function step(y: any, i: number) { y.n = i; all.push(y as P); }", "const x: any = JSON.parse(TEXT); step(x, 5); step(x, 6); const o = all[0]; console.log(o.n, o.in.k);", "6 2"),
    ("const all: P[] = []; class S { x: any = JSON.parse(TEXT); step(i: number) { const y = this.x; y.n = i; all.push(y as P); } }", "const s = new S(); s.step(5); s.step(6); const o = all[0]; console.log(o.n, o.in.k);", "6 2"),
    ("function get(): any { const x: any = JSON.parse(TEXT); setTimeout(() => { x.n = 6; }, 1); return x; }", "const o = get() as P; await new Promise<void>((d) => setTimeout(() => d(), 15)); console.log(o.n, o.in.k);", "6 2"),
    ("const inn: any = { k: 2 }; function get(): any { const x: any = JSON.parse(TEXT); x.in = inn; return x; }", "const o = get() as P; inn.k = 6; console.log(o.n, o.in.k);", "1 6"),
    ("const inn: any = { k: 2 }; class C { get(): any { return { n: 1, s: \"a\", in: inn }; } }", "const c = new C(); const o = c.get() as P; c.get().in.k = 6; console.log(o.n, o.in.k);", "1 6"),
    ("const m = new Map<string, any>(); const load = (k: string): any => { let v = m.get(k); if (!v) { v = JSON.parse(TEXT); m.set(k, v); } return v; };", "const o = load(\"a\") as P; load(\"a\").n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("const m = new Map<string, Promise<any>>(); class Api { async raw(): Promise<any> { return JSON.parse(TEXT); } get(k: string): Promise<any> { let v = m.get(k); if (!v) { v = this.raw(); m.set(k, v); } return v; } }", "const a = new Api(); const o = (await a.get(\"a\")) as P; (await a.get(\"a\")).n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("const load = async (): Promise<any> => JSON.parse(TEXT);", "const p = load(); const o = (await p) as P; const y = await p; y.n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("class C { p: Promise<any> = (async (): Promise<any> => JSON.parse(TEXT))(); get(): Promise<any> { return this.p; } }", "const c = new C(); const o = (await c.get()) as P; (await c.get()).n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("function each<T>(l: T[], f: (x: T) => void) { for (const x of l) f(x); }", "const a: any = JSON.parse(TEXT); const o = a as P; each<any>([a], (x) => { x.n = 6; }); console.log(o.n, o.in.k);", "6 2"),
    ("const x: any = JSON.parse(TEXT); const get = (): any => x; class C { d: any = get(); }", "const o = get() as P; new C().d.n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("function link(p: any, c: any) { c.up = p; p.c = c; }", "const a: any = JSON.parse(TEXT); link(a, a.in); kept.push(a.in); const o = kept[0].up as P; a.n = 6; console.log(o.n, o.in.k);", "6 2"),
    ("const get = (): any => JSON.parse(TEXT);", "const a = get(); const o = a as P; const b: any = { ...a }; b.in.k = 6; console.log(o.n, o.in.k);", "1 6"),
];

const PARSED: &str = r#"const TEXT = '{"n":1,"s":"a","in":{"k":2}}';
type P = { n: number; s: string; in: { k: number } };
const w: any = JSON.parse(TEXT); w.q = 1;
const kept: any[] = [];
"#;

#[test]
fn a_cast_object_from_any_call_shows_each_later_change() {
    let program = |own: &str, body: &str| {
        format!(
            "{PARSED}{own}\nasync function main(): Promise<void> {{\n  {body}\n}}\nawait main();\n"
        )
    };
    all_print(
        (THROUGH.iter())
            .map(|(d, b, e)| (program(d, b), *e))
            .collect(),
    );
}

/// Ways to get an object that the program makes anew each time.
const GIVEN: [(&str, &str); 11] = [
    ("class C { get(): any { return JSON.parse(TEXT); } }", "new C().get()"),
    ("class C { static get(): any { return JSON.parse(TEXT); } }", "C.get()"),
    ("async function get(): Promise<any> { return JSON.parse(TEXT); }", "(await get())"),
    ("const get = (): any => JSON.parse(TEXT);", "get()"),
    ("const get = async (): Promise<any> => JSON.parse(TEXT);", "(await get())"),
    ("class C { async get(): Promise<any> { const t = await Promise.resolve(TEXT); return JSON.parse(t); } }\nconst api = new C();", "(await api.get())"),
    ("function get(): any { return JSON.parse(TEXT); }", "get()"),
    ("interface G { get(): any }\nclass C implements G { get(): any { return JSON.parse(TEXT); } }\nclass D implements G { get(): any { return JSON.parse(TEXT + \" \"); } }\nconst all: G[] = [new C(), new D()];", "all[1].get()"),
    ("class C { load: () => any = () => JSON.parse(TEXT); }\nconst c = new C();", "c.load()"),
    ("async function get(): Promise<any> { const r = new Response(TEXT); const raw = await r.json(); raw.at = 1; return raw; }", "(await get())"),
    ("function get(): any { const raw: any = JSON.parse(TEXT); raw.n = 2; return raw; }", "get()"),
];

/// Another object of the program's that it changes, by the name of a field the type has, and reads.
const OTHERS: [(&str, &str); 2] = [
    ("const w: any = JSON.parse(TEXT); w.n = 5;", "w.n"),
    ("class Box { body: any; constructor() { this.body = JSON.parse(TEXT); } set(n: number): void { this.body.n = n; } get(): number { return this.body.n; } }\nconst w = new Box(); w.set(5);", "w.get()"),
];

#[test]
fn a_cast_object_that_a_call_made_stays_a_copy() {
    let mut programs = vec![];
    for (own, get) in GIVEN {
        for (other, read) in OTHERS {
            programs.push(format!(
                "const TEXT = '{{\"n\":1,\"s\":\"abc\"}}';\ntype P = {{ n: number; s: string }};\n{own}\n{other}\n\
                 const o = {get} as P;\nconsole.log(o.n, o.s, {read});\n"
            ));
        }
    }
    all_copies(&programs);
}
