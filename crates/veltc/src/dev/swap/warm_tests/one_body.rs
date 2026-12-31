//! The passes that look at one body at a time, asked of the functions a save asks again (velt_sema
//! `kept_block.rs`). `Differential` compares each version with a cold build; a debug compiler compares what they
//! leave with what they leave over the whole program.

use super::differential::{Differential, Reload};

/// Bodies with what these passes write: moves that become shares, variables in cells, captures that are shared,
/// a constant whose part is moved out.
const SRC: &str = "class Item { constructor(public name: string, public tags: string[]) {} }
const K = { inner: [1, 2], other: [3] };
function kept(): number[] { return K.inner; }
function named(n: number): Item { const t = [`t${n}`]; const i = new Item(`i${n}`, t); return t.length > 1 ? i : new Item(i.name, t); }
function counter(from: number) {
  let now = from;
  const up = () => { now += 1; return now; };
  const read = () => now;
  return { up, read };
}
function each(xs: Item[]): string[] {
  const out: string[] = [];
  for (const x of xs) { const tags = x.tags; out.push(tags.join(\"-\")); tags.push(x.name); }
  return out;
}
function checked(n: number): number { if (n > 90) throw new Error(\"big\"); return n; }
function twice(n: number): number { return n * 2; }
function calls(n: number): number { return twice(n) + checked(n); }
function main() {
  const c = counter(3);
  const xs = [named(1), named(2)];
  console.log(c.up(), c.read(), each(xs).join(), each(xs).join(), kept().length, calls(4));
}
";

/// Each of `edits`, made of [`SRC`] alone: why these passes went over the whole program, where they did.
fn asked(edits: &[(&str, &str)]) -> Vec<Option<&'static str>> {
    let mut d = Differential::start(&[("main.velt", SRC)]).expect("the program builds");
    (edits.iter())
        .map(|(from, to)| {
            assert!(SRC.contains(from), "{from}");
            let out = d.reload(&[("main.velt", &SRC.replacen(from, to, 1))]);
            assert!(matches!(out, Reload::Warm), "{to}: {out:?}");
            let kept = d.kept.as_ref().expect("kept");
            assert_eq!(kept.over_the_whole_program(), None, "{to}: the modes");
            kept.block_over_the_whole_program()
        })
        .collect()
}

#[test]
fn a_save_asks_them_of_the_edited_functions_alone() {
    let edits = [
        // Another move, one share less, one more.
        (
            "return t.length > 1 ? i : new Item(i.name, t);",
            "return new Item(i.name + t.length, t);",
        ),
        (
            "const i = new Item(`i${n}`, t);",
            "const i = new Item(`i${n}`, t); t.push(\"x\"); t.push(i.name);",
        ),
        // A variable that needs a cell no longer, and one more use of it.
        ("now += 1; return now;", "return now + 1;"),
        (
            "const up = () => { now += 1; return now; };",
            "now += 2; const up = () => { now += 1; return now; };",
        ),
        (
            "tags.push(x.name);",
            "tags.push(x.name); const again = tags; again.push(\"z\"); out.push(tags[0]);",
        ),
        ("return n * 2;", "return n + n;"),
    ];
    assert_eq!(asked(&edits), vec![None; edits.len()]);
}

/// A constant whose part is moved out is kept once for all, by the check of a body: these passes find it there.
#[test]
fn a_part_moved_out_of_a_constant_is_no_reason_to_ask_more() {
    let edits = [
        ("return K.inner;", "return [...K.inner];"),
        ("return K.inner;", "return K.other;"),
        ("return n * 2;", "return n * K.other.length;"),
    ];
    assert_eq!(asked(&edits), vec![None; edits.len()]);
}

/// A save after another starts from the kept check too, whatever the first changed.
#[test]
fn a_series_of_saves_leaves_nothing_behind() {
    let mut d = Differential::start(&[("main.velt", SRC)]).expect("the program builds");
    let steps = [
        SRC.replacen("now += 1; return now;", "return now + 1;", 1),
        SRC.replacen("return n * 2;", "return n * 2 + 1;", 1),
        SRC.replacen("return K.inner;", "return K.other;", 1),
        SRC.to_string(),
    ];
    for step in &steps {
        let out = d.reload(&[("main.velt", step)]);
        assert!(matches!(out, Reload::Warm), "{out:?}");
    }
}
