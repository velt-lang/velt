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

#[test]
fn a_cast_parsed_object_shows_each_later_change() {
    let wrong: Vec<String> = std::thread::scope(|s| {
        let parts = CHANGES.chunks(CHANGES.len().div_ceil(4));
        let all: Vec<_> = parts
            .map(|part| {
                s.spawn(move || {
                    let dir = test_dir::TestDir::new();
                    let mut wrong = vec![];
                    for (change, expected) in part {
                        std::fs::write(dir.path().join("main.velt"), program(change)).unwrap();
                        let (ok, out, err) = velt(dir.path(), &["run", "main.velt"]);
                        if !ok || out.trim_end() != *expected {
                            wrong.push(format!("{change}\n  {out}  not {expected}\n{err}"));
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
    let dir = test_dir::TestDir::new();
    let mut views = vec![];
    for body in READ {
        let text = format!(
            "{}function main() {{\n  {body}\n}}\nmain();\n",
            start_of_readers()
        );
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
            views.push(body);
        }
    }
    assert!(
        views.is_empty(),
        "casts are views in:\n{}",
        views.join("\n")
    );
}
