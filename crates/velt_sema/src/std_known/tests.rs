//! What the table says of a function, for each reason a body can matter to a program, what a
//! program can bring that turns an answer off, and files that are no table.

use std::cell::RefCell;

use velt_syntax::ast;

use super::file::{CLOSED, CLOSED_BEYOND, KEEPS_THIS, NEW, PLAIN, SKIPS, SKIPS_BEYOND};
use super::{StdKnown, KEY_FOR_TESTS as KEY};
use crate::script_locals::sema_tests::programs;
use crate::{CheckOptions, Loads, SEMA_STACK_BUDGET, SEMA_STACK_BYTES};

thread_local! {
    /// The names of the functions the last check on this thread did without the bodies of.
    static SKIPPED: RefCell<Vec<String>> = const { RefCell::new(vec![]) };
}

/// The check on this thread is about to look at its bodies' modes (`apply::modes`).
pub(super) fn note(names: Vec<String>) {
    SKIPPED.set(names);
}

/// A std module of the tests, one function per reason.
const PROBE: &str = r#"
import { helperThrows, helperPlain } from "./probe_other";

export class ProbeError extends Error {}

export interface Thing { act(): void throws ProbeError }

export class Base {
  n = 0;
  step(): number throws ProbeError { if (this.n > 3) { throw new ProbeError("n"); } return this.n; }
  twice(): number throws ProbeError { return this.step() + this.step(); }
}

export function plain(n: number): number { return n + 1; }
export function throwsOne(n: number): number { if (n > 3) { throw new ProbeError("n"); } return n; }
export function callsOne(n: number): number { return throwsOne(n) + plain(n); }
export function callsOther(n: number): number { return helperThrows(n) + helperPlain(n); }
export function recursive(n: number): number { return n < 1 ? throwsOne(n) : recursive(n - 1); }
export function textOfError(): string { return new ProbeError("n").toString(); }
export function usesBase(b: Base): number throws ProbeError { return b.step(); }
export function changes(xs: number[]): void { xs.push(1); }
export function points(s: string): number { return [...s].length as number; }
export function callsPoints(s: string): number { return points(s) + 1; }

export function throughInterface(t: Thing): void { t.act(); }
export function throughValue(f: () => void): void { f(); }
export function throughAny(a: any): any { return a.x(); }
export function generic<T>(x: T): T { return x; }
export function walks(xs: Iterable<number>): number { let n = 0; for (const x of xs) { n += x; } return n; }
export function holdsCode(xs: (() => void)[]): number { return xs.length as number; }
export function holdsPromise(p: Promise<number>[]): number { return p.length as number; }
export async function awaits(p: Promise<number>): Promise<number> { return await p; }
export async function awaitsOwn(): Promise<number> { return await one(); }
async function one(): Promise<number> { return 1; }

export function plainText(s: string, n?: number, up: boolean = false): string { return up || (n ?? 1) > 2 ? s : "no"; }
export function callsPlain(n: number): number { return plain(n) + plain(n); }
export function inAny(n: number): number { const held: any = n; return held === 1 ? 1 : 2; }
export function toAny(n: number): number { return inAny(n); }
export function inRecord(n: number): number { const r: Record<string, number> = {}; r["n"] = n; return r["n"]; }
export function toRecord(n: number): number { return inRecord(n); }
export function* counts(n: number): Generator<number> { try { yield n; } catch (e) { yield 0; } }
export function toCounts(n: number): Generator<number> { return counts(n); }
export function inObject(n: number): number { const o = { n }; return o.n; }
export function toObject(n: number): number { return inObject(n) + plain(n); }

