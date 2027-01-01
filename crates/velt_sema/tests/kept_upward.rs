//! The check of exclusive access in a kept check's reload (velt_sema `ownership/exclusive/again.rs`): what
//! functions replace is asked again of those that reach the edited one alone, and which closures may be called again
//! while they run of those whose walk read one that says something else now. A debug compiler checks the whole
//! program beside it, and compares the two.

mod common;

use common::kept::each_of;
use velt_sema::KeptCheck;

/// Each of `edits` of function `far`, put in and taken out again: what replaces `HERE;`, and what is asked again.
fn each(src: &str, edits: &[(&str, Option<&str>)]) {
    each_of(src, edits, how);
}

/// What the check asked again, or why it went over the whole program.
fn how(kept: &KeptCheck) -> Option<String> {
    let whole = kept.checks_over_the_whole_program();
    (kept.exclusive_asked_again()).or(whole.map(|why| format!("whole: {why}")))
}

const KEPT: Option<&str> = Some("kept, closures: 0");
const REACHING: Option<&str> = Some("by those that reach it, closures: 0");

/// `touch` replaces a part of what it is given, `look` doesn't; `mid` and `top` reach `far`.
const REPLACED: &str = "class C { s = \"a\"; n = 1; }
class Q { c = new C(); d = new C(); }
function touch(q: Q): void { q.c = new C(); }
function look(q: Q): number { return q.c.n; }
function far(q: Q): void { let n = 1; HERE; console.log(n, q.d.n); }
function mid(q: Q): void { far(q); }
function top(q: Q): string { const s = q.c; mid(q); return s.s; }
function aside(q: Q): string { const s = q.c; look(q); return s.s; }
function main() { const q = new Q(); touch(q); console.log(top(q), aside(q), look(q)); }";

#[test]
fn what_functions_replace_is_asked_of_those_that_reach_the_edit() {
    each(
        REPLACED,
        &[
            ("n = n * 2 - 1;", KEPT),
            ("n += look(q);", REACHING),
            // Replaces a part that `top` still has: so do `mid` and `far`.
            ("touch(q);", REACHING),
            ("q.d = new C();", REACHING),
        ],
    );
}

/// What the edited function replaces comes to `f0` through ten others, whichever is asked first.
const DEEP: &str = "class C { s = \"a\"; }
class Q { c = new C(); }
function touch(q: Q): void { q.c = new C(); }
function f0(q: Q): string { const s = q.c; f1(q); return s.s; }
function f1(q: Q): void { f2(q); }
function f2(q: Q): void { f3(q); }
function f3(q: Q): void { f4(q); }
function f4(q: Q): void { f5(q); }
function f5(q: Q): void { f6(q); }
function f6(q: Q): void { f7(q); }
function f7(q: Q): void { f8(q); }
function f8(q: Q): void { f9(q); }
function f9(q: Q): void { far(q); }
function far(q: Q): void { let n = 1; HERE; console.log(n, q.c.s); }
function main() { const q = new Q(); touch(q); console.log(f0(q)); }";

#[test]
fn what_an_edit_replaces_goes_up_a_long_chain() {
    each(DEEP, &[("touch(q);", REACHING)]);
}

/// Two functions that call each other, and both reach the edited one, which replaces something before the edit
/// too: the modes of a ring are inferred again only where they change. (A function that makes an object, or gives
/// a param away, may replace anything: these replace texts.)
const ROUND: &str = "class Q { s = \"a\"; t = \"b\"; }
function far(q: Q): void { let n = 1; q.s = `${n}`; HERE; console.log(n, q.s); }
function near(q: Q, k: number): void { if (k > 1) again(q, k - 1); }
function again(q: Q, k: number): void { far(q); if (k > 0) near(q, k - 1); }
function top(q: Q): string { const t = q.t; near(q, 3); return t; }
function main() { console.log(top(new Q())); }";

#[test]
fn functions_that_reach_each_other_are_asked_together() {
    each(
        ROUND,
        &[("n = n * 2 - 1;", KEPT), ("q.t = `${n}`;", REACHING)],
    );
}

