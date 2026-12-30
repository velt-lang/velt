//! What a function says to the rest of the program (velt_sema `facts/`), by which a reload leaves the lock
//! checks out: each kind of fact is told by an edit that changes only it, and an edit that says what the
//! program said already is none. A debug compiler runs the whole checks beside the kept ones, and compares
//! the facts by names with those by the program's own numbers.

mod common;

use common::programs::load_src;
use velt_sema::generated::GenInput;
use velt_sema::{check_generating_kept, CheckOptions, Checked, KeptCheck};

fn kept(src: &str) -> KeptCheck {
    let l = load_src(src);
    let modules = l.modules;
    let input = GenInput::default();
    let options = CheckOptions::default();
    let ((out, diags), pending) =
        check_generating_kept(&modules, l.root, options, &input, &[], None, None);
    assert!(
        matches!(out, Some(Checked::Program(_))),
        "the program checks: {diags:?}"
    );
    let pending = pending.expect("a kept check");
    // SAFETY: `modules` is the vector the check was given, alive and unchanged since.
    let kept = unsafe { pending.adopt(modules, vec![], None) };
    let kept = kept.ok().expect("the same modules");
    kept.prepare(&Default::default());
    kept
}

/// `code` as long as any other here: an edit that moves the definitions after it is shifted by the driver,
/// which these tests go without.
fn padded(code: &str) -> String {
    assert!(code.len() <= 48, "{code}");
    format!("{code:<48}")
}

/// Why a reload of `src` with `from` ([`padded`]) replaced in function `f` asks the lock checks of the whole program;
/// `None`: it doesn't.
fn asked_for(kept: &KeptCheck, src: &str, f: &str, from: &str, to: &str) -> Option<String> {
    let from = padded(from);
    assert_eq!(src.matches(&from).count(), 1, "{from}");
    let l = load_src(&src.replacen(&from, &padded(to), 1));
    let names = [("main".to_string(), f.to_string())];
    kept.prepare(&Default::default());
    let r = kept.reload(&l.modules, l.root, &names, CheckOptions::default());
    r.unwrap_or_else(|e| panic!("{to}: {e}"));
    assert_eq!(kept.over_the_whole_program(), None, "{to}: the modes");
    kept.checks_over_the_whole_program()
}

/// Each of `edits` of function `far`: what replaces `HERE;`, and why it asks, all of one kept check; and taken
/// out again, from a kept check that has it.
fn each(src: &str, edits: &[(&str, Option<&str>)]) {
    let src = src.replace("HERE;", &padded("n += 1;"));
    let kept = kept(&src);
    let told: Vec<_> = (edits.iter())
        .map(|(to, _)| asked_for(&kept, &src, "far", "n += 1;", to))
        .collect();
    let expected: Vec<_> = (edits.iter())
        .map(|(_, why)| why.map(str::to_string))
        .collect();
    assert_eq!(told, expected);
    for (to, why) in edits {
        let with = src.replacen(&padded("n += 1;"), &padded(to), 1);
        let back = asked_for(&self::kept(&with), &with, "far", to, "n += 1;");
        assert_eq!(back.as_deref(), *why, "{to} taken out");
    }
}

const MADE: Option<&str> = Some("the functions it makes or gives to others");
const LOCK: Option<&str> = Some("where it takes a lock");
const STORED: Option<&str> = Some("the functions it stores in fields");
const CONVERTED: Option<&str> = Some("what it converts to `any` or another type");
const WRITTEN: Option<&str> = Some("the object types whose fields it writes");
const OF_STD: Option<&str> = Some("the types it calls std's generic code with");
const VIEWED: Option<&str> = Some("the types it converts an `any` to");

#[test]
fn a_type_an_any_is_converted_to_is_said() {
    each(
        "type P = { x: number }; type Q = { y: number };
function seen(a: any): number { return (a as Q).y; }
function far(a: any, p: P): void { let n = p.x; HERE; console.log(n); }
function main() { far({ x: 1 }, { x: 2 }); console.log(seen({ y: 1 })); }",
        &[("n += (a as P).x;", VIEWED), ("n += (a as Q).y;", None)],
    );
}

#[test]
fn a_function_given_to_another_is_said() {
    each(
        "function take(f: () => number): number { return f(); }
function far(g: () => number): void { let n = 0; HERE; console.log(n); }
function main() { far(() => 1); console.log(take(() => 2)); }",
        &[("n += take(g);", MADE), ("n += g();", None)],
    );
}

#[test]
fn a_function_stored_in_a_field_is_said() {
    each(
        "class Box { n = 0; f: () => number = () => 1; h: () => number = () => 2; }
function seen(b: Box, g: () => number): void { b.n = 3; b.h = g; }
function far(b: Box, g: () => number): void { let n = 0; HERE; console.log(n); }
function main() { const b = new Box(); far(b, () => 1); seen(b, () => 2); console.log(b.f() + b.h()); }",
        &[("b.f = g;", STORED), ("b.h = g;", None)],
    );
}

#[test]
fn a_type_converted_to_any_is_said() {
    each(
        "class P { x = 1; } class Q { y = 1; }
function show(a: any): void { console.log(typeof a); }
function seen(q: Q): void { show(q); }
function far(p: P, q: Q): void { let n = p.x; HERE; console.log(n); }
function main() { far(new P(), new Q()); seen(new Q()); }",
        &[("show(p);", CONVERTED), ("show(q);", None)],
    );
}

