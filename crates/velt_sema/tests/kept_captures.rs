//! Which closures change what they captured, over an edit (velt_sema `ownership/local_async/record_again.rs`):
//! only those the edit reaches are asked again, and what the others were asked with is compared. A debug
//! compiler asks all of them beside it and stops where the two differ.

mod common;

use common::kept::{each_of, kept, padded};
use common::programs::load_src;
use velt_sema::CheckOptions;

/// Each of `edits` of function `far`, put in and taken out again: what replaces `HERE;`, and why every closure
/// is asked.
fn each(src: &str, edits: &[(&str, Option<&str>)]) {
    each_of(src, edits, |k| {
        k.captures_over_the_whole_program().map(str::to_string)
    });
}

/// `main` shares a function, without which nothing asks.
const SHARED: &str = "const s = shared(() => 1); console.log(s());";

const FED: Option<&str> = Some("the fields it gives what isn't new");
const BY_KEY: Option<&str> = Some("what it stores by key");
/// The lock checks ask for the whole program first, and nothing after them goes by what is kept.
const LOCKS: Option<&str> = Some("no answers are kept");
const CONVERTED: Option<&str> = Some("what it converts to `any` or another type");
const THROWN: Option<&str> = Some("what it throws or gives as a cause");
const MADE: Option<&str> = Some("what the functions it makes capture");

/// A closure whose own code is as it was begins to change what it captured, and no longer does, by what the
/// function it calls does.
#[test]
fn a_closure_changes_by_what_it_calls() {
    each(
        &format!(
            "class P {{ x = 1; }}
function far(p: P): void {{ let n = p.x; HERE; console.log(n); }}
function mid(p: P): void {{ far(p); }}
function main() {{ const p = new P(); const f = () => mid(p); f(); const q = new P(); q.x = 2; {SHARED} }}"
        ),
        &[("p.x = 2;", None), ("n += 2;", None)],
    );
}

/// One that calls a function value it is given names nothing of what runs: it is asked each time.
#[test]
fn a_closure_changes_by_a_function_value() {
    each(
        &format!(
            "class P {{ x = 1; }}
function far(p: P): void {{ let n = p.x; HERE; console.log(n); }}
const all: ((p: P) => void)[] = [far];
function main() {{ const p = new P(); const f = () => {{ all[0](p); }}; f(); const q = new P(); q.x = 2; {SHARED} }}"
        ),
        &[("p.x = 2;", None)],
    );
}

#[test]
fn a_field_given_what_is_not_new_is_told() {
    each(
        &format!(
            "class P {{ x = 1; }}
class Box {{ p: P = new P(); o: P = new P(); }}
function far(p: P, b: Box): void {{ let n = p.x; HERE; console.log(n); }}
function main() {{ const p = new P(); far(p, new Box()); const g = () => {{ const b = new Box(); b.o = p; b.p.x = 2; console.log(b.o.x); }}; g(); {SHARED} }}"
        ),
        &[("b.p = p;", FED), ("b.o = p;", None)],
    );
}