/// What a method hands to a function value counts for every method of its name.
const METHODS: &str = "class C { s = \"a\"; }
interface Does { go(c: C): void; }
class A implements Does { go(c: C): void { console.log(c.s); } }
function run(f: (c: C) => void, c: C): void { f(c); }
function far(f: (c: C) => void, c: C): void { let n = 1; HERE; console.log(n, c.s); }
function all(ds: Does[], c: C): void { const s = c; for (const d of ds) d.go(c); console.log(s.s); }
function main() { const c = new C(); run((x) => { x.s = \"b\"; }, c); far((x) => { x.s = \"d\"; }, c); all([new A()], c); }";

#[test]
fn a_param_that_reaches_a_function_value_first_is_asked_of_those_that_reach_the_edit() {
    each(METHODS, &[("f(c);", REACHING), ("run(f, c);", REACHING)]);
}

/// The closures `hear` holds change what they captured, and run whatever is in `later`: `far` is one of those.
const HELD: &str = "const later: (() => void)[] = [];
const sides: ((s: string, n: number) => number)[] = [];
function hear(): (k: number) => void {
  let seen: string[] = [\"a\"];
  return (k) => { seen = [...seen, \"b\"]; for (const s of seen) { later[0]?.(); console.log(s); } };
}
function count(): (n: number) => number {
  let all: string[] = [\"a\"];
  return (n) => { all = [...all, \"b\"]; for (const s of all) { sides[0]?.(s, n); } return n + all.length; };
}
function quiet(): void { console.log(\"quiet\"); }
function side(s: string, n: number): number { return s.length + n; }
function loud(s: string): number { return s.length; }
function far(): void { let n = 1; HERE; console.log(n); }
function main() { const h = hear(); const c = count(); later.push(far); later.push(quiet); sides.push(side); h(1); console.log(c(2), loud(\"x\")); }";

#[test]
fn only_the_closures_whose_walk_read_the_edit_are_asked_again() {
    each(
        HELD,
        &[
            // It calls what it called.
            ("n = n * 2 - 1;", KEPT),
            // It calls a function more, which the walk of `hear`'s closure goes on into, and `count`'s doesn't.
            (
                "n += loud(\"y\");",
                Some("by those that reach it, closures: 1"),
            ),
            ("quiet();", Some("by those that reach it, closures: 1")),
            // A function value once more is no other set of them.
            (
                "later.push(quiet);",
                Some("by those that reach it, closures: 1"),
            ),
        ],
    );
}

/// The closure `hold` makes runs what the calls of `hold` give it.
const GIVEN: &str = "function show(s: string): void { console.log(s); }
function tell(s: string): void { console.log(\"told\", s); }
function hold(f: (s: string) => void): (k: number) => void {
  let seen: string[] = [\"a\"];
  return (k) => { seen = [...seen, \"b\"]; for (const s of seen) { f(s); console.log(s, k); } };
}
function far(): void { let n = 1; HERE; console.log(n); }
function main() { const h = hold(show); h(1); far(); [\"x\"].forEach(tell); }";

#[test]
fn a_call_that_gives_a_function_another_value_asks_every_closure() {
    each(
        GIVEN,
        &[
            ("n = n * 2 - 1;", KEPT),
            (
                "hold(tell);",
                Some("by those that reach it, closures: each, what a call gives a function"),
            ),
        ],
    );
}

/// A method's answer is part of what is known of every method of its name, also where no call comes to it: `all`
/// calls `go` of another interface, and doesn't reach the edit. Where the edit changes it, the program is asked
/// as a whole.
const METHOD_REACHES: &str = "class C { s = \"a\"; }
interface Does { go(f: (c: C) => void, c: C): void; }
class B implements Does { go(f: (c: C) => void, c: C): void { console.log(c.s); } }
class A { go(f: (c: C) => void, c: C): void { far(f, c); } }
function far(f: (c: C) => void, c: C): void { let n = 1; c.s = \"e\"; f(new C()); HERE; console.log(n, c.s); }
function run(f: (c: C) => void, c: C): void { f(c); }
function all(ds: Does[], f: (c: C) => void, c: C): void { const s = c; for (const d of ds) d.go(f, c); console.log(s.s); }
function main() { run((x) => { x.s = \"d\"; }, new C()); new A().go((x) => { x.s = \"e\"; }, new C()); all([new B()], (x) => { x.s = \"b\"; }, new C()); }";

#[test]
fn what_a_method_says_through_the_edit_is_asked_of_the_whole_program() {
    each(
        METHOD_REACHES,
        &[
            ("n = n * 2 - 1;", KEPT),
            ("f(c);", Some("over the program, closures: 0")),
        ],
    );
}

/// The closure `hear` makes runs what is in `later`, `far` too, which comes to call the closure itself.
const ROUND_ABOUT: &str = "const later: (() => void)[] = [];
const heard: ((k: number) => void)[] = [];
function hear(): (k: number) => void {
  let seen: string[] = [\"a\"];
  return (k) => { seen = [...seen, \"b\"]; for (const s of seen) { if (k > 0) later[0]?.(); console.log(s); } };
}
function far(): void { let n = 1; later[9]?.(); HERE; console.log(n); }
function main() { const h = hear(); heard.push(h); later.push(far); h(1); }";

#[test]
fn a_closure_that_comes_to_run_again_while_it_runs_is_asked_with_the_whole_program() {
    each(
        ROUND_ABOUT,
        &[
            ("n = n * 2 - 1;", KEPT),
            (
                "heard[0]?.(0);",
                Some("whole: other captures a closure changes while it runs"),
            ),
        ],
    );
}

/// `far` is called as a function value: what it replaces may be replaced wherever such a call is.
const A_VALUE: &str = "class C { s = \"a\"; }
class Q { n = 0; c = new C(); d = new C(); }
const all: ((q: Q) => void)[] = [];
function far(q: Q): void { let n = 1; q.n = 2; HERE; console.log(n, q.d.s); }
function top(q: Q): string { const s = q.c; console.log(s.s); all[0]?.(q); return q.c.s; }
function main() { all.push(far); console.log(top(new Q())); }";

#[test]
fn what_a_function_value_comes_to_replace_is_asked_of_the_whole_program() {
    each(
        A_VALUE,
        &[
            ("n = n * 2 - 1;", KEPT),
            (
                "q.c = new C();",
                Some("whole: other places that code not known where it runs may write"),
            ),
        ],
    );
}

/// What the program's function values write is kept of each and asked of the edited ones: a closure that comes to
/// write another part, or nothing, or goes, and a function that comes to be a value, or is none any more.
const VALUES: &str = "class C { s = \"\"; } class D { s = \"\"; }
class Q { c = new C(); d = new D(); n = 0; }
const all: ((q: Q) => void)[] = [];
function near(q: Q): void { q.d = new D(); }
function by(q: Q): void { let n = 1; n = 2; console.log(n, q.d.s); }
function far(): void { let n = 1; HERE; console.log(n); }
function top(q: Q): string { const s = q.d; console.log(s.s); all[0]?.(q); return q.d.s; }
function main() { all.push((q) => { q.n = 1; }); all.push(by); far(); near(new Q()); console.log(top(new Q())); }";

#[test]
fn what_function_values_write_is_asked_of_the_edited_ones() {
    const WHOLE: Option<&str> =
        Some("whole: other places that code not known where it runs may write");
    each(VALUES, &[("n = n * 2 - 1;", KEPT)]);
    // In a function used as a value.
    let named = VALUES
        .replace("far(): void", "far(q: Q): void")
        .replace("far();", "all.push(far);");
    each(
        &named,
        &[
            ("n = n * 2 - 1;", KEPT),
            ("q.d = new D();", WHOLE),
            ("q = new Q();", WHOLE),
            ("n = q.d.s.length;", KEPT),
        ],
    );
    // In a closure.
    let inside = VALUES.replace(
        "let n = 1; HERE; console.log(n);",
        "all.push((q) => { let n = 1; HERE; q.n = n; });",
    );
    each(
        &inside,
        &[
            ("n = n * 2 - 1;", KEPT),
            ("q.d = new D();", WHOLE),
            ("n = q.d.s.length;", KEPT),
        ],
    );
}

/// `far` replaces a part before the edit too, so its callers' modes stay as they were: that `top` has to count
/// what it holds of the other part is known by what `mid` replaces alone.
const ALREADY: &str = "class Q { s = \"a\"; t = \"b\"; }
function far(q: Q): void { let n = 1; q.s = `${n}`; HERE; console.log(n, q.s); }
function mid(q: Q): void { far(q); }
function top(q: Q): string { const t = q.t; mid(q); return t; }
function main() { console.log(top(new Q())); }";

#[test]
fn a_caller_whose_modes_stay_is_asked_what_the_edit_replaces() {
    each(
        ALREADY,
        &[("n = n * 2 - 1;", KEPT), ("q.t = `${n}`;", REACHING)],
    );
}
