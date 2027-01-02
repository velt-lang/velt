//! Std's code for a value held as `any` is checked where a program has one, and only there
//! (velt_sema `body/lazy_std/live_roots.rs` `gate`, `live_methods.rs`, `live_extra_keys.rs`, `live_guards.rs`): a `Map`
//! or a `Set` alone brought in all of it, two thirds of what such a program checked.

mod no_window;
mod test_dir;

use std::path::Path;

fn velt(dir: &Path, args: &[&str], envs: &[(&str, &str)]) -> (String, String) {
    let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
        .args(args)
        .current_dir(dir)
        .env("VELT_BUILD_CACHE", dir.join("cache"))
        .envs(envs.iter().copied())
        .output()
        .unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    let (said, err) = (text(&out.stdout), text(&out.stderr));
    assert!(out.status.success(), "{args:?}: {err}");
    (said, err)
}

/// How many bodies of std a build of `source` checks.
fn std_bodies(dir: &Path, source: &str) -> usize {
    std::fs::write(dir.join("p.velt"), source).unwrap();
    let args = ["build", "--emit", "obj", "p.velt", "-o", "p.o"];
    let (_, err) = velt(dir, &args, &[("VELT_SEMA_TIMINGS", "1")]);
    // The totals: `velt-sema:   bodies: std     121.4 ms  x936`.
    let line = err.lines().rfind(|l| l.contains("bodies: std"));
    let count = line.and_then(|l| l.rsplit_once(" x")?.1.trim().parse().ok());
    count.unwrap_or_else(|| panic!("no count: {err}"))
}

/// A program without an `any` checks none of std's code for one. The bounds are a tenth above what
/// each program checked when they were set: what goes over one has to be looked at, as a small program's
/// check is mostly this.
#[test]
fn a_small_program_checks_little_of_std() {
    let tmp = test_dir::TestDir::new();
    let hello = std_bodies(tmp.path(), "console.log(\"hi\");\n");
    // On Windows std finds the zone by the `TZ` of the environment, whose text it reads and searches:
    // 323 there, 262 elsewhere. And 24 for the `RangeError` that `toISOString` may throw out of the program:
    // 22 write an uncaught error (a `throw` of the program's own brings them and 92 more), 2 throw this one.
    let date = if cfg!(windows) { 380 } else { 315 };
    let programs = [
        ("a class", 75, "class P { constructor(public n: i64) {} }\nconst p = new P(3);\nconsole.log(`${p.n}`);\n"),
        ("split", 210, "for (const w of \"a b\".split(\" \")) { console.log(w.trim()); }\n"),
        ("an array's sort", 152, "const a = [3.0, 1.0];\na.sort((x, y) => x - y);\nconsole.log(`${a[0]}`);\n"),
        ("a Map", 360, "const m = new Map<string, i64>();\nm.set(\"a\", 1);\nconsole.log(`${m.size}`);\n"),
        ("a Set", 383, "const s = new Set<string>();\ns.add(\"a\");\nconsole.log(`${s.size}`);\n"),
        ("a Map and an object type", 360, "type E = { w: string };\nconst m = new Map<string, i64>();\nconst e: E = { w: \"a\" };\nconsole.log(`${e.w} ${m.size}`);\n"),
        ("a Record", 480, "const r: Record<string, number> = { a: 1 };\nr[\"b\"] = 2;\nconsole.log(r[\"a\"]);\n"),
        ("a regular expression", 1190, "console.log(/a(b+)/.exec(\"abb\")?.[1] ?? \"\");\n"),
        ("lastIndex set", 1190, "const re = /a(b+)/g;\nre.lastIndex = 1;\nconsole.log(re.exec(\"abb\")?.[1] ?? \"\");\n"),
        ("a Date", date, "const d = new Date(0);\nconsole.log(d.toISOString());\n"),
    ];
    for (what, more, source) in programs {
        let checked = std_bodies(tmp.path(), source);
        assert!(
            checked <= hello + more,
            "{what}: {checked} bodies of std checked, {hello} for a hello, at most {more} more expected"
        );
    }
}

