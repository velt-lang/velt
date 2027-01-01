//! An edit that is the first to use a part of std (`stdUsed`): the running version's check left std's code for it
//! out, and the save walks and checks it. A save that drops the last use keeps it, as values made by it may be
//! left (velt_sema `Loads::std_before`). Each is compared with a cold build, as every reload of a `Differential`.

use super::differential::{reloads, Differential, Reload};

const HELD: &str = "const box: any[] = [new Error(\"e\"), [1, \"s\"]];
function made(): any { return 7; }
async function show(): Promise<void> {
  const x: any = box.length > 100 ? box[0] : made();
  console.log(String(x), `${x}`, x == 7);
}
async function main(): Promise<void> {
  await sleep(1);
  await show();
}
";

const QUIET: &str = "async function main(): Promise<void> {
  const n = 1;
  console.log(await Promise.resolve(n));
}
";

/// The executor asks for Node's timers only where the program sets one. The save after the one that does goes on from
/// the check there was before it, which knows of none.
#[test]
fn a_part_of_std_that_is_used_no_more_is_kept() {
    let one = "const n = 1; await new Promise<void>((r) => { setTimeout(r, 1); });";
    let timer = QUIET.replace("const n = 1;", one);
    let other = QUIET.replace("const n = 1;", "const n = 1 + 2;");
    // Lowered in addition to what there is, and whole.
    for whole in [false, true] {
        let mut d = Differential::start(&[("main.velt", QUIET)]).expect("it builds");
        for text in [&timer, QUIET, &other, &timer] {
            if whole {
                d.lowering = None;
            }
            let out = d.reload(&[("main.velt", text)]);
            assert!(matches!(out, Reload::Warm), "whole: {whole}: {out:?}");
            // (Lowering that misses what the blocks call begins again without what the running version counts.)
            assert!(d.seed.is_started(), "whole: {whole}: lowered again: {text}");
        }
    }
}

/// What a value in an `any` is converted by, which asks for a `Date` only where the program makes one.
#[test]
fn the_first_date_in_an_any_and_the_last() {
    let date = HELD.replace("return 7;", "return new Date(1705311000000);");
    let text = HELD.replace("return 7;", "return \"a text\";");
    let edits = [date.as_str(), HELD, &date, &text].map(str::to_string);
    // (The first is checked cold: a `Date` is among the values an `any` holds then.)
    let out = reloads(HELD, &edits);
    assert!(
        out[1..].iter().all(|o| matches!(o, Reload::Warm)),
        "{out:?}"
    );
}

/// A text of an `any` tells the classes of the program apart. An edit that is the first to need a class of std has it
/// checked whole: the code of that text is std's, which no edit checks again.
#[test]
fn a_class_of_std_more_is_known_where_classes_are_matched() {
    let src = "function held(n: number): any { return n; }
function text(a: any): string { return `${a}`; }
function main() { const z: any = { q: 1 }; console.log(z, `${z}`, text(held(1))); }
";
    for value in [
        "new Set<number>([n])",
        "new WeakMap<object, number>()",
        "new Map<string, number>([[\"a\", n]])",
        "new URL(\"http://a.b/c\")",
    ] {
        let first = src.replace("return n;", &format!("return {value};"));
        // (Each is compared with a cold build, where it is taken from the kept check.)
        reloads(src, &[first, src.replace("return n;", "return n + 1;")]);
    }
}
