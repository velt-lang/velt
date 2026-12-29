//! What a reload's program has in common with the version before keeps its numbers (velt_sema
//! `kept_numbers.rs`), so a save that adds or takes away a function literal or a type lowers what it changed and not
//! the whole program. `Differential` compares each version with a cold build.

use super::differential::{Differential, Reload};

/// A program with much that the passes make after the bodies: functions that `any` is converted to, adapters of
/// interfaces, unions and object types without names.
const SRC: &str = "interface Shape { area(): number; name: string }
class Square implements Shape { constructor(public side: number) {} area(): number { return this.side * this.side; } name = \"square\"; }
type Row = { id: number; show?: (n: number) => string; more?: () => number | undefined };
const held: any = { id: 3, show: (n: number) => `s${n}`, more: () => 7 };
const list: { on: (f: () => void) => void; fire: () => void } = (() => {
  const all: (() => void)[] = [];
  return { on: (f: () => void) => { all.push(f); }, fire: () => { for (const f of all) f(); } };
})();
function shapes(): Shape[] { return [new Square(2), { area: () => 5, name: \"odd\" }]; }
function rows(): string {
  const r = held as Row;
  const f = held.show as (n: number) => string;
  return `${r.id} ${r.show?.(1)} ${r.more?.()} ${f(2)}`;
}
function view(times: { n: number }): void {
  list.on(() => { times.n += 1; });
  // here
}
const shown = { last: \"\", first: 0, note: \"\" };
function change(n: number): number { shown.first = n; shown.note = `${n}`; return n; }
function told(text: string, n: number): string { return `${text} ${n}`; }
function tells(): string { return told(shown.last, change(3)) + told(shown.note, change(4)); }
function apart(n: number): number { return n * 2; }
function main() {
  const times = { n: 0 };
  view(times);
  list.fire();
  for (const s of shapes()) console.log(s.name, s.area());
  console.log(rows(), apart(times.n), tells());
}
";

/// The versions of [`SRC`] that `edits` give, each made of `SRC`, one after another: how many functions each
/// lowered, and why where it was all of them.
fn saves(edits: &[(&str, &str)]) -> Vec<Result<usize, String>> {
    let mut d = Differential::start(&[("main.velt", SRC)]).expect("the program builds");
    (edits.iter())
        .map(|(from, to)| {
            assert!(SRC.contains(from), "{from}");
            let out = d.reload(&[("main.velt", &SRC.replace(from, to))]);
            match (out, d.whole.take()) {
                (Reload::Refused(why), _) => Err(format!("cold: {why}")),
                (Reload::Warm, Some(why)) => Err(why),
                (Reload::Warm, None) => Ok(d.again.len()),
            }
        })
        .collect()
}

/// Did each lower a few functions alone: those of the file, and what is made of them?
fn few(out: &[Result<usize, String>]) {
    assert!(
        out.iter().all(|o| o.as_ref().is_ok_and(|n| *n < 100)),
        "{out:?}"
    );
}

const HERE: &str = "// here";
const ONE: (&str, &str) = (HERE, "list.on(() => { times.n += 10; });");
const TWO: (&str, &str) = (
    HERE,
    "list.on(() => { times.n += 10; }); list.on(() => { times.n *= 2; });",
);
const NONE: (&str, &str) = (HERE, HERE);

/// Back and forth, too: the numbers are those of the version before, whatever the check's own are, which start from
/// the first version each time.
#[test]
fn a_function_literal_more_or_fewer_lowers_no_other_functions() {
    let apart = ("return n * 2;", "const k = n * 3; return k;");
    few(&saves(&[
        ONE, NONE, ONE, TWO, apart, ONE, TWO, NONE, TWO, ONE, apart, NONE,
    ]));
}

/// Many saves in a row, one of three each time.
#[test]
fn numbers_do_not_grow_without_end() {
    let all = [ONE, TWO, NONE];
    let edits: Vec<_> = (0..20).map(|i| all[(i * 7 + i / 3) % 3]).collect();
    let mut d = Differential::start(&[("main.velt", SRC)]).expect("the program builds");
    let defs = |d: &Differential| d.lowering.as_ref().expect("a lowering").hir().defs.len();
    let first = defs(&d);
    for (from, to) in edits {
        d.reload(&[("main.velt", &SRC.replace(from, to))]);
        assert_eq!(d.whole, None);
    }
    assert!(defs(&d) - first < 50, "{first} -> {}", defs(&d));
}

/// A function literal that is the first to write a field, or to assign one: who asked whether code does is lowered
/// again, in a file no edit is in too.
#[test]
fn a_first_write_of_a_field_lowers_those_that_asked() {
    let part = "export type Shown = { last: string; other: string; first: number };
export const shown: Shown = { last: \"a\", other: \"b\", first: 0 };
export function change(n: number): number { shown.first = n; shown.other = `${n}`; return n; }
function told(text: string, n: number): string { return `${text} ${n}`; }
export function tells(s: Shown, f: () => number): string {
  return told(s.last, f()) + told(s.other, f());
}
";
    let main = |more: &str| {
        format!(
            "import {{ change, shown, tells }} from \"./part\";
function run(all: (() => void)[]): void {{ for (const f of all) f(); }}
function main() {{
  const all: (() => void)[] = [() => {{ change(1); }}];
  {more}
  run(all);
  console.log(tells(shown, () => change(1)), shown.first);
}}
"
        )
    };
    let write = "all.push(() => { shown.last = `${shown.first}`; });";
    let mut d = Differential::start(&[("main.velt", &main("")), ("part.velt", part)])
        .expect("the program builds");
    for more in [write, "", write] {
        let out = d.reload(&[("main.velt", &main(more))]);
        assert!(matches!(out, Reload::Warm), "{out:?}");
        assert_eq!(d.whole, None, "{more}");
        let asked = d.again.iter().any(|f| f.contains("tells"));
        assert!(asked || more.is_empty(), "{:?}", d.again);
    }
}

/// The trace glue of a function type tells the closures made at it apart (glue/trace_env.rs), in a program that holds
/// some in a weak map: one more, and it is lowered again, though no file it is of is edited.
#[test]
fn a_literal_held_weakly_lowers_the_glue_that_looks_into_it() {
    let part = "export class Key { n = 0; other: Key | null = null; }
const held = new WeakMap<Key, () => void>();
export function hold(k: Key, f: () => void): void { held.set(k, f); }
export function fire(k: Key): void { held.get(k)?.(); }
";
    let main = |more: &str| {
        format!(
            "import {{ fire, hold, Key }} from \"./part\";
function main() {{
  const k = new Key();
  const seen = new Key();
  hold(k, () => {{ seen.n += 1; }});
  fire(k);
  {more}
  console.log(seen.n);
}}
"
        )
    };
    let more = "const o = new Key(); hold(o, () => { seen.n += 10; }); fire(o);";
    let mut d = Differential::start(&[("main.velt", &main("")), ("part.velt", part)])
        .expect("the program builds");
    for text in [more, "", more] {
        let out = d.reload(&[("main.velt", &main(text))]);
        assert!(matches!(out, Reload::Warm), "{out:?}");
        assert_eq!(d.whole, None, "{text}");
    }
}

/// A type that is new is the whole program's to lower. One that is gone keeps its number, which it has again when
/// it is back.
#[test]
fn a_type_that_goes_and_comes_back_has_its_number() {
    let made = (
        HERE,
        "const pairs: [string, number][][] = [[[`a`, times.n]]]; times.n += pairs.length;",
    );
    let mut out = saves(&[made, NONE, made, ONE, made]);
    let first = out.remove(0);
    assert!(
        matches!(&first, Err(why) if why.starts_with("the edit makes other types")),
        "{first:?}"
    );
    few(&out);
}

/// A class with a field more in its middle is another class to all that use it, in the edited file or not: the whole
/// program is checked and lowered again.
#[test]
fn a_field_in_the_middle_of_a_class_lowers_all() {
    let more = (
        "name = \"square\"; }",
        "color = \"red\"; name = \"square\"; }",
    );
    let out = saves(&[more]);
    assert!(
        matches!(&out[0], Err(why) if why.starts_with("cold: ")),
        "{out:?}"
    );
}

/// With more numbers free than are worth keeping they start anew, and so does the lowering: here a thousand
/// function literals are another function's, so there are as many definitions and types as before.
#[test]
fn numbers_that_start_anew_leave_nothing_of_the_lowering_before() {
    let literals: String = (0..1100)
        .map(|n| format!("  all.push(() => {n});\n"))
        .collect();
    let src = |first: &str, second: &str| {
        format!(
            "function first(all: (() => number)[]): void {{\n{first}}}
function second(all: (() => number)[]): void {{\n{second}}}
function main() {{
  const all: (() => number)[] = [() => 7];
  first(all);
  second(all);
  let sum = 0;
  for (const f of all) sum += f();
  console.log(sum, all.length);
}}
"
        )
    };
    // As long as the literals: a body that outgrows its room is checked cold.
    let none = format!("  // {}\n", "-".repeat(literals.len()));
    let (one, other) = (src(&literals, &none), src(&none, &literals));
    let mut d = Differential::start(&[("main.velt", &one)]).expect("the program builds");
    for text in [&other, &one] {
        let out = d.reload(&[("main.velt", text)]);
        assert!(matches!(out, Reload::Warm), "{out:?}");
        let why = d.whole.take().unwrap_or_default();
        assert!(why.contains("numbers are free"), "{why}");
    }
}
