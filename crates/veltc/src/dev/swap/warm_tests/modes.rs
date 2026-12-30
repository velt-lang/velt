//! The mode inference of a reload, asked of the edited functions alone (velt_sema `ownership/again.rs`).
//! `Differential` compares each version with a cold build; a debug compiler compares the answers
//! themselves with those over the whole program (`kept_rules.rs`).

use super::differential::{Differential, Reload};

/// Why the last reload of `d` asked the whole program; `None`: it didn't.
fn over_all(d: &Differential) -> Option<String> {
    d.kept.as_ref().expect("kept").over_the_whole_program()
}

/// Each of `edits`, made of `src` alone, reloaded from the check of `src`: why it asked the whole
/// program, where it did.
fn asked(src: &str, edits: &[(&str, &str)]) -> Vec<Option<String>> {
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    (edits.iter())
        .map(|(from, to)| {
            assert!(src.contains(from), "{from}");
            let out = d.reload(&[("main.velt", &src.replacen(from, to, 1))]);
            assert!(matches!(out, Reload::Warm), "{to}: {out:?}");
            over_all(&d)
        })
        .collect()
}

/// Each of `edits`, made of `src` alone, from a check of its own: warm, or built anew because it
/// changes how a function that wasn't edited takes what it is given. (Either way the answers were made,
/// and in a debug compiler compared.)
fn followed(src: &str, edits: &[(&str, &str)]) {
    for (from, to) in edits {
        assert!(src.contains(from), "{from}");
        let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
        match d.reload(&[("main.velt", &src.replacen(from, to, 1))]) {
            Reload::Warm => assert_eq!(over_all(&d), None, "{to}"),
            Reload::Refused(why) => assert!(why.starts_with("the edit changes "), "{to}: {why}"),
        }
    }
}

/// `total` reads its list and `change` writes its own; `twice`, `outer` and `main` go by them.
const CALLS: &str = "function total(xs: number[]): number {
  let sum = 0;
  for (const x of xs) sum += x;
  return sum;
}
function change(xs: number[]): number {
  xs.push(4);
  return xs.length;
}
function twice(xs: number[]): number { return total(xs) + total(xs); }
function outer(xs: number[]): number { return twice(xs) + 1; }
function apart(n: number): number { return n * 2; }
function main() {
  const xs = [1, 2, 3];
  console.log(outer(xs), change(xs), total(xs), apart(xs.length), xs.length);
}
";

#[test]
fn an_edit_that_changes_no_answer_asks_nobody_else() {
    let edits = [
        ("return n * 2", "return n * 2 + n"),
        ("return sum;", "if (sum > 99) return 99; return sum;"),
        ("xs.push(4);", "xs.push(4); xs.push(5);"),
        ("let sum = 0;", "let sum = 0; sum += xs.length;"),
    ];
    assert_eq!(asked(CALLS, &edits), vec![None; edits.len()]);
}

/// A parameter that is changed now, and one that no longer is: what calls the function, and what
/// calls that, follows, in both directions.
#[test]
fn an_answer_that_changes_reaches_those_that_go_by_it() {
    let edits = [
        ("let sum = 0;", "let sum = 0; xs.push(7);"),
        ("xs.push(4);", "console.log(xs.length);"),
        ("let sum = 0;", "let sum = 0; xs = [1];"),
    ];
    followed(CALLS, &edits);
}

/// The edits one after another: each is of the kept check, whatever was edited between.
#[test]
fn answers_come_and_go_over_a_series() {
    let mut d = Differential::start(&[("main.velt", CALLS)]).expect("the program builds");
    let mut now = CALLS.to_string();
    let steps = [
        ("return sum;", "if (sum > 99) return 99; return sum;"),
        ("xs.push(4);", "xs.push(4); xs.push(5);"),
        ("return n * 2", "return n * 3 + n"),
        ("if (sum > 99) return 99; return sum;", "return sum;"),
        ("xs.push(4); xs.push(5);", "xs.push(4);"),
        ("return n * 3 + n", "return n * 2"),
    ];
    for (from, to) in steps {
        now = now.replacen(from, to, 1);
        let out = d.reload(&[("main.velt", &now)]);
        assert!(matches!(out, Reload::Warm), "{to}: {out:?}");
        assert_eq!(over_all(&d), None, "{to}");
    }
}

/// Closures: what one changes of what it captured, and one kept or not.
#[test]
fn closures_are_asked_with_the_function_that_makes_them() {
    let src =
        "function each(xs: number[], f: (n: number) => void): void { for (const x of xs) f(x); }
function count(xs: number[]): number {
  let n = 0;
  const seen: number[] = [];
  each(xs, (x) => { n += x; });
  return n + seen.length;
}
function main() { const xs = [1, 2]; console.log(count(xs), xs.length); }
";
    let edits = [
        ("n += x;", "n += x; seen.push(x);"),
        ("n += x;", "n -= x;"),
        ("n += x;", "n = x;"),
        // It makes no closure any more.
        ("each(xs, (x) => { n += x; });", "n += xs.length;"),
        (
            "for (const x of xs) f(x);",
            "for (const x of xs) { f(x); f(x); }",
        ),
    ];
    followed(src, &edits);
}

