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
function apart(n: number): number { return n * 2; }
function main() {
  const times = { n: 0 };
  view(times);
  list.fire();
  for (const s of shapes()) console.log(s.name, s.area());
  console.log(rows(), apart(times.n));
}
";

/// The versions of [`SRC`] with `// here` replaced by each of `texts`, one after another: how many functions each
/// lowered, and why where it was all of them.
fn saves(texts: &[&str]) -> Vec<Result<usize, String>> {
    let mut d = Differential::start(&[("main.velt", SRC)]).expect("the program builds");
    (texts.iter())
        .map(|text| {
            let out = d.reload(&[("main.velt", &SRC.replace("// here", text))]);
            match (out, d.whole.take()) {
                (Reload::Refused(why), _) => Err(format!("cold: {why}")),
                (Reload::Warm, Some(why)) => Err(why),
                (Reload::Warm, None) => Ok(d.again.len()),
            }
        })
        .collect()
}

#[test]
fn a_function_literal_more_or_fewer_lowers_no_other_functions() {
    let added = "list.on(() => { times.n += 10; });";
    let two = "list.on(() => { times.n += 10; }); list.on(() => { times.n *= 2; });";
    let out = saves(&[added, "", added, two, added, two, "", two, added, ""]);
    println!("{out:?}");
    assert!(out.iter().all(|o| o.as_ref().is_ok_and(|n| *n < 40)), "{out:?}");
}