export function asks(f: (n: number) => boolean): boolean { return f(1); }
export function asksMaybe(f: ((n: number) => boolean) | null = null): boolean { return f != null ? asks(f) : false; }
export function isOne(n: number): boolean { return n === 1; }
export function gives(n: number): boolean { return asks((x) => x === n); }
export function givesNone(n: number): boolean { return asksMaybe(); }
export function givesNamed(n: number): boolean { const same = (x: number) => x === n; return asks(isOne) && asks(same); }
export function givesOn(f: (n: number) => boolean): boolean { return asks((x) => asks((y) => f(x + y))); }
export function givesGiven(n: number): boolean { return givesOn((x) => x > n); }
export function givesOpen(n: number): boolean { return asks((x) => { throughValue(() => {}); walks([] as Iterable<number>); return x === n; }); }
export let heldFn: (n: number) => boolean = isOne;
export function givesHeld(n: number): boolean { return asks(heldFn); }
export function swaps(f: (n: number) => boolean): boolean { const other = () => { f = heldFn; }; other(); return asks((x) => f(x)) && f(1); }
export function givesSwaps(n: number): boolean { return swaps(isOne); }
export function byDefault(f: (n: number) => boolean = heldFn): boolean { return f(1); }
export function givesDefault(n: number): boolean { return byDefault(); }
export function givesUndefined(n: number): boolean { return byDefault(undefined); }
export function handsOn(f?: (n: number) => boolean): boolean { return byDefault(f); }
export function givesNothing(n: number): boolean { return handsOn(); }
export function writesInFor(f: (n: number) => boolean): boolean { for (f of [heldFn]) { f(1); } return f(1); }
export function givesInFor(n: number): boolean { return writesInFor(isOne); }
export function writesApart(f: (n: number) => boolean): boolean { [f] = [heldFn]; return f(1); }
export function givesApart(n: number): boolean { return writesApart(isOne); }
export function wraps<F extends (n: number) => boolean>(f: F): boolean { return asks(f); }
export function givesWraps(n: number): boolean { return wraps(isOne); }
export function givesWrapsHeld(n: number): boolean { return wraps(heldFn); }
export function either(f: string | ((n: number) => boolean)): boolean { return typeof f === "function" ? f(1) : false; }
export function givesEither(n: number): boolean { return either(heldFn); }
export function writesLater(f: (n: number) => boolean): boolean { let is = false; for (let i = 0; i < 2; i++) { is = f(i); try { is = f(1); } catch (e) { f = heldFn; } } return is; }
export function givesLater(n: number): boolean { return writesLater(isOne); }
export interface Asked { ask(n: number): boolean; }
export class AskedHeld implements Asked { ask(n: number): boolean { return heldFn(n); } }
export function inValue<T extends Asked>(x: T): boolean { return x.ask(1); }
export function givesInValue(n: number): boolean { return inValue(new AskedHeld()); }
export function inList(fs: ((n: number) => boolean)[]): boolean { return fs[0]!(1); }
export function givesInList(n: number): boolean { return inList([heldFn]); }
export function asksAgain(f: (n: number) => boolean, n: number): boolean { return n > 0 ? asksAgain(heldFn, n - 1) : f(n); }
export function givesAgain(n: number): boolean { return asksAgain(isOne, n); }

export class Cell<T> { constructor(public held: T) {} }
export class CellOf<T> extends Cell<T> {}
export class Counter { at: Cell<number> = new Cell<number>(0); last: CellOf<string>[] = []; }
export class Queue { due: Cell<() => void>[] = []; }
export function inField(c: Counter): number { return c.at.held; }
export function codeInField(q: Queue): number { return q.due.length as number; }
export function cellOfCode(c: CellOf<() => void>): number { return 1; }
export function cellOfOwn<T>(c: CellOf<T>): number { return 1; }

export class Kept {
  constructor(public xs: number[]) { this.put(1); }
  put(n: number): void { this.xs.push(n); }
  given(): number[] { return this.xs; }
  copied(): number[] { return this.given().slice(); }
  itself(): Kept { return this; }
}
export class Listed { constructor() { listed.push(this); } }
let listed: Listed[] = [];
let counted = 0;
export function usesState(): number { counted++; return counted; }
export function reachesState(n: number): number { return usesState() + n; }
export function callsReaching(n: number): number { return reachesState(n); }
export class Counts { [Symbol.dispose](): void { counted++; } }
export function endsCounts(n: number): number { const c = new Counts(); c[Symbol.dispose](); return n; }
export function callsEnding(n: number): number { return endsCounts(n); }
// The check follows no drop in a body of std's: this one is left out.
export function dropsCounts(n: number): number { const c = new Counts(); return n; }
export function makes(n: number): number[] { return [n]; }
export function makesToo(n: number): number[] { return makes(n); }
export function givesBack(xs: number[]): number[] { return xs; }
"#;

const OTHER: &str = r#"
export class OtherError extends Error {}
export function helperThrows(n: number): number { if (n > 5) { throw new OtherError("n"); } return n; }
export function helperPlain(n: number): number { return n; }
"#;

/// A module with nothing in it, of file `file`.
fn blank(file: velt_common::FileId) -> crate::SourceModule {
    crate::SourceModule {
        path: String::new(),
        is_std: false,
        package: None,
        extra: false,
        worker_class: Default::default(),
        file,
        ast: velt_syntax::parse_file(file, "").0.into(),
        imports: Default::default(),
        jsx_runtime: None,
        lazy_bodies: Default::default(),
    }
}

