//! Edits written by hand that look as if they said nothing new (`within.rs`).

use super::differential::{Differential, Reload};

/// Edits that look calm, one after the other, with some that go over the whole program, mistakes and undoing between
/// them. (`both` is the first to ask what its union is made of when it is checked again: nothing new.)
/// `VELT_WITHIN_SEED` and `VELT_WITHIN_EDITS` ask for others and more.
#[test]
fn edits_that_look_calm() {
    let lib = "export type Row = { id: number; name: string; on: (() => void) | null };
export const rows: Row[] = [];
export const table: Record<string, number> = { kind: 1, size: 2 };
export const steps = [1, 2, 3];
export const limit = 5;
export function scaled(n: number, by: number = 2): number { return n * by; }
export function pick<T>(xs: T[], i: number): T { return xs[i]; }
export function hold(r: Row): Row { const same = r; return same; }
export function keyed(k: string): number { const at = \"kind\"; return (table[at] ?? 0) + k.length; }
export function named(n: number): string { switch (n) { case 1: return \"one\"; case 2: return \"two\"; default: return \"many\"; } }
export function stop(n: number): number { if (n > 1000) throw new Error(\"stop\"); return n; }
export function never(): never { throw new RangeError(\"never\"); }
export class Cell { private v = 1; seen = 0; get value(): number { return this.v; } set value(n: number) { this.v = n; this.seen += 1; } given(): Cell { const me = this; return me; } add(r: Row): void { const at = r.id; if (at > 0) this.seen += at; } }
export class Loud extends Cell { override given(): Cell { const n = this.seen; if (n > 3) this.seen = 0; return this; } }
export const turn = (n: number): number => { const by = 1; return n + by; };
";
    let main = "import { rows, table, steps, limit, scaled, pick, hold, keyed, named, stop, never, Cell, Loud, turn, type Row } from \"./lib\";
let count = 0;
const seen: string[] = [];
function row(id: number): Row { const name = `r${id}`; return { id, name, on: null }; }
function press(c: Cell, r: Row): () => void { const by = 2; const mine = r; return () => { const n = c.value; c.value = n + by; count += 1; seen.push(mine.name); }; }
function reads(a: any): string { const k = \"id\"; const v = a[k]; return `${v}`; }
function tries(n: number): string { let t = \"\"; try { const m = stop(n); t = `${m}`; } catch (e) { t = e.message; } return t; }
function loops(): number { let sum = 0; for (let i = 0; i < steps.length; i++) { sum += steps[i]; } return sum; }
function both(x: number | string): string { if (typeof x === \"string\") { return x; } const y = x + 1; return `${y}`; }
function main() {
  const c: Cell = count > 5 ? new Cell() : new Loud();
  const r = row(1); rows.push(r); r.on = press(c, r); r.on();
  const f = pick([press(c, hold(r))], 0); f(); c.given().add(r);
  console.log(c.value, c.seen, count, seen.join(), reads(r), tries(3), tries(2000), loops(), both(1), both(\"b\"), keyed(\"k\"), named(2), scaled(3), scaled(3, 4), turn(1), limit, Object.keys(table).join());
  if (count > 99) never();
}
main();
";
    // (file, from, to); each is made and taken back at random.
    let edits: &[(usize, &str, &str)] = &[
        (0, "by: number = 2", "by: number = 3"),
        (0, "by: number = 2", "by: number = limit"),
        (0, "return n * by;", "const r = n * by; return r + 1;"),
        (0, "return xs[i];", "const at = i; return xs[at];"),
        (0, "return xs[i];", "return xs[xs.length - 1 - i];"),
        (0, "const same = r; return same;", "return r;"),
        (
            0,
            "const same = r; return same;",
            "const same = r; same.id += 1; return same;",
        ),
        (
            0,
            "const same = r; return same;",
            "const same = r; rows.push(same); return same;",
        ),
        (0, "const at = \"kind\";", "const at = \"size\";"),
        (0, "const at = \"kind\";", "const at = k;"),
        (
            0,
            "case 1: return \"one\";",
            "case 1: return \"first\"; case 3: return \"three\";",
        ),
        (
            0,
            "if (n > 1000) throw new Error(\"stop\");",
            "if (n > 100) throw new Error(\"stop\");",
        ),
        (0, "if (n > 1000) throw new Error(\"stop\");", ""),
        (
            0,
            "if (n > 1000) throw new Error(\"stop\");",
            "if (n > 1000) throw new TypeError(\"stop\");",
        ),
        (
            0,
            "if (n > 1000) throw new Error(\"stop\");",
            "if (n > 1000) never();",
        ),
        (
            0,
            "get value(): number { return this.v; }",
            "get value(): number { return this.v + this.seen; }",
        ),
        (
            0,
            "get value(): number { return this.v; }",
            "get value(): number { this.seen += 1; return this.v; }",
        ),
        (0, "const me = this; return me;", "return this;"),
        (
            0,
            "const me = this; return me;",
            "const me = this; me.v = me.v + 1; return me;",
        ),
        (
            0,
            "if (n > 3) this.seen = 0;",
            "if (n > 3) this.seen = n - 3;",
        ),
        (
            0,
            "if (at > 0) this.seen += at;",
            "if (at > 0) { this.seen += at; r.id = 0; }",
        ),
        (
            0,
            "if (at > 0) this.seen += at;",
            "for (let i = 0; i < at; i++) this.seen += 1;",
        ),
        (
            0,
            "const by = 1; return n + by;",
            "const by = 1; return n - by;",
        ),
        (0, "export const limit = 5;", "export const limit = 6;"),
        (1, "const name = `r${id}`;", "const name = `row ${id}`;"),
        (
            1,
            "const name = `r${id}`;",
            "const name = id > 1 ? \"more\" : `r${id}`;",
        ),
        (
            1,
            "const by = 2; const mine = r;",
            "const by = 3; const mine = r;",
        ),
        (
            1,
            "const by = 2; const mine = r;",
            "const by = r.id; const mine = r;",
        ),
        (
            1,
            "const by = 2; const mine = r;",
            "const by = 2; const mine = { id: 9, name: \"new\", on: null };",
        ),
        (1, "c.value = n + by;", "c.value = n * by;"),
        (1, "c.value = n + by;", "c.value += by;"),
        (1, "c.value = n + by;", "c.seen = n; c.value = n + by;"),
        (1, "count += 1;", "count = count + 1;"),
        (1, "count += 1;", "count += n;"),
        (1, "const k = \"id\";", "const k = \"name\";"),
        (1, "const k = \"id\";", "const k = \"on\";"),
        (1, "const m = stop(n); t = `${m}`;", "t = `${stop(n)}!`;"),
        (1, "const m = stop(n); t = `${m}`;", "t = `${n}`;"),
        (1, "t = e.message;", "t = e.name;"),
        (1, "t = e.message;", "t = \"caught\";"),
        (1, "sum += steps[i];", "sum += steps[i] * 2;"),
        (
            1,
            "sum += steps[i];",
            "const s = steps[i]; if (s > 1) sum += s;",
        ),
        (1, "sum += steps[i];", "steps[i] += 1; sum += steps[i];"),
        (1, "const y = x + 1;", "const y = x * 2;"),
        (
            1,
            "if (typeof x === \"string\") { return x; }",
            "if (typeof x === \"string\") { return x + \"!\"; }",
        ),
        (1, "count > 5", "count > 6"),
        // Mistakes.
        (1, "const y = x + 1;", "const y: string = x + 1;"),
        (
            0,
            "const by = 1; return n + by;",
            "const by = 1; return n + bye;",
        ),
    ];
    let get = |n: &str, d: u64| {
        (std::env::var(n).ok())
            .and_then(|n| n.parse().ok())
            .unwrap_or(d)
    };
    let mut state = get("VELT_WITHIN_SEED", 1);
    let mut random = move |below: usize| {
        state = (state.wrapping_mul(6364136223846793005)).wrapping_add(1442695040888963407);
        (state >> 33) as usize % below
    };
    for (i, from, _) in edits {
        assert!([lib, main][*i].contains(from), "{from}");
    }
    let (mut within, mut long, mut values, mut refused) = (0, 0, 0, 0);
    let mut whys: std::collections::BTreeMap<String, u32> = Default::default();
    let mut d = Differential::start(&[("main.velt", main), ("lib.velt", lib)]).expect("it builds");
    let mut on: Vec<usize> = vec![];
    for step in 0..get("VELT_WITHIN_EDITS", 60) {
        let n = if step < edits.len() as u64 {
            step as usize
        } else {
            random(edits.len())
        };
        match on.iter().position(|x| *x == n) {
            Some(at) => _ = on.remove(at),
            None => {
                // One place has one edit at a time.
                on.retain(|x| edits[*x].1 != edits[n].1);
                if on.len() > 2 || random(3) == 0 {
                    on.clear();
                }
                on.push(n);
            }
        }
        let mut now = [lib.to_string(), main.to_string()];
        for x in &on {
            let (i, from, to) = edits[*x];
            now[i] = now[i].replacen(from, to, 1);
        }
        let before = d.literals;
        match d.reload(&[("main.velt", &now[1]), ("lib.velt", &now[0])]) {
            Reload::Refused(why) => {
                refused += 1;
                println!("{on:?} refused {why}");
            }
            Reload::Warm if d.literals > before => values += 1,
            Reload::Warm => match d.kept.as_ref().and_then(|k| k.not_within_its_functions()) {
                None => {
                    within += 1;
                    println!("{on:?} within");
                }
                Some(why) => {
                    long += 1;
                    *whys.entry(why.to_string()).or_default() += 1;
                }
            },
        }
    }
    println!("{within} within, {long} over the whole program, {values} values, {refused} refused: {whys:#?}");
    assert!(within > 5, "{within}");
}