#[test]
fn a_field_fed_by_key_is_told() {
    each(
        &format!(
            "class P {{ x = 1; }}
class Box {{ p: P = new P(); o: P = new P(); }}
function put(b: any, k: string, p: P): void {{ b[k] = p; }}
function far(p: P, b: Box, a: any): void {{ let n = p.x; HERE; console.log(n); }}
function main() {{ const p = new P(); const b = new Box(); const f = () => {{ far(p, b, b); }}; f(); put({{ z: p }}, \"z\", p); {SHARED} }}"
        ),
        &[("a.p = p;", BY_KEY)],
    );
}

#[test]
fn a_type_converted_to_any_is_told() {
    each(
        &format!(
            "class P {{ x = 1; }} class Q {{ y = 1; }}
function show(a: any): void {{ console.log(typeof a); }}
function far(p: P): void {{ let n = p.x; HERE; console.log(n); }}
function main() {{ const p = new P(); const f = () => {{ far(p); }}; f(); show(new Q()); {SHARED} }}"
        ),
        &[("show(p);", LOCKS), ("n += 3;", None)],
    );
}

/// The lock checks don't go by the first array of any values, nor by what an error has for a cause.
#[test]
fn a_type_held_as_any_or_as_a_cause_is_told() {
    each(
        &format!(
            "class P {{ x = 1; }} class Q {{ y = 1; }}
function show(a: any): void {{ console.log(typeof a); }}
function far(p: P, q: Q): void {{ let n = p.x; if (n > 9) {{ throw new Error(\"a\"); }} HERE; console.log(n); }}
function other(p: P, n: number): void {{ if (n > 9) {{ throw new Error(\"o\", {{ cause: p }}); }} }}
function main() {{ const p = new P(); const q = new Q(); const f = () => {{ try {{ far(p, q); other(p, 1); }} catch (e) {{ show(q); }} }}; f(); {SHARED} }}"
        ),
        &[
            ("const o: any[] = [p];", CONVERTED),
            ("show(q);", None),
            ("throw new Error(\"c\", { cause: q });", THROWN),
        ],
    );
}

/// What a function value captured is what it may hand on.
#[test]
fn a_function_that_captures_another_type_is_told() {
    each(
        &format!(
            "class P {{ x = 1; }} class Q {{ y = 1; }}
function take(f: () => number): number {{ return f(); }}
function far(p: P, q: Q): void {{ console.log(take(() => {{ let n = q.y; HERE; return n; }})); }}
function main() {{ const p = new P(); const q = new Q(); far(p, q); {SHARED} }}"
        ),
        &[("n += p.x;", MADE), ("n += q.y;", None)],
    );
}

/// A call more of a function that may store by key but stores nothing in what it is given adds nothing; one of a
/// function that does is told.
#[test]
fn another_call_of_what_stores_nothing_given_is_no_news() {
    each(
        &format!(
            "class P {{ x = 1; }}
class Box {{ p: P = new P(); o: P = new P(); }}
function put(b: any, p: P): void {{ b.o = p; }}
function own(p: P): number {{ const b = new Box(); put(b, p); return b.o.x; }}
function far(p: P, b: Box): void {{ let n = p.x; HERE; console.log(n); }}
function main() {{ const p = new P(); const b = new Box(); const f = () => {{ far(p, b); console.log(own(p)); }}; f(); {SHARED} }}"
        ),
        &[("n += own(p);", None), ("put(b, p);", BY_KEY)],
    );
}

/// A closure that stores one thing it captured by key, and begins to capture another that it only reads: what it
/// stores is what it stored.
#[test]
fn another_capture_that_is_only_read_is_no_news() {
    each(
        &format!(
            "class P {{ x = 1; }} class Q {{ y = 1; }}
class Box {{ p: P = new P(); o: P = new P(); }}
function put(b: any, p: P): void {{ b.o = p; }}
function take(f: () => void): void {{ f(); }}
function seen(q: Q): void {{ take(() => {{ console.log(q.y); }}); }}
function far(p: P, b: Box, q: Q): void {{ take(() => {{ let n = 0; put(b, p); HERE; console.log(n); }}); }}
function main() {{ const p = new P(); const q = new Q(); far(p, new Box(), q); seen(q); {SHARED} }}"
        ),
        &[("n += q.y;", None), ("n += p.x;", None)],
    );
}

/// A `yield*` more or less is noted in a table that the modes don't read: a compiler that compares goes on.
#[test]
fn another_yield_of_a_generator_s_values_is_checked_from_the_kept_check() {
    each(
        &format!(
            "function* part(n: number): Generator<number> {{ yield n; }}
function* far(): Generator<number> {{ let n = 0; HERE; yield n; }}
function* seen(): Generator<number> {{ yield* part(2); }}
function main() {{ for (const n of far()) console.log(n); for (const n of seen()) console.log(n); {SHARED} }}"
        ),
        &[("yield* part(1);", LOCKS)],
    );
}

/// Random saves of lines that change, feed, store by key, convert, call and capture, in a function and in two of
/// its closures: whichever way a save goes, the comparing compiler finds the same closures by asking all of them.
#[test]
fn random_saves_find_what_asking_all_finds() {
    const LINES: [&str; 14] = [
        "n += 1;",
        "n += p.x;",
        "p.x = n;",
        "q.y += 1;",
        "b.o = p;",
        "b.p = p;",
        "mid(p);",
        "put(b, p);",
        "n += own(p);",
        "a[\"o\"] = q;",
        "all[n % 2](p);",
        "take(() => { p.x = 3; });",
        "take(() => { mid(p); q.y = 2; });",
        "const r = new P(); r.x = n; b.o = r;",
    ];
    let program = |at: [usize; 3]| {
        let [own, first, second] = at.map(|n| padded(LINES[n]));
        // What says each line beside them, so that few of them are news.
        let beside = LINES.map(|l| {
            format!("take(() => {{ let n = 0; {l} console.log(n); }}); hand((p: P): void => {{ let n = q.y; {l} console.log(n); }});")
        });
        let beside = beside.join("\n  ");
        format!(
            "class P {{ x = 1; }} class Q {{ y = 1; }}
class Box {{ p: P = new P(); o: P = new P(); }}
function put(b: any, p: P): void {{ b.o = p; }}
function own(p: P): number {{ const b = new Box(); put(b, p); return b.o.x; }}
function mid(p: P): void {{ p.x += 1; }}
function still(p: P): void {{ console.log(p.x); }}
function take(f: () => void): void {{ f(); }}
function hand(f: (p: P) => void): void {{ f(new P()); }}
const all: ((p: P) => void)[] = [mid, still];
function far(p: P, q: Q, b: Box, a: any): void {{ let n = p.x; {own}
  take(() => {{ let n = 0; {first} console.log(n); }});
  const g = (p: P): void => {{ let n = q.y; {second} console.log(n); }}; g(p); console.log(n); }}
function beside(p: P, q: Q, b: Box, a: any): void {{ let n = 0; {beside} }}
function main() {{ const p = new P(); const q = new Q(); const b = new Box(); const f = () => {{ far(p, q, b, q); }}; f();
  beside(p, q, b, q);
  const h = () => {{ still(p); all[1](b.o); }}; h(); take(() => {{ mid(b.p); put(b, p); }}); {SHARED} }}"
        )
    };
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut random = move |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 33) as usize % below
    };
    let names = [("main".to_string(), "far".to_string())];
    let (mut again, mut whole) = (0, std::collections::BTreeMap::new());
    for _ in 0..5 {
        let mut at = [0; 3].map(|_| random(LINES.len()));
        let from = kept(&program(at));
        for _ in 0..12 {
            at[random(3)] = random(LINES.len());
            let l = load_src(&program(at));
            from.prepare(&Default::default());
            let options = (CheckOptions::default(), &[][..]);
            let done = from.reload(&l.modules, l.root, &names, options);
            match from.captures_over_the_whole_program() {
                None if done.is_ok() => again += 1,
                why => {
                    let first = from.over_the_whole_program();
                    let locks = from.checks_over_the_whole_program();
                    let why = (done.err(), why, first, locks);
                    *whole.entry(why).or_insert(0) += 1;
                }
            }
        }
    }
    assert!(again > 8 && whole.len() > 1, "{again} {whole:?}");
}