/// `src` with the std it reaches and std's modules of the tests, whose names it can use when it
/// imports them.
fn load(src: &str) -> programs::Loaded {
    let mut l = programs::load_src(src);
    let probe = [
        (
            "std/probe",
            PROBE,
            Some(("./probe_other", "std/probe_other")),
        ),
        ("std/probe_other", OTHER, None),
    ];
    for (path, text, import) in probe {
        let file = l.sm.add(format!("{path}.velt"), text.to_string());
        let (ast, errors) = velt_syntax::parse_file(file, text);
        assert!(errors.is_empty(), "{errors:?}");
        l.modules.push(crate::SourceModule {
            path: path.to_string(),
            is_std: true,
            package: None,
            extra: false,
            worker_class: Default::default(),
            file,
            ast: ast.into(),
            imports: (import.into_iter())
                .map(|(spec, path)| (spec.to_string(), path.to_string()))
                .collect(),
            jsx_runtime: None,
            lazy_bodies: Default::default(),
        });
    }
    // The prelude's index, which a check of all of std has and the tests' loader leaves out.
    let prelude: Vec<(String, String)> = (l.modules.iter())
        .filter_map(|m| m.path.strip_prefix("std/prelude/"))
        .filter(|name| !name.contains('/'))
        .map(|name| (format!("./{name}"), format!("std/prelude/{name}")))
        .collect();
    let mut index = crate::SourceModule {
        path: super::make::PRELUDE.to_string(),
        imports: prelude.into(),
        ..blank(l.sm.add("index.velt", String::new()))
    };
    index.is_std = true;
    l.modules.push(index);
    let root = &mut l.modules[l.root];
    let imports = (root.ast.items.iter()).filter_map(|i| match &i.kind {
        ast::ItemKind::Import(i) => Some(i.from.clone()),
        _ => None,
    });
    let probe = imports
        .filter(|spec| spec == "velt/probe")
        .collect::<Vec<_>>();
    (root.imports).extend(
        probe
            .into_iter()
            .map(|spec| (spec, "std/probe".to_string())),
    );
    l
}

/// Checks `l` on a thread with sema's stack: its errors, and what `read` reads there.
fn checked<T: Send>(
    l: &programs::Loaded,
    opts: CheckOptions,
    known: Option<&StdKnown>,
    read: impl Fn() -> T + Send + Sync,
) -> (Vec<String>, T) {
    std::thread::scope(|s| {
        let run = || {
            let (none, kept) = (|_: &[String]| None, crate::StdLoads::default());
            let loads = known.map(|_| Loads {
                run: &none,
                kept: &kept,
                prebuilt: None,
                entries: None,
                serves: true,
                entry_facts: None,
                known,
                same: None,
            });
            let (modules, budget) = (&l.modules, SEMA_STACK_BUDGET);
            let (out, _) = crate::check_timed(modules, l.root, opts, &[], None, loads, budget);
            let errors = out.1.iter().map(|d| d.render(&l.sm)).collect();
            (errors, read())
        };
        let spawned = std::thread::Builder::new()
            .stack_size(SEMA_STACK_BYTES)
            .spawn_scoped(s, run);
        spawned.expect("sema thread").join().expect("sema thread")
    })
}

/// The table's bytes from a check of all the std `src` reaches and the tests' modules. One check
/// at a time keeps its table (`make::MADE`).
fn table(src: &str) -> Vec<u8> {
    made(src).encode(&KEY, |file| Some([file.0 as u8; 32]))
}

/// What the check of all the std `src` reaches found.
fn made(src: &str) -> super::Made {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let opts = CheckOptions {
        require_main: false,
        eager_std: true,
        check_only: true,
        make_std_known: true,
        ..CheckOptions::default()
    };
    let l = load(src);
    let (errors, ()) = checked(&l, opts, None, || ());
    assert_eq!(errors, Vec::<String>::new());
    super::take_made().expect("a table")
}

fn open(bytes: Vec<u8>) -> StdKnown {
    StdKnown::open(bytes, &KEY).expect("a whole table")
}