/// The ways a `Map`, a `Set` or a promise gets behind an `any`, each in a program of its own, with what
/// Node prints.
const WAYS: [(&str, &str, &str); 20] = [
    (
        "variable",
        r#"const m = new Map<string, number>([["a", 1], ["b", 2]]);
const v: any = m;
for (const [k, n] of v) console.log(k, n);
v.forEach((n: any, k: any) => console.log(k, n));"#,
        "a 1\nb 2\na 1\nb 2\n",
    ),
    (
        "parameter",
        r#"function all(v: any): string[] { const out: string[] = []; for (const e of v) out.push(String(e)); return out; }
const m = new Map<string, number>([["a", 1], ["b", 2]]);
const s = new Set<string>(["x", "y"]);
console.log(all(m).join("|"), all(s).join("|"));"#,
        "a,1|b,2 x|y\n",
    ),
    (
        "field",
        r#"class Box { v: any = null; }
const m = new Map<string, number>([["a", 1], ["b", 2]]);
const b = new Box();
b.v = m;
console.log(b.v.size, [...b.v.keys()].join());"#,
        "2 a,b\n",
    ),
    (
        "array element",
        r#"const s = new Set<string>(["x", "y"]);
const xs: any[] = [1, s];
for (const e of xs[1]) console.log(e);
xs[1].forEach((e: any) => console.log(e));"#,
        "x\ny\nx\ny\n",
    ),
    (
        "generic at any",
        r#"function id<T>(v: T): T { return v; }
const m = new Map<string, number>([["a", 1], ["b", 2]]);
const v = id<any>(m);
for (const [k] of v.entries()) console.log(k);"#,
        "a\nb\n",
    ),
    (
        "console.log",
        r#"const m = new Map<string, number>([["a", 1], ["b", 2]]);
const s = new Set<string>(["x", "y"]);
console.log(m, s);
console.log(m.keys(), s.values());"#,
        "Map(2) { 'a' => 1, 'b' => 2 } Set(2) { 'x', 'y' }\n[Map Iterator] { 'a', 'b' } [Set Iterator] { 'x', 'y' }\n",
    ),
    (
        "template",
        r#"const m = new Map<string, number>([["a", 1], ["b", 2]]);
const s = new Set<string>(["x", "y"]);
console.log(`${m} ${s}`, String(m));"#,
        "[object Map] [object Set] [object Map]\n",
    ),
    (
        "JSON",
        r#"const m = new Map<string, number>([["a", 1], ["b", 2]]);
console.log(JSON.stringify(m), JSON.stringify({ m: [...m] }));"#,
        "{} {\"m\":[[\"a\",1],[\"b\",2]]}\n",
    ),
    (
        "structuredClone",
        r#"const m = new Map<string, number>([["a", 1], ["b", 2]]);
const c = structuredClone(m);
c.set("a", 9);
console.log(m.get("a"), c.get("a"));"#,
        "1 9\n",
    ),
    (
        "Object.entries",
        r#"const m = new Map<string, number>([["a", 1], ["b", 2]]);
const o: any = { m };
for (const [k, v] of Object.entries(o)) console.log(k, (v as any).size);"#,
        "m 2\n",
    ),
    (
        "for of any iterator",
        r#"const m = new Map<string, number>([["a", 1], ["b", 2]]);
const it: any = m.values();
for (const v of it) console.log(v);"#,
        "1\n2\n",
    ),
    (
        "spread",
        r#"const s = new Set<string>(["x", "y"]);
const m = new Map<string, number>([["a", 1], ["b", 2]]);
const v: any = s;
const w: any = m;
console.log([...v].length, [...w].map((e: any) => e[1]).join());"#,
        "2 1,2\n",
    ),
    (
        "throw and catch",
        r#"const m = new Map<string, number>([["a", 1], ["b", 2]]);
try { throw m as any; } catch (e) { const v: any = e; console.log(v.get("b"), v instanceof Map); }"#,
        "2 true\n",
    ),
    (
        "callback",
        r#"const s = new Set<string>(["x", "y"]);
function call(f: (v: any) => void, v: any) { f(v); }
call((v) => { for (const e of v) console.log(e); }, s);"#,
        "x\ny\n",
    ),
    (
        "unknown",
        r#"const m = new Map<string, number>([["a", 1], ["b", 2]]);
const v: unknown = m;
if (v instanceof Map) console.log(v.size);
console.log(typeof v);"#,
        "2\nobject\n",
    ),
    (
        "promise",
        r#"const m = new Map<string, number>([["a", 1], ["b", 2]]);
async function f(): Promise<any> { return m; }
for (const [k] of await f()) console.log(k);"#,
        "a\nb\n",
    ),
    (
        "promise behind any",
        r#"async function f(): Promise<number> { return 3; }
const p: any = f();
console.log(String(p), await p);
p.then((n: any) => console.log(n));"#,
        "[object Promise] 3\n3\n",
    ),
    (
        "interface",
        r#"const m = new Map<string, number>([["a", 1], ["b", 2]]);
const s = new Set<string>(["x", "y"]);
function walk(it: Iterable<any>) { for (const e of it) console.log(String(e)); }
walk(m);
walk(s);"#,
        "a,1\nb,2\nx\ny\n",
    ),
    (
        "subclass",
        r#"class Names extends Set<string> { first(): string { for (const e of this) return e; return ""; } }
const n = new Names(["q"]);
const v: any = n;
for (const e of v) console.log(e, n.first());"#,
        "q q\n",
    ),
    (
        "key",
        r#"const m = new Map<string, number>([["a", 1], ["b", 2]]);
const keyed = new Map<any, string>();
keyed.set(m, "it");
console.log(keyed.get(m));"#,
        "it\n",
    ),
];

