//! The functions that throw nothing whatever the program does (lower/can_throw/calm.rs): a small
//! program is lowered without what can throw being solved, and one that throws is still found to,
//! wherever it is called from.

use super::*;
use crate::lower::solved_in;

#[test]
fn a_program_of_quiet_functions_is_not_solved() {
    let small = [
        "console.log(\"hello\");",
        "function twice(n: number): number { return n * 2; }
for (let i = 0; i < 3; i++) { console.log(twice(i), `at ${i}`); }",
        "class Point { constructor(public x: number, public y: number) {} sum(): number { return this.x + this.y; } }
console.log(new Point(1, 2).sum());",
    ];
    // Each system's own std: what writes there is another function.
    let systems = [
        "x86_64-pc-windows-msvc",
        "aarch64-apple-darwin",
        "x86_64-unknown-linux-gnu",
    ];
    for target in systems {
        for src in small {
            let mut p = std_src::check_src_for(src, Some(target));
            // (A build leaves the functions for C of a module the program doesn't use unchecked,
            // as a child process's: the check here has all that is loaded.)
            let child = p.c_exports.iter().filter(|e| e.name == "std_child_exited");
            p.unchecked.extend(child.map(|e| e.def));
            let opts = crate::LowerOptions {
                target: Some(target),
                ..Default::default()
            };
            let solved = solved_in(|| crate::lower_with(&p, &opts)).1;
            assert_eq!(solved, 0, "{target}: {src}");
        }
    }
    let throws =
        "function over(n: number): number { if (n > 1) { throw new Error(\"over\"); } return n; }
try { console.log(over(1), over(2)); } catch { console.log(\"caught\"); }";
    assert!(solved_in(|| lower_src(throws)).1 > 0);
}

const SRC: &str = "interface Shape { area(): number; }
class Square implements Shape { area(): number { return 4; } }
class Hole implements Shape { area(): number { throw new Error(\"hole\"); } }
interface Named { size(): number; }
class Word implements Named { size(): number { return 3; } }
class Base { step(): number { return 1; } stay(): number { return 1; } }
class Leap extends Base { override step(): number { throw new Error(\"leap\"); } override stay(): number { return 2; } }
class Quiet { n: number = same(1); }
class Loud { n: number = over(1); }
function over(n: number): number { if (n > 3) { throw new Error(\"over\"); } return n; }
function same(n: number): number { return n + 1; }
function overOnce(n: number): number { return over(n) + 1; }
function overTwice(n: number): number { return overOnce(n) + 1; }
function sameOnce(n: number): number { return same(n) + 1; }
function sameTwice(n: number): number { return n > 9 ? sameTwice(n - 1) : sameOnce(n) + 1; }
function areaOf(s: Shape): number { return s.area() + 1; }
function sizeOf(s: Named): number { return s.size() + 1; }
function stepOf(b: Base): number { return b.step() + 1; }
function stayOf(b: Base): number { return b.stay() + 1; }
function newLoud(): number { return new Loud().n; }
function newQuiet(): number { return new Quiet().n; }
function textOf(x: any): number { return String(x).length; }
function called(f: () => number): number { return f(); }
const kept = (n: number): number => over(n);
function byKept(n: number): number { return kept(n) + 1; }
function first(xs: number[]): number { return xs.length + 1; }
try {
  console.log(overTwice(1), sameTwice(1), areaOf(new Square()), areaOf(new Hole()), sizeOf(new Word()));
  console.log(stepOf(new Base()), stepOf(new Leap()), stayOf(new Base()), stayOf(new Leap()));
  console.log(newLoud(), newQuiet(), textOf({ toString() { throw new Error(\"text\"); } }));
  console.log(called(() => over(5)), byKept(2), first([1]));
} catch { console.log(\"caught\"); }
";

#[test]
fn what_throws_is_found_past_the_quiet_functions() {
    let v = lower_src(SRC);
    let throws = |name: &str| {
        let symbol = format!("{}{name}", name.len());
        let f = v.funcs.iter().find(|f| f.symbol.ends_with(&symbol));
        f.unwrap_or_else(|| panic!("no `{name}`:\n{v}")).ret != vir::Ty::F64
    };
    for name in [
        "over",
        "overOnce",
        "overTwice",
        "areaOf",
        "stepOf",
        "newLoud",
        "textOf",
        "called",
        "byKept",
    ] {
        assert!(throws(name), "{name}");
    }
    for name in [
        "same",
        "sameOnce",
        "sameTwice",
        "sizeOf",
        "stayOf",
        "newQuiet",
        "first",
    ] {
        assert!(!throws(name), "{name}");
    }
}

/// The bodies are read on several threads, and what they had is what one thread reads (compared where they
/// are read, in every test of this crate that solves a program).
#[test]
fn bodies_are_read_the_same_on_several_threads() {
    let before = crate::lower::BESIDE.get();
    lower_src(SRC);
    let read = crate::lower::BESIDE.get() - before;
    assert!(read > 20, "{read} bodies were compared");
}

/// A reload whose bodies call and throw what they did keeps the answers, and so does one whose bodies that
/// throw come to call another that does (can_throw/renamed.rs). (Whether a function throws is a part of its interface, which
/// refuses the reload before that is asked.)
#[test]
fn an_edit_that_throws_as_before_is_not_solved_again() {
    const SRC: &str =
        "function over(n: number): number { if (n > 3) { throw new Error(\"over\"); } return n; }
function same(n: number): number { return n + 1; }
function edited(n: number): number { const a = over(n); return a * 2; }
function calm(n: number): number { return n * 2; }
function other(n: number): number { return over(n); }
try { console.log(edited(1), same(1), calm(2), other(1)); } catch { console.log(\"caught\"); }
";
    let edits = [
        ("a * 2", "a * 3 - n", 0, true),
        ("a * 2", "same(a) * calm(n)", 0, true),
        ("n * 2", "same(n) * 2", 0, true),
        ("const a = over(n);", "const a = n;", 0, false),
        ("n * 2", "over(n) * 2", 0, false),
        ("a = over(n);", "a = over(n) + other(n);", 0, true),
    ];
    let opts = crate::LowerOptions::default();
    let own = |p: &hir::Program| {
        let mut fns = p.defs.iter().filter_map(|d| match d {
            hir::Def::Fn(f) => Some(f),
            _ => None,
        });
        let f = fns.find(|f| f.name.ends_with("edited"));
        f.expect("the program's own function").span.file
    };
    for (from, to, solves, keeps) in edits {
        let before = Box::new(std_src::check_src(SRC));
        let after = Box::new(std_src::check_src(&SRC.replacen(from, to, 1)));
        let file = own(&after);
        let Ok((_, _, kept)) = crate::KeptLowering::lower(before, &opts) else {
            panic!("not lowered");
        };
        let (out, solved) = solved_in(|| kept.splice(after, None, (&[file], None), &opts));
        let why = out.err().map(|e| e.0);
        assert_eq!((solved, why.is_none()), (solves, keeps), "{to}: {why:?}");
    }
}

/// A member of a recursive group that makes itself or another member a value makes a function a value,
/// though it holds no closure literal: who calls that value goes by its type. (Lowering compares what can
/// throw with and without the quiet functions.)
#[test]
fn a_member_of_a_group_made_a_value_is_not_quiet() {
    for body in [
        "function h(): number { n.push(h); return k; } h();",
        "function a(): number { n.push(b); return k; } function b(): number { n.push(a); return k; } a();",
    ] {
        lower_src(&format!(
            "function link(k: number): (() => number)[] {{ const n: (() => number)[] = []; {body} return n; }}
console.log(link(3)[0]());"
        ));
    }
}
