//! What a function asked while it was lowered decides its code (#5249; velt_vir lower/record.rs,
//! driver/std_cache/asked.rs): in two programs that gave a function the same answers it has the
//! same code. Keeping compiled functions from one build for another rests on that.
//!
//! The small programs here differ in what the answers are about: views, proxies, locks, weak
//! references, caught panics, names called through `any`. `some_goldens` compares a few goldens,
//! `every_golden` all of them (`VELT_GOLDEN=<substring>` for some, `VELT_GOLDEN_SHARD=<i>/<n>` for
//! every n-th): that takes hours and is run by hand. With `VELT_ASKED_CODES=<file>` it also writes
//! what it found there, and `goldens_compared_apart` compares such files, those of a directory of
//! that name, with each other: two goldens of different shards may be the ones that differ.
//!
//! For a compiler that records (`velt_vir::RECORDS_ASKED`).
#![cfg(any(debug_assertions, feature = "asked"))]

mod asked_codes;
mod no_window;
mod test_dir;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use asked_codes::{add, read_into, written, wrong, Codes};

const PROGRAMS: [(&str, &str); 19] = [
    (
        "plain",
        "const xs = [\"b\", \"a\"];\nxs.sort();\nconsole.log(xs.join(), new Map([[1, xs]]).size);\n",
    ),
    (
        "views",
        "const u: any = [\"b\", \"a\"];\nconst xs = u as string[];\nxs.sort();\nconsole.log(xs.join(), u.length, u[\"0\"]);\n",
    ),
    (
        "proxy",
        "const p: any = new Proxy({ a: [\"x\"] }, {});\nconsole.log(p.a.join(), p.b, [\"b\", \"a\"].sort().join());\n",
    ),
    (
        "locks",
        "class Store { names: string[] = [\"b\"]; }\nconst s = new RwLock(new Store());\nconsole.log(s.read((x) => x.names.join()), new Map([[1, [\"a\"]]]).size);\n",
    ),
    (
        "weak",
        "class Node { items: string[] = []; }\nconst n = new Node();\nn.items.push(\"a\");\nconst w = new WeakRef(n);\nconsole.log(w.deref()?.items.join(), new Map([[1, [\"a\"]]]).size);\n",
    ),
    (
        "panics",
        "import { catchPanic } from \"velt/task\";\nconst r = await catchPanic(async () => [\"b\", \"a\"].sort().join());\nconsole.log(r === null, new Map([[1, [\"a\"]]]).size);\n",
    ),
    (
        "names",
        "function f(x: any): any { return x.concat([1]).length; }\nconsole.log(f([\"a\"]), f([1, 2]), [\"b\", \"a\"].sort().join());\n",
    ),
    // Functions that call each other in circles, one of which changes module state after its calls
    // (lower/cyclic.rs): the second group has them the other way round, for whoever is asked first.
    (
        "circles",
        "class In { v = 1; }
class Box { inner = new In(); w = 2; }
let seen = 0;
function a0(b: Box, i: In, n: number): number {
  if (n <= 0) { return i.v; }
  const r = a2(b, i, n - 1) + a1(b, i, n - 1);
  seen += 1;
  return r;
}
function a1(b: Box, i: In, n: number): number {
  if (n <= 0) { return i.v; }
  const r = a3(b, i, n - 1);
  return r;
}
function a2(b: Box, i: In, n: number): number {
  if (n <= 0) { return i.v; }
  const r = a0(b, i, n - 1) + a3(b, i, n - 1);
  return r;
}
function a3(b: Box, i: In, n: number): number {
  if (n <= 0) { return i.v; }
  const r = a2(b, i, n - 1);
  return r;
}
function b0(b: Box, i: In, n: number): number {
  if (n <= 0) { return i.v; }
  const r = b2(b, i, n - 1);
  return r;
}
function b1(b: Box, i: In, n: number): number {
  if (n <= 0) { return i.v; }
  const r = b3(b, i, n - 1) + b2(b, i, n - 1);
  return r;
}
function b2(b: Box, i: In, n: number): number {
  if (n <= 0) { return i.v; }
  const r = b1(b, i, n - 1);
  return r;
}
function b3(b: Box, i: In, n: number): number {
  if (n <= 0) { return i.v; }
  const r = b1(b, i, n - 1) + b0(b, i, n - 1);
  seen += 1;
  return r;
}
function all_a(b: Box, i: In): number { return a0(b, i, 3) + a1(b, i, 3) + a2(b, i, 3) + a3(b, i, 3); }
function all_b(b: Box, i: In): number { return b0(b, i, 3) + b1(b, i, 3) + b2(b, i, 3) + b3(b, i, 3); }
const b = new Box();
const c = b;
console.log(all_a(b, b.inner), all_b(b, b.inner), c.inner.v, seen);
",
    ),
    // Two programs whose shared bodies (lower/shape/) ask their dictionaries for other entries.
    (
        "cast_views",
        "interface Named { name: string; hello(): string; n?: number }\nconst m: Named = { name: \"a\", hello() { return \"x\"; }, n: 1 };\nconst wide = m as { name?: string; n?: number };\nconst log: string[] = [];\nconst p = new Proxy({ n: 1 }, { set(t: any, key: any, value: any) { log.push(String(key)); t[key] = value; return true; } });\nconsole.log(wide.n, p.n);\n",
    ),
    (
        "proxied",
        "const made = new Proxy({}, {});\nconst p: any = Object.create(null);\np.a = 1;\nconsole.log(p.a);\n",
    ),
    // An object of numbers that one program changes and the other doesn't, and another function
    // that asks about it first.
    (
        "changed",
        "function put<T>(raw: T, k: string, v: any): void { raw[k as keyof T] = v as T[keyof T]; }\nclass Store<T> {\n  constructor(public raw: T) {}\n  setAll(ks: string[], v: any): void { ks.forEach((k) => { this.raw[k as keyof T] = v as T[keyof T]; }); }\n}\nclass Holder { constructor(public data: Record<string, number>) {} }\nconst h = new Holder({ a: 1 });\nconsole.log(JSON.stringify(h.data), Object.keys(h.data).length);\nconst r: Record<string, { n: number }> = {};\nconst o = { n: 1 };\nput<Record<string, { n: number }>>(r, \"b\", { n: 2 });\no.n = 5;\n",
    ),
    (
        "unchanged",
        "type Item = { n: number };\nconst item = (n: number): Item => ({ n });\nconst r: Record<string, Item> = { a: null!, b: item(1) };\nconsole.log({ ...r, d: item(4) }, JSON.stringify(r));\n",
    ),
    // A class on a cycle, whose objects the cycle collector follows.
    (
        "cycle",
        "class Part { next: Part | null = null; names: string[] = [\"b\", \"a\"]; }\nconst p = new Part();\np.next = new Part();\np.next.next = p;\nconsole.log(p.names.sort().join(), new Map([[1, [\"a\"]]]).size, `${1.5}`, parseFloat(\"2.5\"));\n",
    ),
    // A generic function that gives an array, and an array of generic functions.
    (
        "gives_array",
        "type Wrap = <T>(x: T) => T[];\nconst n = [\"b\", \"a\"].sort().join();\nconst f: Wrap = (x) => (n === \"\" ? [] : [x]);\nconst u: unknown = f;\nconsole.log(f(1).length, typeof u);\n",
    ),
    (
        "array_of_generic",
        "type Id = <T>(x: T) => T;\nconst n = [\"b\", \"a\"].sort().join();\nconst f: Id = (x) => { if (n === \"\") console.log(n); return x; };\nconst fs: Id[] = [f];\nconst u: unknown = fs;\nconsole.log(fs[0](1), typeof u);\n",
    ),
    // One type written as JSON by the program's first generated function, and by its second.
    ("json", "console.log(JSON.stringify([[1, 2], [3]]));\n"),
    (
        "json_second",
        "console.log(JSON.stringify([\"a\"]), JSON.stringify([[1, 2], [3]]));\n",
    ),
    // `replace` gives a method a closure literal, and calls the version of the method made for it,
    // by a name with the closure's number: the program's first number here, and a later one there.
    ("replace", "console.log(\"a&b\".replace(/&/g, \"+\"));\n"),
    (
        "replace_later",
        "function same(a: unknown, b: unknown): boolean { return a === b; }\ntype Base = { href?: string };\nconst b: Base = { href: \"x\" + 1 };\nfunction text(o: Record<string, string | undefined>): string { return Object.entries(o).join().replace(/x/g, \"+\"); }\nconsole.log(text(b as Record<string, string | undefined>), same(b, b));\n",
    ),
];