/// Where another function may hold up an edited one's answer, or be raised by it, the whole program
/// is asked.
#[test]
fn circles_and_shared_slots_are_asked_as_a_whole() {
    let circle = "function even(xs: number[], n: number): boolean { return n === 0 ? true : odd(xs, n - 1); }
function odd(xs: number[], n: number): boolean { return n === 0 ? false : even(xs, n - 1); }
function main() { const xs = [1]; console.log(even(xs, 4), xs.length); }
";
    let why = asked(
        circle,
        &[("return n === 0 ? true", "n -= 0; return n === 0 ? true")],
    );
    assert_eq!(why, [Some("a circle of calls".into())]);
    let slot = "class Shape { size(xs: number[]): number { return xs.length; } }
class Square extends Shape { override size(xs: number[]): number { return xs.length * 2; } }
function sized(s: Shape, xs: number[]): number { return s.size(xs); }
function main() { const xs = [1]; console.log(sized(new Square(), xs), sized(new Shape(), xs), xs.length); }
";
    let edits = [("return xs.length * 2", "return xs.length * 3 + 1")];
    assert_eq!(asked(slot, &edits), [None]);
    followed(
        slot,
        &[("return xs.length * 2", "xs.push(1); return xs.length * 2")],
    );
}

/// A function used as a value has its changed parameters lowered in the end (`finish.rs`); those that
/// call it by its name go by what it had before.
#[test]
fn a_function_used_as_a_value_is_lowered_again() {
    let src = "function fill(xs: number[]): number { xs.push(1); return xs.length; }
function both(xs: number[]): number { return fill(xs) + 1; }
function run(f: (xs: number[]) => number): number { return f([5]); }
function main() { const xs = [1]; console.log(both(xs), run(fill), xs.length); }
";
    let edits = [
        ("return fill(xs) + 1", "return fill(xs) + 2 + xs.length"),
        ("xs.push(1); return", "xs.push(1); xs.push(2); return"),
    ];
    assert_eq!(asked(src, &edits), vec![None; edits.len()]);
    followed(src, &[("xs.push(1); return", "return")]);
}

/// Each of `steps`, one after another from the check of `src`.
fn series(src: &str, steps: &[(&str, &str)]) {
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    let mut now = src.to_string();
    for (from, to) in steps {
        assert!(now.contains(from), "{from}");
        now = now.replacen(from, to, 1);
        match d.reload(&[("main.velt", &now)]) {
            Reload::Warm => {}
            // The next save is still compared with a cold build of its own.
            Reload::Refused(why) => assert!(why.starts_with("the edit changes "), "{to}: {why}"),
        }
    }
}

/// A function that comes to share what it borrows keeps it, though it takes it as before: a caller
/// that gives it a part of a constant made at each use keeps that constant in the module state
/// (`kept_by_share`), and no longer does when the function only reads again.
#[test]
fn a_parameter_that_is_shared_is_an_answer() {
    let direct = "interface Point { n: number }
const N: { a: Point } = { a: { n: 1 } };
function g(v: Point, boxes: Point[]): void { boxes.push({ n: 2 }); console.log(v.n); }
function main() { const boxes: Point[] = [{ n: 0 }]; boxes.fill({ n: 3 }); g(N.a, boxes); boxes[0].n = 5; console.log(N.a.n); }
";
    let through = "interface Point { n: number }
const N: { a: Point } = { a: { n: 1 } };
function g(v: Point, boxes: Point[]): void { boxes.push({ n: 2 }); console.log(v.n); }
function h(v: Point, boxes: Point[]): void { g(v, boxes); }
function main() { const boxes: Point[] = [{ n: 0 }]; boxes.fill({ n: 3 }); h(N.a, boxes); boxes[0].n = 5; console.log(N.a.n); }
";
    let (reads, keeps) = ("console.log(v.n);", "boxes.fill(v);");
    for src in [direct, through] {
        series(src, &[(reads, keeps), (keeps, reads), (reads, keeps)]);
        series(
            &src.replacen(reads, keeps, 1),
            &[(keeps, reads), (reads, keeps)],
        );
    }
}

/// A module's constant that holds a function: what calls it goes by what the function changes, in a
/// program that reads something out of a `shared`.
#[test]
fn a_constant_function_s_callers_follow_it() {
    let src = "class Item { n: number; constructor(n: number) { this.n = n; } }
const poke = (o: Item): void => { console.log(o.n); };
function f(x: Item): void { poke(x); }
function top(x: Item): void { f(x); }
function main() {
  const s = shared([new Item(1)]);
  console.log(s[0].n);
  const it = new Item(2);
  top(it);
  console.log(it.n);
}
";
    let (reads, writes) = ("console.log(o.n); };", "o.n = 1; };");
    series(src, &[(reads, writes), (writes, reads), (reads, writes)]);
    series(
        &src.replacen(reads, writes, 1),
        &[(writes, reads), (reads, writes)],
    );
}

