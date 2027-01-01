//! Which closures change what they captured, over an edit (velt_sema `ownership/local_async/record_again.rs`):
//! only those the edit reaches are asked again, and what the others were asked with is compared. A debug
//! compiler asks all of them beside it and stops where the two differ.

mod common;

use common::kept::each_of;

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