/// [`PROGRAMS`], lowered with question `drop` left out.
fn programs(drop: Option<&str>) -> (Codes, usize) {
    let dir = test_dir::TestDir::new();
    let mut codes = Codes::new();
    let mut again = 0;
    for (name, src) in PROGRAMS {
        let file = dir.path().join(format!("{name}.velt"));
        std::fs::write(&file, src).unwrap();
        let n = add(&file, dir.path(), drop, &mut codes);
        again += n.unwrap_or_else(|| panic!("{name} does not build"));
    }
    (codes, again)
}

#[test]
fn the_answers_a_function_got_decide_its_code() {
    let (codes, again) = programs(None);
    // Most of std is asked the same in all of them: without this the test compares nothing.
    assert!(again > 1000, "only {again} functions had a version already");
    assert_eq!(wrong(&codes), Vec::<String>::new());
}

/// What the program has elsewhere is no question of a function whose types have nothing to do with
/// it: beside a shaped record, the drop of an error asks what it asks in a program without one, so
/// one kept version serves both.
#[test]
fn a_function_asks_nothing_about_a_record_elsewhere() {
    let plain = "const e = new Error(\"a\");\nconst f = e;\nconsole.log(e.message, f.name);\n";
    let record = "const r: Record<string, number> = { a: 1 };\nconsole.log(r.a);\n";
    let dir = test_dir::TestDir::new();
    let mut found = vec![];
    for (name, more) in [("alone", ""), ("record", record)] {
        let file = dir.path().join(format!("{name}.velt"));
        std::fs::write(&file, format!("{plain}{more}")).unwrap();
        let mut codes = Codes::new();
        add(&file, dir.path(), None, &mut codes).expect("it builds");
        let of = |k: &&(String, String)| {
            k.0.starts_with("_Gobjdrop_") && k.0.ends_with("errors_3a_3aError")
        };
        let mut asked: Vec<&String> = codes.keys().filter(of).map(|k| &k.1).collect();
        asked.dedup();
        assert_eq!(asked.len(), 1, "{name}");
        found.push(asked[0].clone());
    }
    assert_eq!(found[0], found[1]);
}

