//! Warm reloads of edits that use types the program had none of.

use super::{Differential, Reload};

const LIB: &str = "export class Item { name = \"a\"; tags: string[] = [\"x\", \"yy\"]; n = 2; }
export function items(): Item[] { return [new Item(), new Item()]; }
export function other(n: number): number { return n * 3; }
";
/// `rest` uses what the edits use of std: std code nothing used is checked with the whole program.
const MAIN: &str = "import { Item, items, other } from \"./lib\";
function show(all: Item[]): string {
  // here
  return all[0].name;
}
function rest(): string {
  const words = [\"b\", \"cc\"];
  const known = new Map<string, boolean>([[\"b\", true]]);
  known.set(\"d\", false);
  const seen = new Set<string>(words);
  const first = words.find((w) => w.length > 1);
  const all = words.filter((w) => w !== \"b\").map((w) => w.length).join();
  return `${other(4)} ${all} ${known.get(\"b\")} ${seen.size} ${first === undefined ? 0 : first}`;
}
function main() { console.log(show(items()), rest()); }
";

/// Reloads `MAIN` with each of `lines` in turn in the place of its comment, and then as it was: every
/// version is the cold build's. Why each was lowered whole, if it was.
fn with_lines(lines: &[&str]) -> Vec<Option<String>> {
    let files = [("main.velt", MAIN), ("lib.velt", LIB)];
    let mut d = Differential::start(&files).expect("the program builds");
    d.seeded = true;
    let mut whole = vec![];
    for line in lines.iter().chain(&["// here"]) {
        let now = MAIN.replace("// here", line);
        let out = d.reload(&[("main.velt", &now)]);
        assert!(matches!(out, Reload::Warm), "{line}: {out:?}");
        whole.push(d.whole.clone());
    }
    whole
}

/// The number the first new type has is another type in each version, and the first one writes a tuple's
/// element as no code did before: no function was told otherwise of what it asked.
#[test]
fn an_edit_that_uses_a_new_type_is_spliced() {
    let whole = with_lines(&[
        "const at: [string, boolean, number] = [all[1].name, true, 1]; if (at[1]) { return at[0]; }",
        "const at: [boolean, string][] = [[false, \"q\"]]; for (const [b, s] of at) { if (b) { return s; } }",
        "const at: [string, number][] = [[all[0].tags[1], 4]]; for (const [s, n] of at) { return s + n; }",
        "const at: [string, boolean, number] = [all[1].name, true, 1]; return at[0] + at[2];",
    ]);
    assert!(whole.iter().all(Option::is_none), "{whole:#?}");
}

/// A function literal is a type of its own, and a definition whose number the next version gives to
/// another one.
#[test]
fn an_edit_that_adds_a_function_literal_reloads_warm() {
    let whole = with_lines(&[
        "return all.map((i) => i.name + i.n).join();",
        "const n = all.length; return all.map((i) => i.name + n).join();",
        "const long = (s: string): boolean => s.length > 1; return all[0].tags.filter(long).join() + all.map((i) => i.n).join();",
        "return all.map((i) => i.n).join() + all.filter((i) => i.n > 1).length;",
    ]);
    assert_eq!(whole.last(), Some(&None), "back as it was: {whole:#?}");
}

/// A `Map` the program had none of brings std's code for it.
#[test]
fn an_edit_that_uses_a_new_instance_of_std_reloads_warm() {
    let whole = with_lines(&[
        "const m = new Map<string, number>(); m.set(\"k\", all[0].n); return `${m.get(\"k\")}`;",
        "const m = new Map<string, Item>(); m.set(\"k\", all[1]); return m.get(\"k\")!.name;",
        "const s = new Set<number>([1, 2]); return `${s.size}`;",
        "const p = new Map<string, [number, string]>(); p.set(\"t\", [all[0].n, \"t\"]); return `${p.size}`;",
    ]);
    assert_eq!(whole.last(), Some(&None), "back as it was: {whole:#?}");
}

/// The function literal an edit made read what the next version, which lacks it, changes: an
/// element no code assigned. What is gone isn't lowered again.
#[test]
fn an_answer_changes_that_only_a_gone_function_read() {
    let whole = with_lines(&[
        "const ps: [string, number][] = [[all[0].name, 1]]; return ps.map((p) => { const s = p[0]; return s + p[1] + s; }).join();",
        "const t: [string, number] = [all[0].name, 1]; t[0] = \"zz\"; t[1] = 4; return t[0] + t[1];",
        "const ps: [string, number][] = [[all[0].name, 1]]; return ps.map((p) => { const s = p[0]; return s + p[1]; }).join();",
    ]);
    assert_eq!(whole.last(), Some(&None), "back as it was: {whole:#?}");
}

/// The cycle collector's table of classes, which `main` registers, has those of the edit too.
#[test]
fn an_edit_that_makes_another_class_on_a_cycle_reloads_warm() {
    let main =
        "class Ring<T> { next: Ring<T> | null = null; v: T; constructor(v: T) { this.v = v; } }
function ring(): number { const r = new Ring<number>(1); r.next = r; return r.v; }
function show(h: string[]): string {
  // here
  return `${h.length}`;
}
function main() { console.log(ring(), show([\"a\", \"b\"])); }
";
    let mut d = Differential::start(&[("main.velt", main)]).expect("the program builds");
    d.seeded = true;
    for line in [
        "const l = new Ring<string>(h[0]); l.next = l; return l.v;",
        "const l = new Ring<string>(h[0]); l.next = l; const f = () => l.v; return f();",
        "const l = new Ring<boolean>(true); l.next = l; return `${l.v}`;",
        "// here",
    ] {
        let out = d.reload(&[("main.velt", &main.replace("// here", line))]);
        assert!(matches!(out, Reload::Warm), "{line}: {out:?}");
    }
}