#[test]
fn an_object_type_whose_field_is_written_is_said() {
    each(
        "class P { x = 1; } class Q { y = 1; }
function seen(q: Q): void { q.y = 2; }
function far(p: P, q: Q): void { let n = p.x + q.y; HERE; console.log(n); }
function main() { far(new P(), new Q()); seen(new Q()); }",
        &[("p.x = 2;", WRITTEN), ("q.y = 3;", None)],
    );
}

/// What std's generic code is called with counts in a program that converts an `any` to a type parameter.
#[test]
fn a_type_std_s_generic_code_is_called_with_is_said() {
    each(
        "class P { x = 1; } class Q { y = 1; }
function read<T>(a: any): T { return a as T; }
function seen(q: Q[]): void { console.log(q.includes(q[0])); }
function far(p: P[], q: Q[]): void { let n = p[0].x; HERE; console.log(n); }
function main() { far([new P()], [new Q()]); seen([new Q()]); console.log(read<Q>(new Q()).y); }",
        &[
            ("if (p.includes(p[0])) n += 1;", OF_STD),
            ("if (q.includes(q[0])) n += 1;", None),
        ],
    );
}

/// Taking a lock is a function's own, though another does the same.
#[test]
fn where_a_function_takes_a_lock_is_said() {
    let of = |code: &str| {
        let here = padded(code);
        format!(
            "function seen(m: Mutex<number[]>): number {{ return m.with((l) => l.length); }}
function far(m: Mutex<number[]>): void {{ let n = 0; const f = (l: number[]) => l.length; {here} console.log(n + f([])); }}
function main() {{ const m = new Mutex<number[]>([1]); far(m); console.log(seen(m)); }}"
        )
    };
    let asked = |from: &str, to: &str| asked_for(&kept(&of(from)), &of(from), "far", from, to);
    assert_eq!(asked("n += 1;", "n += m.with(f);").as_deref(), LOCK);
    // One that is there makes the function one of those the locks were asked of, which is seen first.
    let below = "what runs under a lock";
    assert_eq!(asked("n += m.with(f);", "n += 1;").as_deref(), Some(below));
}

/// Two types of one name are two: the text a generic function type has for a name leaves out what its type
/// parameters extend, and what is said of the one says nothing of the other.
#[test]
fn types_of_one_name_are_told_apart() {
    let src = "class Q { y = 1; } class P extends Q { x = 1; }
function seen(f: <T extends Q>(v: T) => number, p: P): void { console.log(f<P>(p)); }
function far(f: <T extends P>(v: T) => number, p: P): void { let n = 0; HERE; console.log(n); }
function of<T extends Q>(v: T): number { return v.y; }
function main() { far(of, new P()); seen(of, new P()); }";
    each(src, &[("n += f<P>(p);", VIEWED)]);
}

/// Each save is asked against the kept check, whatever became of the one before: refused, built and not taken
/// in, or called off while the answers were made.
#[test]
fn a_save_that_came_to_nothing_leaves_the_record_as_it_was() {
    let (n, k) = (padded("n += 1;"), padded("k += 1;"));
    let src = format!(
        "class P {{ x = 1; }} class Q {{ y = 1; }}
function far(p: P): void {{ let n = p.x; {n} console.log(n); }}
function near(p: P, q: Q): void {{ let k = q.y; {k} console.log(k); }}
function main() {{ far(new P()); near(new P(), new Q()); }}"
    );
    let kept = kept(&src);
    let far = |to: &str| asked_for(&kept, &src, "far", "n += 1;", to);
    let near = |to: &str| asked_for(&kept, &src, "near", "k += 1;", to);
    // Built and not taken in: the first write of a `P` is still the first in the next save.
    assert_eq!(far("p.x = 2;").as_deref(), WRITTEN);
    assert_eq!(near("p.x = 3;").as_deref(), WRITTEN);
    // Refused.
    let l = load_src(&src.replace(&n, &padded("p.x = \"a\";")));
    let names = [("main".to_string(), "far".to_string())];
    let refused = kept.reload(&l.modules, l.root, &names, CheckOptions::default());
    assert!(refused.is_err());
    assert_eq!(near("p.x = 3;").as_deref(), WRITTEN);
    assert_eq!(near("k += 2;"), None);
    // Called off.
    kept.prepare(&std::sync::Arc::new(true.into()));
    assert_eq!(near("p.x = 3;").as_deref(), WRITTEN);
    assert_eq!(far("n += 2;"), None);
}

/// Tables the mode inference never reads may be others after an edit: a debug compiler, which compares them
/// all, goes on.
#[test]
fn tables_the_modes_do_not_read_are_let_be() {
    let src = "function seen(a: any): void { console.log(typeof a); }
function far(s: string): void { let n = s.length; HERE; console.log(n); }
function main() { far(\"b a\"); seen({ q: 1 }); }";
    let edits = [
        // A copy that hides no key (`Ctx::whole`).
        ("const o = { ...{ n, s }, z: 1 }; n += o.z;", "n += 1;"),
        // The program's first `catch` (`Ctx::refusal_and_catch`).
        ("n += 1;", "try { n += 1; } catch { n = 2; }"),
    ];
    for (from, to) in edits {
        let src = src.replace("HERE;", &padded(from));
        asked_for(&kept(&src), &src, "far", from, to);
    }
}