/// The comparison sees a question that isn't noted.
#[test]
fn a_question_left_out_shows() {
    let (codes, _) = programs(Some("unwind_pads"));
    assert!(!wrong(&codes).is_empty());
}

fn goldens(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let (path, name) = (entry.path(), entry.file_name());
        let name = name.to_string_lossy();
        if name.starts_with('_') || name == "errors" {
            continue;
        }
        if path.is_dir() {
            goldens(&path, out);
        } else if name.ends_with(".velt") {
            out.push(path);
        }
    }
}

/// The goldens, in one order.
fn all_goldens() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden");
    let mut files = vec![];
    goldens(&root, &mut files);
    files.sort();
    files
}

/// The goldens of these names.
fn named(names: &[&str]) -> Vec<PathBuf> {
    let mut files = all_goldens();
    files.retain(|f| {
        let name = f.file_stem().unwrap_or_default().to_string_lossy();
        names.contains(&&*name)
    });
    assert_eq!(files.len(), names.len(), "{files:?}");
    files
}

/// A few of the goldens, all over the list.
#[test]
fn some_goldens() {
    let files: Vec<PathBuf> = all_goldens().into_iter().step_by(400).collect();
    compare(files);
}

/// Two programs whose generic function types have one text and are two types (they differ in what their
/// type parameters extend): what is made for them has two names.
#[test]
fn types_of_one_text_have_names_of_their_own() {
    compare(named(&[
        "overload_set_casts_generic",
        "record_view_function_plain",
    ]));
}

