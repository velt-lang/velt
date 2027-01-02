//! The checks that go down the calls of generic code (velt_sema `kept_calls.rs`) are left out of a reload where
//! the program says the calls and types it said: each kind of fact is told by an edit that changes only it. A
//! debug compiler runs them beside, and compares the program.

mod common;

use common::kept::each_of;

const CALLED: Option<&str> = Some("the types it calls generic code with");
const TYPED: Option<&str> = Some("the types it uses");

/// Each of `edits` of function `far`, put in and taken out again: what replaces `HERE;`, and why the checks ask
/// the whole program.
fn each(src: &str, edits: &[(&str, Option<&str>)]) {
    each_of(src, edits, |kept| {
        kept.calls_over_the_whole_program().map(str::to_string)
    });
}

#[test]
fn an_edit_that_says_the_same_leaves_the_checks_out() {
    each(
        "function id<T>(v: T): T { return v; }
function far(s: string): void { let n = s.length; HERE; console.log(id<number>(n)); }
function main() { far(\"a\"); }",
        &[
            ("n = n * 2 - 1;", None),
            ("n += id<number>(n);", None),
            ("if (n > 3) return;", None),
        ],
    );
}

#[test]
fn a_type_generic_code_is_called_with_is_said() {
    each(
        "class P { x = 1; } class Q { y = 1; }
function first<T>(v: T): number { return 1; }
function seen(q: Q): void { first<Q>(q); }
function far(p: P, q: Q): void { let n = p.x; HERE; console.log(n); }
function main() { far(new P(), new Q()); seen(new Q()); }",
        &[("n += first<P>(p);", CALLED), ("n += first<Q>(q);", None)],
    );
}

/// In a generic function, what it calls with its own type parameter is its own, though another does the same.
#[test]
fn what_generic_code_calls_with_its_parameter_is_its_own() {
    each(
        "function first<T>(v: T): number { return 1; }
function seen<T>(v: T): void { first<T>(v); }
function far<T>(v: T): void { let n = 0; HERE; console.log(n); }
function main() { far<string>(\"a\"); seen<string>(\"a\"); }",
        &[("n += first<T>(v);", CALLED)],
    );
}

#[test]
fn a_type_that_is_used_is_said() {
    each(
        "class P { x = 1; } class Q { y = 1; p: P | null = null; }
function seen(q: Q): void { console.log(q.y); }
function far(q: Q): void { let n = q.y; HERE; console.log(n); }
function main() { far(new Q()); seen(new Q()); }",
        &[("n += q.p?.x ?? 0;", TYPED), ("n += q.y;", None)],
    );
}

#[test]
fn a_method_called_through_a_bound_is_said() {
    each(
        "interface R { get<U>(v: U): number; }
class A implements R { get<U>(v: U): number { return 1; } }
function seen<T extends R>(r: T): number { return r.get<number>(2); }
function far<T extends R>(r: T): void { let n = 0; HERE; console.log(n); }
function main() { far<A>(new A()); console.log(seen<A>(new A())); }",
        &[("n += r.get<number>(1);", CALLED)],
    );
}

/// An object with a text method in an `any` turns on a flag of what an `any` is, which the modes don't read.
#[test]
fn an_any_that_holds_a_text_method_first_is_asked() {
    each(
        "class C { toString(): string { return \"c\"; } }
function seen(a: any): void { console.log(a === 1); }
function far(c: C): void { let n = 0; HERE; console.log(n); }
function main() { far(new C()); seen({ y: 1 }); }",
        &[("const h: any = c; if (h === 1) n += 1;", TYPED)],
    );
}
