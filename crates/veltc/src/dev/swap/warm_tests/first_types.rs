//! Saves that are the first to share a value of some type, or to borrow inside one: what lowering counts of the
//! program's types gets more, and only who asked about these types is lowered again.

use super::{Differential, Reload};

/// `label` is edited; what [`ROWS`] has is asked about the types.
fn program(body: &str) -> String {
    format!(
        "import {{ Row, Held, Box, Pair, shown, moved, total, uses }} from \"./rows\";
function label(r: Row): string {{
  {body}
  return r.name;
}}
function main(): void {{
  for (const r of [new Row(\"a\", 1), new Row(\"b\", 2)]) {{ console.log(label(r), moved({{ x: 1, y: 2 }}), total([1, 2]), uses(r)); }}
}}
"
    )
}

/// `uses` shares arrays and a `Box`, which are counted from the start, and a `Pair`; nothing borrows what is inside one.
const ROWS: &str = "export type Place = { x: number; y: number };
export type Box = { at: Place; n: number };
export class Row { tags: string[] = []; constructor(public name: string, public count: number) {} }
export class Held<T> { constructor(public value: T) {} get(): T { return this.value; } }
export type Pair = { at: [number, string]; n: number };
export function shown(p: [number, string]): string { return p[1] + p[0]; }
export function move(p: Place): void { p.x += 1; p.y += p.x; }
export function moved(p: Place): number { move(p); return p.x + p.y; }
export function total(xs: number[]): number { let n = 0; for (const x of xs) n += x; return n; }
export function uses(r: Row): number {
  const a: bool[] = [true]; const b = a; b.push(false);
  const c: usize[] = [1]; const d = c; d.push(2);
  const e: u16[][] = [[1]]; const f = e; f.push([2]);
  const g: Box = { at: { x: 1, y: 1 }, n: r.count }; const h = g; h.n += 1;
  const i: Pair = { at: [1, shown([2, \"b\"])], n: 1 }; const j = i; j.n += 1;
  return a.length + c.length + e.length + g.n + i.n;
}
";

fn start() -> Differential {
    Differential::start(&[("main.velt", &program("")), ("rows.velt", ROWS)])
        .expect("the program builds")
}

/// Put in, taken out and put in again: each version is a cold build's. The first and the third lower no function of
/// the other file.
#[test]
fn the_first_value_of_a_type_lowers_the_edited_file_alone() {
    for body in [
        "const m = new Map<i32, bool[]>(); m.set(1, [true]); console.log(m.has(1));",
        "const w: u16[][] = [[1], [2]]; const v = w; v.push([3]); console.log(w.length);",
        "const h = new Held<bool[]>([true]); const g = h; console.log(g.get().length);",
        "const o: Box = { at: { x: r.count, y: 1 }, n: 1 }; const p = o; p.at.x += 1; console.log(o.at.x);",
    ] {
        let mut d = start();
        for text in [body, "", body] {
            let out = d.reload(&[("main.velt", &program(text))]);
            assert!(matches!(out, Reload::Warm), "{text}: {out:?}");
            assert_eq!(d.whole, None, "{text}: lowered whole");
            let others = |f: &&String| f.contains("moved") || f.contains("total");
            assert_eq!(d.again.iter().find(others), None, "{text}");
        }
    }
}

/// `shown` was told that nobody else refers to the tuple it is given. With one inside a counted object, given to it
/// there, somebody may: `shown` is lowered again, though the edit is in another file.
#[test]
fn who_was_told_that_a_reference_is_the_only_one_is_lowered_again() {
    let mut d = start();
    let body = "const o: Pair = { at: [r.count, \"c\"], n: 1 }; const p = o; console.log(shown(p.at), o.n);";
    let out = d.reload(&[("main.velt", &program(body))]);
    assert!(matches!(out, Reload::Warm), "{out:?}");
    assert_eq!(d.whole, None);
    let again = |name: &str| d.again.iter().any(|f| f.ends_with(name));
    assert!(again("N5shown") && !again("N5total"), "{:?}", d.again);
}

/// Types that are counted for the first time, shared before or not: whichever way they are lowered, a cold build's.
#[test]
fn a_type_counted_for_the_first_time_is_a_cold_build_s() {
    for body in [
        "const s = new Set<i32>(); s.add(4); console.log(s.has(r.count as i32));",
        "const t: [bool, Row][] = [[true, r]]; const u = t; console.log(u.length, t[0][1].name);",
        "const p = { x: 1, y: 2 }; const q = p; q.x += 1; console.log(moved(p));",
        "const p = { x: 1, y: 2 }; const all = [p, p]; all[0].x = 5; console.log(moved(all[1]));",
        "const xs = [1, 2]; const ys = xs; ys.push(3); console.log(total(xs));",
        "const l: [number, string] = [1, \"a\"]; const k = l; k[0] = 2; console.log(l[0]);",
    ] {
        let mut d = start();
        for text in [body, "", body] {
            d.reload(&[("main.velt", &program(text))]);
        }
    }
}