/// Two programs with one closure each that changes a variable, at the same place of the same module and in files
/// of other names: a task's report of the change names the file.
#[test]
fn a_file_s_name_in_a_report_is_asked_for() {
    compare(named(&[
        "shared_fn_panics_route_captured_array_let",
        "shared_fn_panics_route_map_let",
    ]));
}

/// One program has several functions of one symbol, which get a number each, and the other has one: what calls
/// one of them has the number too.
#[test]
fn a_call_of_one_of_two_functions_of_one_symbol_is_the_program_s_own() {
    compare(named(&[
        "any_call_reads_first_reached",
        "literal_accessor_contexts",
    ]));
}

/// The keys an object keeps are compared with the `any` table of a type that one program holds as `any` and the
/// other doesn't, which has only the table's mark (`Cx::table_mark`): the same code.
#[test]
fn a_table_s_mark_is_the_table_to_code_that_compares() {
    compare(named(&[
        "any_view_other_elements",
        "can_throw_view_accessors",
    ]));
}

/// Whether an `any` may hold a value of a type is what the type's table says, which one program builds when
/// a function names it and the other once an object is made: not what that function told.
#[test]
fn what_a_table_says_is_not_told_by_who_names_it() {
    compare(named(&[
        "any_key_record_compound_string",
        "proxy_record_throws_shapes",
    ]));
    compare(named(&["freeze_parsed_define", "freeze_parsed_key"]));
}

/// A function that writes lists tells so only in a program that asks which lists are written, for its
/// module constants: that is a question of the function.
#[test]
fn whether_writes_of_lists_are_told_is_asked() {
    compare(named(&["spawn_fn_value_args", "spawn_promise_forms"]));
}

#[test]
#[ignore = "lowers every golden: by hand, for a change of what lowering asks (lower/record.rs)"]
fn every_golden() {
    let mut files = all_goldens();
    if let Ok(part) = std::env::var("VELT_GOLDEN") {
        files.retain(|f| f.to_string_lossy().contains(&part));
    }
    if let Ok(shard) = std::env::var("VELT_GOLDEN_SHARD") {
        let (i, n) = shard.split_once('/').expect("VELT_GOLDEN_SHARD: <i>/<n>");
        let (i, n): (usize, usize) = (i.parse().unwrap(), n.parse().unwrap());
        files = files.into_iter().skip(i - 1).step_by(n).collect();
    }
    compare(files);
}

