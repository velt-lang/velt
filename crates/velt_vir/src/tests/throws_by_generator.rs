//! What reads a generator throws what the generators of its type do (lower/can_throw/): a loop over
//! one that throws nothing, and a call that makes one, throw nothing.

use super::*;

const SRC: &str = "function* upTo(n: number): Generator<number> { for (let i = 0; i < n; i++) { yield i; } }
function* texts(n: number): Generator<string> { for (let i = 0; i < n; i++) { yield \"a\"; } THROWS }
function* both(n: number): Generator<number> { yield* upTo(n); }
interface Sums { sum(n: number): number }
class Loop implements Sums {
  sum(n: number): number { let s = 0; for (const x of upTo(n)) { s += x; } return s; }
}
function steps(n: number): number { const g = upTo(n); let s = 0; let r = g.next(); while (r.done !== true) { s += r.value; r = g.next(); } return s; }
class Inner implements Sums {
  sum(n: number): number { let s = 0; for (const x of both(n)) { s += x; } return s; }
}
function lengths(n: number): number { let s = 0; for (const x of texts(n)) { s += x.length; } return s; }
function made(n: number): number { const g = texts(n); return n; }
const all: Sums[] = [new Loop(), new Inner()];
try { for (const x of all) { console.log(x.sum(3)); } console.log(lengths(2), made(1), steps(2)); } catch { console.log(\"caught\"); }
";

fn throws(v: &vir::Program, end: &str) -> bool {
    let f = v.funcs.iter().find(|f| f.symbol.ends_with(end));
    f.unwrap_or_else(|| panic!("no `{end}`:\n{v}")).ret != vir::Ty::F64
}

#[test]
fn a_loop_over_a_generator_throws_what_those_of_its_type_do() {
    let quiet = lower_src(&SRC.replace("THROWS", ""));
    let loud = lower_src(&SRC.replace("THROWS", "if (n > 1) { throw new RangeError(\"end\"); }"));
    for v in [&quiet, &loud] {
        for class in ["4Loop", "5Inner"] {
            assert!(!throws(v, &format!("{class}M3sum")), "{class}");
        }
        assert!(!throws(v, "4made"), "a call only makes the generator");
    }
    assert!(!throws(&quiet, "7lengths") && !throws(&quiet, "5steps"));
    // (`next` is in the table of `Iterator`: one answer for all of the program's generators.)
    assert!(throws(&loud, "7lengths"));
}

/// Of one element type, one that throws is one a loop may be over.
#[test]
fn one_generator_that_throws_is_any_of_its_type() {
    let src = SRC.replace("THROWS", "").replace(
        "yield* upTo(n); }",
        "yield* upTo(n); if (n > 1) { throw new RangeError(\"end\"); } }",
    );
    let v = lower_src(&src);
    assert!(throws(&v, "4LoopM3sum") && throws(&v, "5InnerM3sum"));
    assert!(!throws(&v, "7lengths"));
}

/// A loop over the call of a generator function throws what that function's steps do, whatever others of
/// its type do; one over a generator that a variable was given, what any of the type does.
#[test]
fn a_loop_over_a_call_throws_what_that_function_does() {
    let v = lower_src(
        "function* upTo(n: number): Generator<number> { for (let i = 0; i < n; i++) { yield i; } }
function* loud(n: number): Generator<number> { yield n; if (n > 1) { throw new RangeError(\"loud\"); } }
function* around(n: number): Generator<number> { yield* upTo(n); }
function* each<T>(xs: T[], f: (x: T) => number): Generator<number> { for (const x of xs) { yield f(x); } }
function quiet(n: number): number { let s = 0; for (const x of upTo(n)) { s += x; } return s; }
function nested(n: number): number { let s = 0; for (const x of around(n)) { s += x; } return s; }
function throwing(n: number): number { let s = 0; for (const x of loud(n)) { s += x; } return s; }
function held(g: Generator<number>): number { let s = 0; for (const x of g) { s += x; } return s; }
function given(n: number): number { let s = 0; for (const x of each([n], (y) => y * 2)) { s += x; } return s; }
try { console.log(quiet(3), nested(2), throwing(1), held(upTo(2)), given(4)); } catch { console.log(\"caught\"); }
",
    );
    for name in ["5quiet", "6nested", "5given"] {
        assert!(!throws(&v, name), "{name}");
    }
    assert!(throws(&v, "8throwing") && throws(&v, "4held"));
}