/// What only some programs do with a regular expression or a record: extend `RegExp`, write a
/// `lastIndex` that is no number, make a record a view of an object. Std's code for it is left out of
/// the others, so each has to bring it in, also where the value is only ever held as `any`.
const SELDOM: [(&str, &str, &str); 13] = [
    (
        "a regular expression's subclass printed",
        r#"class Word extends RegExp { constructor(s: string) { super(s, "g"); } }
const w = new Word("a+");
console.log(w, new RegExp("b", "i"));
console.log(w.exec("caat")?.[0], w.lastIndex);"#,
        "Word /a+/g /b/i\naa 3\n",
    ),
    (
        "a subclass reached only behind an any",
        r#"class Word extends RegExp { constructor(s: string) { super(s); } }
function make(): any { return new Word("a+"); }
const w = make();
console.log(w);
console.log(w.test("caat"), w instanceof RegExp, w.constructor.name);"#,
        "Word /a+/\ntrue true Word\n",
    ),
    (
        "lastIndex through an any",
        r#"const re = /a/g;
const v: any = re;
v.lastIndex = "2";
console.log(re.exec("aabab")?.index, re.lastIndex, v.lastIndex);
v.lastIndex = null;
console.log(re.exec("aabab")?.index);"#,
        "3 4 4\n0\n",
    ),
    (
        "lastIndex of a number",
        r#"const re = /a(b*)/g;
re.lastIndex = 1;
console.log(re.exec("abab")?.index, re.lastIndex);
re.lastIndex = 0;
console.log(re.exec("abab")?.[1], re.lastIndex);
re.lastIndex -= 1;
re.lastIndex++;
console.log(re.lastIndex, (re.lastIndex = 3), re.lastIndex);
const n: number = 2.5;
re.lastIndex = n;
console.log(re.exec("abab")?.index);"#,
        "2 4\nb 2\n2 3 3\n2\n",
    ),
    (
        "lastIndex of an any",
        r#"const re = /a/g;
const at: any = "1";
re.lastIndex = at;
console.log(re.exec("aab")?.index);
const from: unknown = 1;
re.lastIndex = from as number;
console.log(re.exec("aab")?.index);"#,
        "1\n1\n",
    ),
    (
        "a subclass's lastIndex set",
        r#"class Word extends RegExp { constructor(s: string) { super(s, "g"); } skip(n: number) { this.lastIndex = n; } }
const w = new Word("a");
w.skip(1);
console.log(w.exec("aab")?.index);
const r: RegExp = w;
r.lastIndex = 0;
console.log(w.exec("aab")?.index);"#,
        "1\n0\n",
    ),
    (
        "a regular expression in an any",
        r#"const xs: any[] = [/a(b)/, 1];
console.log(xs, String(xs[0]), xs[0].source);
console.log("ab".replace(xs[0], "$1"));"#,
        "[ /a(b)/, 1 ] /a(b)/ a(b)\nb\n",
    ),
    (
        "a record's view copied",
        r#"const o: any = { a: 1, b: "x" };
const r = o as Record<string, any>;
const c = { ...r };
r["a"] = 2;
console.log(c, o.a, Object.assign({}, r));"#,
        "{ a: 1, b: 'x' } 2 { a: 2, b: 'x' }\n",
    ),
    (
        "a class instance as a record",
        r#"class P { x = 1; y = 2; }
const o: any = new P();
const r = o as Record<string, number>;
const c: Record<string, number> = { ...r };
c["x"] = 5;
console.log(o.x, c, Object.keys(r));"#,
        "1 { x: 5, y: 2 } [ 'x', 'y' ]\n",
    ),
    (
        "a record's view as JSON",
        r#"const o: any = { a: 1, b: [true, null] };
const r = o as Record<string, any>;
o.a = 3;
console.log(JSON.stringify(r), JSON.stringify({ r }));"#,
        "{\"a\":3,\"b\":[true,null]} {\"r\":{\"a\":3,\"b\":[true,null]}}\n",
    ),
    (
        "a record reached only behind an any",
        r#"function make(): any { const r: Record<string, number> = { a: 1 }; r["b"] = 2; return r; }
const v = make();
v.c = 3;
console.log(v, { ...v }, Object.keys(v).join());"#,
        "{ a: 1, b: 2, c: 3 } { a: 1, b: 2, c: 3 } a,b,c\n",
    ),
    (
        "a record's view of a parsed object",
        r#"const r = JSON.parse('{"a":{"b":1}}') as Record<string, any>;
const c = { ...r, d: 2 };
r["a"].b = 7;
console.log(JSON.stringify(c), "d" in r);"#,
        "{\"a\":{\"b\":7},\"d\":2} false\n",
    ),
    (
        "a view read by a function of records",
        r#"function sum(r: Record<string, number>): number { let n = 0; for (const k in r) n += r[k]; return n; }
const o: any = { a: 1, b: 2 };
console.log(sum(o as Record<string, number>), sum({ c: 4 }));"#,
        "3 4\n",
    ),
];

#[test]
fn whatever_gets_behind_an_any_works_there() {
    let tmp = test_dir::TestDir::new();
    for (way, source, wanted) in WAYS.iter().chain(&SELDOM) {
        std::fs::write(tmp.path().join("way.velt"), source).unwrap();
        // Checked whole, and with std from its unit, which the first of them stores.
        for units in [&[][..], &[("VELT_UNITS", "always")]] {
            let (said, _) = velt(tmp.path(), &["run", "way.velt"], units);
            assert_eq!(said, *wanted, "{way} {units:?}");
        }
    }
}