/// Lowers `files` and compares what their functions asked and the code they got.
fn compare(files: Vec<PathBuf>) {
    let next = AtomicUsize::new(0);
    let dir = test_dir::TestDir::new();
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get());
    let other = std::sync::Mutex::new(vec![]);
    let parts: Vec<(Codes, usize)> = std::thread::scope(|s| {
        let all: Vec<_> = (0..workers)
            .map(|w| {
                let (next, files, dir) = (&next, &files, dir.path().join(w.to_string()));
                let other = &other;
                s.spawn(move || {
                    let mut codes = Codes::new();
                    let mut again = 0;
                    while let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                        again += add(file, &dir, None, &mut codes).unwrap_or(0);
                        if lowered(file, &dir, false) != lowered(file, &dir, true) {
                            other.lock().unwrap().push(file.clone());
                        }
                    }
                    (codes, again)
                })
            })
            .collect();
        all.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let mut codes = Codes::new();
    let mut again = 0;
    for (part, n) in parts {
        again += n;
        for (k, c) in part {
            codes.entry(k).or_default().extend(c);
        }
    }
    eprintln!("{} versions, {again} uses of one a worker had", codes.len());
    // Before it is judged: whoever compares it with others wants it either way.
    if let Some(to) = std::env::var_os("VELT_ASKED_CODES") {
        std::fs::write(to, written(&codes)).unwrap();
    }
    let other = other.into_inner().unwrap();
    assert!(other.is_empty(), "other programs when asked: {other:?}");
    let wrong = wrong(&codes);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// What several runs of [`every_golden`] on parts of the goldens wrote, compared with each other.
#[test]
#[ignore = "compares the files in $VELT_ASKED_CODES"]
fn goldens_compared_apart() {
    let dir = std::env::var_os("VELT_ASKED_CODES").expect("VELT_ASKED_CODES: a directory");
    let mut codes = Codes::new();
    let mut files = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        read_into(
            &std::fs::read_to_string(entry.unwrap().path()).unwrap(),
            &mut codes,
        );
        files += 1;
    }
    eprintln!("{} versions of {files} runs", codes.len());
    assert!(files > 1, "{files} files: nothing to compare");
    let wrong = wrong(&codes);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Two runs that each found nothing find what differs between them.
#[test]
fn what_two_runs_wrote_is_compared() {
    let one = |code: &str, program: &str| {
        let versions = [(code.to_string(), program.to_string())].into();
        let key = ("_Gdrop_x".to_string(), "asked".to_string());
        Codes::from([(key, versions)])
    };
    let mut both = Codes::new();
    for (code, program) in [("1 a", "first"), ("1 a", "again"), ("2 a", "second")] {
        let codes = one(code, program);
        assert_eq!(wrong(&codes), Vec::<String>::new());
        read_into(&written(&codes), &mut both);
    }
    assert_eq!(wrong(&both).len(), 1);
}

/// What `file` is lowered to, kept or not what its functions ask; `None` where it doesn't build.
fn lowered(file: &Path, dir: &Path, asked: bool) -> Option<Vec<u8>> {
    let mut c = no_window::command(env!("CARGO_BIN_EXE_velt"));
    c.arg("build").arg(file).args(["--emit", "vir"]);
    // Both ways to build are compared elsewhere (units_code.rs): a program's first build may be a
    // whole one and its next from std's unit.
    c.env("VELT_HOME", dir.join("home"))
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_UNITS", "off")
        .env_remove("VELT_ASKED");
    if asked {
        c.env("VELT_ASKED", dir.join("asked"));
    }
    let out = c.output().unwrap();
    out.status.success().then_some(out.stdout)
}

/// A build that keeps what its functions ask is the build that doesn't.
#[test]
fn keeping_what_is_asked_changes_no_program() {
    let dir = test_dir::TestDir::new();
    for (name, src) in PROGRAMS {
        let file = dir.path().join(format!("{name}.velt"));
        std::fs::write(&file, src).unwrap();
        let plain = lowered(&file, dir.path(), false).expect("it builds");
        assert!(!plain.is_empty(), "{name}");
        assert!(lowered(&file, dir.path(), true) == Some(plain), "{name}");
    }
}

/// Kinds of question no later build can ask (lower/keep/again.rs): a function that asked one is
/// lowered each time. Keep it short: a new question gets its line in the table there.
const NOT_ASKED_AGAIN: [&str; 8] = [
    // Of a place in a body, not of a definition.
    "called_fn",
    "stores_of_rest",
    // In the order the program came to them.
    "generic_slot",
    "proxy_new",
    "shape",
    // Rare.
    "std_fn",
    "value_wrap",
    "wasm_twin",
];

/// Asked again at the end of the pass, a question has the answer it had, whichever is asked first.
#[test]
fn a_question_asked_again_has_its_answer() {
    let dir = test_dir::TestDir::new();
    let mut all = 0;
    for (name, src) in PROGRAMS {
        let file = dir.path().join(format!("{name}.velt"));
        std::fs::write(&file, src).unwrap();
        let mut c = no_window::command(env!("CARGO_BIN_EXE_velt"));
        c.arg("build").arg(&file).args(["--emit", "vir"]);
        c.env("VELT_HOME", dir.path().join("home"))
            .env("VELT_BUILD_STAMP", "off")
            .env("VELT_ASKED", dir.path().join("asked"))
            .env("VELT_ASKED_AGAIN", "1");
        let out = c.output().unwrap();
        assert!(out.status.success(), "{name} does not build");
        for line in String::from_utf8_lossy(&out.stderr).lines() {
            assert!(!line.starts_with("again-wrong"), "{name}: {line}");
            let ["again", what, asked, none, _] = line.split(' ').collect::<Vec<_>>()[..] else {
                continue;
            };
            let known = none == "0" || NOT_ASKED_AGAIN.contains(&what);
            assert!(
                known,
                "{name}: `{what}` can't be asked again: {none} of {asked}"
            );
            all += asked.parse::<usize>().unwrap();
        }
    }
    assert!(all > 100_000, "only {all} questions were asked again");
}

/// Reads that once went round the questions: a function kept with one missing would have been
/// wrong. Each with two programs, the function it was found in, and the question it is now; without
/// one, the function is the second program's own. Two have an answer no program can change:
/// `hook_call_keys` (std's own code calls all of its names, or none) and `typed_array_base` (which
/// of std's classes the typed arrays extend), which is left out here.
const READS: [(&str, &str, &str, &str, Option<&str>); 14] = [
    (
        "the frame of a called `async` function",
        "setTimeout(() => console.log(1), 1);\n",
        "class N { s = \"a\"; }\nconst m = new WeakMap<object, string>();\nconst n = new N();\nm.set(n, \"x\");\nsetTimeout(() => console.log(m.get(n)), 1);\n",
        "P6timers",
        Some("frame (std/prelude/timers::fireOnce"),
    ),
    (
        "whether a method is called through its class's table",
        "console.log(new Date(0).toISOString());\n",
        "class Day extends Date { toISOString(): string { return \"day \" + super.toISOString(); } }\nconst d: Date = new Day(0);\nconsole.log(d.toISOString(), new Date(0).toISOString());\n",
        "P4dateN4DateM11toISOString",
        Some("has_header std/prelude/date::Date"),
    ),
    (
        "whether a callee is given its caller's place",
        "const o: any = { a: 1 };\nconsole.log(Reflect.has(o, \"a\"));\n",
        "const o: any = { a: 1 };\nconsole.log(Reflect.has(o, \"a\"));\nclass P { get a(): number { return 1; } }\nconst p: any = new Proxy(new P(), { has(): boolean { return true; } });\nconsole.log(Reflect.has(p, \"a\"));\n",
        "P7reflectN7ReflectM3has",
        Some("tracks_caller "),
    ),
    (
        "what a callee throws",
        "function f(n: number): number {\n  return n;\n}\nconsole.log(f(1));\n",
        "function f(n: number): number {\n  if (n > 1) throw new Error(\"no\");\n  return n;\n}\nconsole.log(f(1));\n",
        "_V4main",
        Some("instance_throws (f,"),
    ),
    (
        "the program's classes an `any` may hold",
        "const u: any = [1, \"a\"];\nconsole.log(`${u}`);\n",
        "class P { toString(): string { return \"P!\"; } }\nconst u: any = [1, new P()];\nconsole.log(`${u}`);\n",
        "P9any__textN9anyString",
        Some("def "),
    ),
    (
        "the generators an `any` holds",
        "function* g(fail: boolean): Generator<number> { yield 1; if (fail) throw new Error(\"x\"); }\nconst a: any = g(true);\ntry { for (const v of a as Generator<number>) console.log(v); } catch (e) { console.log(\"caught\"); }\n",
        "function* h(): Generator<string> { yield \"s\"; }\nconst b: any = h();\nconsole.log(typeof b);\nfunction* g(fail: boolean): Generator<number> { yield 1; if (fail) throw new Error(\"x\"); }\nconst a: any = g(true);\ntry { for (const v of a as Generator<number>) console.log(v); } catch (e) { console.log(\"caught\"); }\n",
        "_V4main",
        Some("held_generators std/prelude/iter::Generator"),
    ),
    (
        "the classes extending one an `any` holds",
        "class A { n: number = 1; }\nclass B extends A { m: string = \"b\"; }\nconst a: any = new A();\nconst k: string = [\"n\", \"m\"][0];\nconsole.log(a[k]);\n",
        "class A { n: number = 1; }\nclass B extends A { m: string = \"b\"; }\nconst a: any = new A();\nconst k: string = [\"n\", \"m\"][0];\nconsole.log(a[k]);\nclass C extends A { o: string = \"c\"; }\nconst c: any = new C();\nconsole.log(typeof c);\n",
        "_Ganyget_1A",
        Some("any_subclasses A"),
    ),
    (
        "the instances of a class extending a generic one",
        "class A<T> { constructor(public n: T) {} }\nclass B<T> extends A<T> { m: number = 1; }\nconst xs: any[] = [new A<number>(1), new B<number>(2)];\nconst k: string = [\"n\", \"m\"][0];\nfor (const x of xs) console.log(x[k]);\n",
        "class A<T> { constructor(public n: T) {} }\nclass B<T> extends A<T> { m: number = 1; }\nconst xs: any[] = [new A<number>(1), new B<number>(2)];\nconst k: string = [\"n\", \"m\"][0];\nfor (const x of xs) console.log(x[k]);\nconst more: any = new B<string>(\"x\");\nconst other: any = new B<number>(3);\nclass C<T, U> extends A<T> { constructor(n: T, public u: U) { super(n); } }\nconst c: any[] = [new C<number, string>(1, \"a\"), new C<number, boolean>(1, true)];\nconsole.log(c.length, typeof more, typeof other);\n",
        "_Ganyget_10A_3cf64_3e",
        Some("instances_as "),
    ),
    (
        "the types an object with more keys comes from, for one type",
        "type P = { n: number };\nconst u: any = { n: 1, more: \"m\" };\nconst p = u as P;\nconsole.log(JSON.stringify(p));\n",
        "type P = { n: number };\nconst u: any = { n: 1, more: \"m\" };\nconst p = u as P;\nconsole.log(JSON.stringify(p));\nconst v: any = { n: 2, other: true };\nconsole.log(JSON.stringify(v as P));\n",
        "_7b_20n_3a_20f64_20_7d",
        Some("extra_sources ({ n"),
    ),
    (
        "the types an object with more keys comes from",
        "type P = { n: number };\nconst u: any = { n: 1, more: \"m\" };\nconst p = u as P;\nconsole.log(JSON.stringify(p));\n",
        "type P = { n: number };\nconst u: any = { n: 1, more: \"m\" };\nconst p = u as P;\nconsole.log(JSON.stringify(p));\nconst v: any = { n: 2, other: true };\nconsole.log(JSON.stringify(v as P));\n",
        "_7b_20n_3a_20f64_20_7d",
        Some("extra_tags "),
    ),
    (
        "the arrows with a default that a call through `any` fills in",
        "const f: any = (a: number, b = 2) => a + b;\nconsole.log(f(1));\n",
        "const f: any = (a: number, b = 2) => a + b;\nconsole.log(f(1));\nconst g: any = (a: number, b = 5) => a * b;\nconsole.log(g(3));\n",
        "_Garrowdefault_3f64",
        Some("arrow_defaults (1, f64)"),
    ),
    (
        "the bit of a symbol's name among those asked for",
        "const one: unique symbol = Symbol(\"one\");\nclass O { [one] = 1; a = 1; }\nconst p: any = new Proxy({ n: 1 }, {});\nconst o: any = new O();\nconst c = { ...o };\nconsole.log(c[one], p.n);\n",
        "const again: unique symbol = Symbol(\"again\");\nclass Z { [again] = 1; b = 1; }\nconst z: any = new Z();\nconst d = { ...z };\nconsole.log(d[again]);\nconst one: unique symbol = Symbol(\"one\");\nclass O { [one] = 1; a = 1; }\nconst p: any = new Proxy({ n: 1 }, {});\nconst o: any = new O();\nconst c = { ...o };\nconsole.log(c[one], p.n);\n",
        "_V4main",
        Some("symbol_bit \"\\u{ffff}Symbol(one)\""),
    ),
    (
        "the counted classes a task's copy of an interface value may hold",
        "interface Named { name(): string; }\nclass A implements Named { constructor(private n: string) {} name(): string { return this.n; } }\nfunction later(x: Named): void { setTimeout(() => console.log(x.name()), 1); }\nlater(new A(\"a\"));\n",
        "interface Named { name(): string; }\nclass A implements Named { constructor(private n: string) {} name(): string { return this.n; } }\nfunction later(x: Named): void { setTimeout(() => console.log(x.name()), 1); }\nlater(new A(\"a\"));\nclass Mine implements Named { n: number = 1; name(): string { return \"m\" + this.n; } }\nlater(new Mine());\n",
        "_Genv_transfer__V5later",
        Some("own_class_roots "),
    ),
    (
        "std's own names called through `any`",
        "const m: any = new Map<string, number>([[\"a\", 1]]);\nfor (const x of m) console.log(typeof x);\n",
        "class Bag extends Set<string> { tag: number = 1; }\nconst m: any = new Bag([\"a\"]);\nfor (const x of m) console.log(typeof x);\n",
        "_Ganycall_",
        Some("hook_call_keys "),
    ),
];

/// What the functions of `src` with `part` in their symbol asked in the last pass, and whether each
/// is the program's own.
fn asked_by(dir: &Path, name: &str, src: &str, part: &str) -> Vec<(bool, String)> {
    let file = dir.join(format!("{name}.velt"));
    std::fs::write(&file, src).unwrap();
    let asked = dir.join("asked");
    let mut c = no_window::command(env!("CARGO_BIN_EXE_velt"));
    c.arg("build").arg(&file).args(["--emit", "vir"]);
    c.env("VELT_HOME", dir.join("home"))
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_ASKED", &asked)
        .env("VELT_ASKED_NAME", name)
        .env("VELT_ASKED_TEXTS", "1");
    let out = c.output().unwrap();
    assert!(
        out.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let lines = std::fs::read_to_string(asked.join(format!("{name}.asked"))).unwrap();
    (lines.lines())
        .map(|l| l.split(' ').collect::<Vec<_>>())
        .filter(|f| f[0].contains(part) && f[2] != "-")
        .map(|f| {
            let asked = std::fs::read_to_string(asked.join("texts").join(f[3])).unwrap();
            (f[1] != "-", asked)
        })
        .collect()
}

#[test]
fn what_once_went_round_the_questions_is_one() {
    let dir = test_dir::TestDir::new();
    for (i, (read, a, b, part, question)) in READS.into_iter().enumerate() {
        let one = asked_by(dir.path(), &format!("r{i}_a"), a, part);
        let other = asked_by(dir.path(), &format!("r{i}_b"), b, part);
        assert!(!one.is_empty() && !other.is_empty(), "{read}: no {part}");
        let Some(question) = question else {
            assert!(other.iter().any(|(own, _)| *own), "{read}: {part} is kept");
            continue;
        };
        let asks = |all: &[(bool, String)]| -> Vec<String> {
            let mut out: Vec<String> = (all.iter())
                .flat_map(|(_, q)| q.lines())
                .filter(|q| q.starts_with(question))
                .map(String::from)
                .collect();
            out.sort();
            out.dedup();
            out
        };
        assert!(
            !asks(&one).is_empty(),
            "{read}: {part} doesn't ask `{question}`"
        );
        // These have one answer in both: that they are asked is what was missing.
        let same = ["frame (", "tracks_caller ", "hook_call_keys "];
        if !same.iter().any(|q| question.starts_with(q)) {
            assert_ne!(
                asks(&one),
                asks(&other),
                "{read}: the same answers to `{question}`"
            );
        }
    }
}