/// What `known` says of function `name` of the tests' module: its flags and what it throws.
fn says(known: &StdKnown, name: &str) -> (u16, Vec<String>) {
    // (Declared, not called: a method has no word before its name.)
    let at = [("function ", "("), ("function ", "<"), ("", "(")].iter();
    let at = at.filter_map(|(word, end)| {
        let found = PROBE.find(&format!(" {word}{name}{end}"))?;
        Some(found + word.len())
    });
    let at = at.min();
    let functions = known.functions("std/probe");
    let owner = ["step", "twice"].contains(&name).then_some("Base.");
    let full = format!("std/probe::{}{name}", owner.unwrap_or_default());
    let at = at.expect(name) as u32 + 1;
    let record = (known.find(&functions, at, super::tag(&full), false))
        .unwrap_or_else(|| panic!("no record of {full}"));
    let throws = known.set(record.throws).expect("a set");
    let short = |n: &str| n.rsplit("::").next().unwrap_or(n).to_string();
    (record.flags, throws.into_iter().map(short).collect())
}

/// What the passes over a program's bodies ask of a body the check doesn't have: is what the
/// function gives a new value, does a method keep its `this` to itself?
#[test]
fn the_table_says_what_is_new() {
    let known = open(table("function main() {}"));
    let functions = known.functions("std/probe");
    let of = |name: &str| {
        let (class, own) = name.split_once('.').unwrap_or(("", name));
        let from = PROBE.find(&format!("class {class} ")).unwrap_or(0);
        let at = from + PROBE[from..].find(&format!(" {own}(")).expect(name) + 1;
        let tag = super::tag(&format!("std/probe::{name}"));
        let r = known.find(&functions, at as u32, tag, false);
        let flags = r.unwrap_or_else(|| panic!("no record of {name}")).flags;
        (flags & NEW != 0, flags & KEEPS_THIS != 0)
    };
    for (name, new, keeps) in [
        ("makes", true, false),
        ("makesToo", true, false),
        ("givesBack", false, false),
        ("Kept.put", true, true),
        ("Kept.given", false, true),
        ("Kept.copied", true, true),
        ("Kept.itself", false, false),
        ("Kept.constructor", true, false),
        ("Listed.constructor", false, false),
    ] {
        assert_eq!(of(name), (new, keeps), "{name}");
    }
}