/// A constant that only the inference finds taken over (`keep` keeps what it is given, by its body) is
/// kept in the module state from there on. It is in a reload too, where the functions that name it
/// aren't asked again; an edit of one asks the whole program.
#[test]
fn a_constant_the_inference_keeps_is_kept_in_a_reload() {
    let src = "type Item = { n: number };
const N = { a: { n: 1 }, b: { n: 2 } };
const store: Item[] = [];
function keep(q: Item): void { store.push(q); }
function pass(q: Item): void { keep(q); }
function fill(): void { pass(N.a); }
function apart(n: number): number { return n * 2; }
function main() {
  fill();
  fill();
  console.log(store.length, apart(store[0].n));
}
";
    let named = "a function that names a constant the inference keeps";
    let edits = [
        ("return n * 2;", "return n * 3;"),
        ("fill();\n  fill();", "fill();\n  fill();\n  fill();"),
        ("pass(N.a);", "pass(N.b);"),
        ("pass(N.a);", "pass(N.a); console.log(1);"),
    ];
    let said = asked(src, &edits);
    let said: Vec<Option<&str>> = said.iter().map(Option::as_deref).collect();
    assert_eq!(said, [None, None, Some(named), Some(named)]);
}

/// A closure in a call that is an error is in no body, and made all the same: the modes of the edited
/// function alone are not asked for, and the reload refuses the edit for its error.
#[test]
fn an_edit_with_an_error_around_a_closure_refuses_for_the_error() {
    let src = "function run(f: () => Promise<void>): void { f().catch(() => {}); }
async function main(): Promise<void> {
  const held = [1];
  run(async () => { held.push(2); console.log(held.length); });
  await sleep(1);
}
";
    let edited = src.replacen("  run(async", "  sleep(1)(async", 1);
    let mut d = Differential::start(&[("main.velt", src)]).expect("the program builds");
    let out = d.reload(&[("main.velt", &edited)]);
    assert!(
        matches!(&out, Reload::Refused(why) if why.contains("not callable")),
        "{out:?}"
    );
}

/// [`CALLS`] with closures and what they are given to: a program's first is checked cold.
fn calls() -> String {
    CALLS.replacen(
        "const xs = [1, 2, 3];",
        "const one = () => 1;\n  const xs = [one(), 2, 3].map((x) => x + 0).filter((x) => x > 0);",
        1,
    )
}

/// A closure the edit makes is asked with the function that makes it, and nobody else, or whoever goes by an
/// answer it changes: one that writes a captured list makes `total` and all that call it change theirs.
#[test]
fn a_closure_the_edit_makes_is_asked_with_its_function() {
    let edits = [
        (
            "return n * 2",
            "const f = (k: number) => k * 2; return f(n)",
        ),
        (
            "return n * 2",
            "const f = (k: number) => { const g = () => k + n; return g; }; return f(n)()",
        ),
    ];
    assert_eq!(asked(&calls(), &edits), vec![None; edits.len()]);
    followed(
        &calls(),
        &[
            (
                "let sum = 0;",
                "const grow = () => { xs.push(7); }; grow(); let sum = 0;",
            ),
            (
                "xs.push(4);\n  return xs.length;",
                "const read = () => xs.length; return read();",
            ),
            (
                "return sum;",
                "const least = xs.filter((x) => x > 1); return sum + least.length;",
            ),
        ],
    );
}

/// More of them than there is room for ask the whole program.
#[test]
fn more_closures_than_there_is_room_for_ask_the_whole_program() {
    let many: String = (0..70)
        .map(|i| format!("const f{i} = () => n + {i}; "))
        .collect();
    let sum: Vec<String> = (0..70).map(|i| format!("f{i}()")).collect();
    let edit = format!("{many}return {};", sum.join(" + "));
    let out = asked(&calls(), &[("return n * 2;", &edit)]);
    assert_eq!(out, [Some("other definitions or types".to_string())]);
}

/// Which literals keep their type is a table of the bodies' check, which the inference doesn't read: an edit of
/// one is no reason to ask more, nor for a compiler that compares to stop.
#[test]
fn an_edit_of_a_literal_that_keeps_its_type_asks_nobody_else() {
    let src = "function shown(s: string): string {
  let last = \"\";
  const show = () => (last === \"\" ? \"none\" : last);
  if (s.length > 1) { last = s; }
  return show();
}
function main() { console.log(shown(\"a\"), shown(\"ab\")); }
";
    let edits = [
        ("? \"none\" : last", "? last : \"some\""),
        ("last = s;", "last = s.length > 2 ? \"long\" : \"short\";"),
    ];
    assert_eq!(asked(src, &edits), vec![None; edits.len()]);
}