#[test]
fn a_function_is_skipped_unless_a_program_could_tell() {
    let known = open(table("function main() {}"));
    let closed = CLOSED | CLOSED_BEYOND;
    let both = closed | SKIPS | SKIPS_BEYOND;
    let mut wrong = vec![];
    for (name, flags, throws) in [
        ("plain", both, &[][..]),
        ("throwsOne", both, &["ProbeError"]),
        ("callsOne", both, &["ProbeError"]),
        ("callsOther", both, &["OtherError"]),
        ("recursive", both, &["ProbeError"]),
        ("usesBase", both, &["Error"]),
        ("changes", both, &[]),
        ("awaitsOwn", both, &["Error"]),
        // It runs a hook (of `[...s]`), whose module nothing imports.
        ("points", CLOSED_BEYOND | SKIPS_BEYOND, &[]),
        ("callsPoints", CLOSED_BEYOND | SKIPS_BEYOND, &[]),
        // What it throws is a program's to say.
        ("throughInterface", 0, &["Error"]),
        ("throughValue", 0, &["Error"]),
        ("walks", 0, &["Error"]),
        ("awaits", 0, &["Error"]),
        // Or its caller's, who gives it what it calls: std's own code there is no guess.
        ("asks", 0, &["Error"]),
        ("asksMaybe", 0, &["Error"]),
        ("givesOn", 0, &["Error"]),
        ("asksAgain", 0, &["Error"]),
        ("gives", both, &["Error"]),
        ("givesNone", both, &["Error"]),
        ("givesNamed", both, &["Error"]),
        ("givesGiven", both, &["Error"]),
        ("givesHeld", 0, &["Error"]),
        ("givesOpen", 0, &["Error"]),
        ("givesAgain", 0, &["Error"]),
        // Written by a closure, left out for a default nobody tells, or behind another type.
        ("swaps", 0, &["Error"]),
        ("givesSwaps", 0, &["Error"]),
        ("givesDefault", 0, &["Error"]),
        ("givesUndefined", 0, &["Error"]),
        ("givesNothing", 0, &["Error"]),
        ("givesInFor", 0, &["Error"]),
        ("givesApart", 0, &["Error"]),
        ("wraps", 0, &["Error"]),
        ("givesWrapsHeld", 0, &["Error"]),
        ("givesEither", 0, &["Error"]),
        ("givesLater", 0, &["Error"]),
        ("givesInValue", 0, &["Error"]),
        ("givesInList", 0, &["Error"]),
        // What it throws is known, but its body is looked at: it uses module state.
        ("usesState", closed, &[]),
        ("reachesState", closed, &[]),
        ("endsCounts", closed, &[]),
        ("callsEnding", closed, &[]),
        // Or it holds code of the program.
        ("generic", closed, &[]),
        // In std, a call through `any` throws nothing but in the modules `any_calls` lists.
        ("throughAny", closed, &[]),
        ("holdsCode", closed, &[]),
        // A field of a generic class's type parameter holds what the class is given.
        ("inField", both, &[]),
        ("codeInField", closed, &[]),
        ("cellOfCode", closed, &[]),
        ("cellOfOwn", closed, &[]),
        ("holdsPromise", closed, &[]),
    ] {
        let throws = throws.iter().map(|t| t.to_string()).collect();
        let (found, thrown) = says(&known, name);
        if (found & both, &thrown) != (flags, &throws) {
            wrong.push((name, found & both, thrown));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// A function that runs code of a module its own doesn't import is skipped only by a check that
/// compares that module too, which the table names.
#[test]
fn a_function_that_runs_a_hook_is_skipped_by_a_check_that_compares_it() {
    let known = open(table("function main() {}"));
    let has = |names: &[String], name: &str| names.iter().any(|n| n == name);
    let names = skipped("function main() {}", &known);
    assert!(
        has(&names, "plain") && !has(&names, "callsPoints"),
        "{names:?}"
    );
    let beyond = known.beyond(["std/probe"].into_iter()).expect("whole");
    assert!(
        beyond.iter().any(|m| m.starts_with("std/lang/hooks/")),
        "{beyond:?}"
    );
    // Not those its imports lead to, which every check that has it has.
    assert!(!beyond.contains(&"std/probe_other"), "{beyond:?}");
    assert_eq!(known.beyond(["std/none"].into_iter()), Some(vec![]));
    let names = skipped("function main() {}", &known.knowing_beyond());
    for name in ["plain", "points", "callsPoints"] {
        assert!(has(&names, name), "{name}: {names:?}");
    }
}

/// The functions of the tests' module a check of `src` with `known` does without the bodies of.
fn skipped(src: &str, known: &StdKnown) -> Vec<String> {
    let opts = CheckOptions {
        check_only: true,
        ..CheckOptions::default()
    };
    let (errors, names) = checked(&load(src), opts, Some(known), || SKIPPED.take());
    assert_eq!(errors, Vec::<String>::new(), "{src}");
    let mut names: Vec<String> = (names.iter())
        .filter_map(|n| n.strip_prefix("std/probe::").map(str::to_string))
        .collect();
    names.sort();
    names
}

/// What a program brings that std's own check hasn't seen turns the answers off: all of them, or
/// those of the functions that call a class it extends.
#[test]
fn a_program_that_brings_code_std_runs_is_checked_with_the_bodies() {
    let known = open(table("function main() {}"));
    let all = skipped("function main() {}", &known);
    let has = |names: &[String], name: &str| names.iter().any(|n| n == name);
    assert!(has(&all, "plain") && has(&all, "usesBase"), "{all:?}");
    assert!(
        !has(&all, "holdsCode") && !has(&all, "throughValue"),
        "{all:?}"
    );
    let extends = "extend string { shout(): string { return this + \"!\"; } }\nfunction main() { console.log(\"a\".shout()); }";
    assert_eq!(skipped(extends, &known), Vec::<String>::new());
    // What std can't come to run changes nothing.
    for (why, src) in [
        (
            "an `extend` block of the program's own class",
            "class Mine { n = 1; }\nextend Mine { twice(): number { return this.n * 2; } }\nfunction main() { console.log(new Mine().twice()); }",
        ),
        (
            "a C function that is given a function",
            "import { CFunction } from \"velt/ffi\";\ndeclare c(\"c\") function atexit(f: CFunction<() => void>): i32;\nfunction main() {}",
        ),
        (
            "a C function that gives one, in a generic type",
            "import { CFunction, Out } from \"velt/ffi\";\ndeclare c(\"c\") function find(f: Out<CFunction<() => void> | null>): i32;\nfunction main() {}",
        ),
        (
            "a C function, and a name for a pointer to a function",
            "import { CFunction, Ptr } from \"velt/ffi\";\ndeclare c(\"c\") function put(p: Ptr<void>): i32;\nfunction main() {}",
        ),
        (
            "a C function, and all of the module that has them",
            "import * as ffi from \"velt/ffi\";\ndeclare c(\"c\") function put(p: ffi.Ptr<void>): i32;\nfunction main() {}",
        ),
        (
            "a C function, and an exported one",
            "import { export as exported, Ptr } from \"velt/ffi\";\ndeclare c(\"c\") function put(p: Ptr<void>): i32;\n@exported(\"mine\") function mine(): void {}\nfunction main() {}",
        ),
        (
            "C functions given numbers, pointers and places for them",
            "import { CString, Out, Ptr } from \"velt/ffi\";\ndeclare c type db;\ndeclare c(\"c\") function open(name: CString, db: Out<Ptr<db> | null>): i32;\ndeclare c(\"c\") function step(db: Ptr<db>, n: i64): Ptr<u8> | null;\nfunction main() {}",
        ),
    ] {
        assert_eq!(skipped(src, &known), all, "{why}");
    }
    // Nor an error class with nothing of its own to run but a constructor.
    let import = "import { Base, ProbeError } from \"velt/probe\";\n";
    let extends = |base: &str, body: &str| {
        let src = format!("{import}class Mine extends {base} {body}\nfunction main() {{ const xs: Mine[] = []; console.log(xs.length); }}");
        skipped(&src, &known)
    };
    for body in [
        "{}",
        "{ message = \"mine\"; }",
        "{ code = 1; constructor(n: number) { super(\"mine\"); this.code = n; } }",
    ] {
        for base in ["Error", "ProbeError"] {
            let some = extends(base, body);
            assert!(all.iter().all(|f| has(&some, f)), "{base} {body}: {some:?}");
        }
    }
    for body in [
        "{ toString(): string { return \"mine\"; } }",
        "{ toString = (): string => \"mine\"; }",
    ] {
        let some = extends("Error", body);
        assert!(has(&some, "throwsOne"), "{body}: {some:?}");
        assert!(!has(&some, "textOfError"), "{body}: {some:?}");
    }
    // Of another class std may make one itself, with its constructor (`speciesNew`).
    let some = extends("Base", "{ constructor(n: number) { super(); } }");
    assert!(
        has(&some, "throwsOne") && !has(&some, "usesBase"),
        "{some:?}"
    );
    // A class of the program that extends one of std's, wherever it is declared: what calls its
    // methods is looked at.
    let body = "{ step(): number { return 1; } }";
    for (why, src) in [
        (
            "a class of the module",
            format!("class Mine extends Base {body}\nfunction main() {{ console.log(new Mine().twice()); }}"),
        ),
        (
            "a class of a function",
            format!("function main() {{ class Mine extends Base {body}\n console.log(new Mine().twice()); }}"),
        ),
        (
            "a class expression",
            format!("function main() {{ const Mine = class extends Base {body};\n console.log(new Mine().twice()); }}"),
        ),
        (
            "a field in the place of a method",
            "class Mine extends Base { step = (): number => 1; }\nfunction main() { console.log(new Mine().twice()); }".to_string(),
        ),
    ] {
        let some = skipped(&format!("{import}{src}"), &known);
        assert!(has(&some, "plain") && has(&some, "callsOne"), "{why}: {some:?}");
        for name in ["usesBase", "Base.step", "Base.twice"] {
            assert!(has(&all, name), "{name}: {all:?}");
            assert!(!has(&some, name), "{why}: {name}: {some:?}");
        }
    }
}

/// The functions of the tests' module that take only texts, numbers and booleans, if anything, and
/// run nothing that has a value of a type that says too little of it (`throwsOne` makes an error,
/// whose `cause` is an `unknown`).
const PLAIN_ONES: [&str; 13] = [
    "awaitsOwn",
    "callsPlain",
    "dropsCounts",
    "gives",
    "givesGiven",
    "givesNamed",
    "givesNone",
    "isOne",
    "makes",
    "makesToo",
    "one",
    "plain",
    "plainText",
];

/// A function is plain when no object of the program can reach it: none is given to it, and
/// nothing it runs, through any number of calls, looks into one whose type doesn't say what it is.
#[test]
fn a_function_no_object_reaches_is_plain() {
    let known = open(table("function main() {}"));
    for name in ["callsPlain", "makes", "makesToo", "plain", "plainText"] {
        assert_ne!(says(&known, name).0 & PLAIN, 0, "{name}");
    }
    for name in [
        "throwsOne",
        "inAny",
        "toAny",
        "inRecord",
        "toRecord",
        "inObject",
        "toObject",
        "counts",
        "toCounts",
        // Given more: an object, an array, `this`, a function, a type's own.
        "usesBase",
        "changes",
        "step",
        "throughValue",
        "throughInterface",
        "generic",
        "inField",
    ] {
        assert_eq!(says(&known, name).0 & PLAIN, 0, "{name}");
    }
}

/// Each thing the source rewrites find leaves the plain functions only, by itself: an object
/// without a prototype, a record's accessor (which `Object.defineProperty`, that has a rule of its
/// own, makes), a read of `constructor`, a call of a generator's `throw`; not the `void` members.
#[test]
fn each_thing_found_in_the_source_leaves_the_plain_functions() {
    let only = |found| super::apply::plain_only(&Default::default(), &Default::default(), found);
    assert!(!only([false; 5]));
    for (i, plain) in [true, true, true, true, false].into_iter().enumerate() {
        let mut found = [false; 5];
        found[i] = true;
        assert_eq!(only(found), plain, "{i}");
    }
}

/// The hook the module of `Proxy` calls, which the tests' loader serves to no check that asks.
const WALK: &str = "import \"velt/lang/hooks/any_walk\";\n";

/// A program whose objects do more than hold their fields does without the bodies of the plain
/// functions, and of no other.
#[test]
fn a_program_with_objects_that_run_code_skips_the_plain_functions() {
    let known = open(table("function main() {}"));
    let all = skipped("function main() {}", &known);
    for name in [
        "usesBase",
        "changes",
        "throwsOne",
        "toAny",
        "toCounts",
        "toObject",
    ] {
        assert!(all.iter().any(|n| n == name), "{name}: {all:?}");
    }
    let proxy = format!("{WALK}function main() {{ const p = new Proxy({{ n: 1 }}, {{ get: () => 2 }}); console.log(p.n); }}");
    for (why, src) in [
        ("a `Proxy`", proxy.as_str()),
        (
            "a call of a generator's `throw`",
            "function* g(): Generator<number> { yield 1; }\nfunction main() { const i = g(); i.next(); try { i.throw(new Error(\"x\")); } catch (e) { console.log(\"caught\"); } }",
        ),
        (
            "a read of `constructor`",
            "class C {}\nfunction main() { const c = new C(); console.log(c.constructor === C); }",
        ),
        (
            "an object without a prototype",
            "function main() { const o: Record<string, number> = Object.create(null); o[\"a\"] = 1; console.log(o[\"a\"]); }",
        ),
        (
            "`Object.defineProperty`",
            "interface Held { n: number }\nconst TAG: unique symbol = Symbol(\"tag\");\nfunction main() { const o: Held = { n: 1 }; Object.defineProperty(o, TAG, { value: true }); console.log(o.n); }",
        ),
        (
            "a global namespace",
            "declare global { namespace Mine { interface Props { n: number } } }\nfunction main() { const p: Mine.Props = { n: 1 }; console.log(p.n); }",
        ),
    ] {
        assert_eq!(skipped(src, &known), PLAIN_ONES, "{why}");
    }
}

/// A build lowers the bodies, so it checks them.
#[test]
fn a_build_takes_nothing_from_the_table() {
    let known = open(table("function main() {}"));
    let l = load("function main() {}");
    let (errors, names) = checked(&l, CheckOptions::default(), Some(&known), || SKIPPED.take());
    assert_eq!((errors, names), (vec![], vec![]));
}

/// A table says the same whatever order it was found in, and one that is cut short, changed in
/// any place, of another key or no table at all is none.
#[test]
fn a_file_that_is_not_whole_is_no_table() {
    let bytes = table("function main() {}");
    let known = open(bytes.clone());
    assert!(known.module_hash("std/probe").is_some());
    assert!(known.module_hash("std/probe_").is_none());
    assert!(known.module_hash("std/prob").is_none());
    assert_eq!(known.functions("std/none"), 0..0);
    assert_eq!(known.set(u16::MAX), None);
    assert_eq!(known.name(u32::MAX), None);
    assert!(
        StdKnown::open(bytes.clone(), &[1; 32]).is_none(),
        "another key"
    );
    assert!(StdKnown::open(vec![], &KEY).is_none());
    // Every length and every byte of the head, and some of the rest.
    let places = || (0..200).chain((200..bytes.len()).step_by(9973));
    for n in places() {
        assert!(
            StdKnown::open(bytes[..n].to_vec(), &KEY).is_none(),
            "cut to {n}"
        );
        let mut changed = bytes.clone();
        changed[n] ^= 0x10;
        assert!(StdKnown::open(changed, &KEY).is_none(), "changed at {n}");
    }
    let mut longer = bytes.clone();
    longer.push(0);
    assert!(StdKnown::open(longer, &KEY).is_none());
}

/// A table whose numbers point anywhere (its checksum right) gives no answer, and no panic.
#[test]
fn a_table_that_points_outside_itself_answers_nothing() {
    let bytes = table("function main() {}");
    for at in (68..bytes.len() - 4).step_by(bytes.len() / 500) {
        let mut b = bytes.clone();
        b[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        let sum = crc32fast::hash(&b[44..]).to_le_bytes();
        b[40..44].copy_from_slice(&sum);
        let Some(known) = StdKnown::open(b, &KEY) else {
            continue;
        };
        for i in known.functions("std/probe").chain([usize::MAX / 64]) {
            let _ = known.find(&(i..i.saturating_add(1)), 0, 0, false);
        }
        let _ = known.beyond(["std/probe", "std/prelude"].into_iter());
        for id in 0..200 {
            let _ = (known.set(id), known.name(u32::from(id)));
        }
    }
}

/// Table `known` leads from a module to all it imports, and to nothing where it lacks one.
#[test]
fn the_table_knows_what_a_module_imports() {
    let known = open(table("function main() {}"));
    let mut reached = known.reached("std/probe").expect("whole");
    reached.sort_unstable();
    assert_eq!(reached, ["std/probe", "std/probe_other"]);
    assert_eq!(known.reached("std/probe_other").unwrap().len(), 1);
    assert_eq!(known.reached("std/none"), None);
    let l = load("function main() {}");
    let other = (l.modules.iter()).find(|m| m.path == "std/probe_other");
    let lacks = other.expect("loaded").file;
    let made = made("function main() {}");
    let known = open(made.encode(&KEY, |f| (f != lacks).then_some([1; 32])));
    assert_eq!(known.reached("std/probe"), None);
}

/// The modules a check of `src` asks the driver for with `known`, `same` answering for their
/// files.
fn demanded(src: &str, known: &StdKnown, same: bool) -> Vec<String> {
    let l = load(src);
    let asked = std::sync::Mutex::new(vec![]);
    let run = |paths: &[String]| {
        asked.lock().unwrap().extend_from_slice(paths);
        None
    };
    let (same, kept) = (|_: &str| same, crate::StdLoads::default());
    let loads = Loads {
        run: &run,
        kept: &kept,
        prebuilt: None,
        serves: true,
        known: Some(known),
        same: Some(&same),
        entries: None,
        entry_facts: None,
    };
    let opts = CheckOptions {
        check_only: true,
        ..CheckOptions::default()
    };
    std::thread::scope(|s| {
        let check = || {
            let budget = SEMA_STACK_BUDGET;
            let (out, _) =
                crate::check_timed(&l.modules, l.root, opts, &[], None, Some(loads), budget);
            assert_eq!(
                out.1.iter().map(|d| d.render(&l.sm)).collect::<String>(),
                ""
            );
        };
        let spawned = std::thread::Builder::new()
            .stack_size(SEMA_STACK_BYTES)
            .spawn_scoped(s, check);
        spawned.expect("sema thread").join().expect("sema thread");
    });
    asked.into_inner().unwrap()
}

/// The hooks a program's constructs need are lowering's to call: a check that takes the table
/// loads the module of none, unless it is another than the one std's check passed.
#[test]
fn a_check_loads_no_hook_module_of_the_table_s_std() {
    let known = open(table("function main() {}"));
    let src = "function main() { const o: any = { n: 1, m() { return this.n; } };\n \
               const f = o.m; console.log(f === o.m, `${1.5} ${2}`); }";
    let hooks = |asked: Vec<String>| {
        let of = |m: &String| {
            velt_common::std_hooks::HOOKS
                .iter()
                .any(|h| h.module() == *m)
        };
        asked.into_iter().filter(of).collect::<Vec<_>>()
    };
    assert_ne!(hooks(demanded(src, &known, false)), Vec::<String>::new());
    assert_eq!(hooks(demanded(src, &known, true)), Vec::<String>::new());
    // With a `Proxy` in the program they are loaded as without the table.
    let proxy = src.replace(
        "const f",
        "const p = new Proxy({ n: 1 }, { get: () => 2 }); console.log(p.n);\n const f",
    );
    assert_ne!(
        hooks(demanded(&format!("{WALK}{proxy}"), &known, true)),
        Vec::<String>::new()
    );
}
