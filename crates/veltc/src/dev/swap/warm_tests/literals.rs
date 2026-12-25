//! Constants whose value the code that reads them holds a copy of, edited to one that is made and
//! back: what the kept check or the running version copied must not stay (`dev/edits/users.rs`).

use super::differential::{Differential, Reload};

const USE: &str = "import { f1, K, WIDE } from \"./lib\";
export const c = f1(K) + K;
export function g(): number { return K * 10; }
export function wide(): string { return `${WIDE}`; }
";
const MAIN: &str = "import { c, g, wide } from \"./use\";
function main() { console.log(c, g(), wide()); }
";

fn lib(k: &str) -> String {
    format!(
        "export const K = {k};
export const WIDE = K * 2;
export function f1(n: number): number {{ return n + 1; }}
"
    )
}

/// The program is the cold build's after each of these, one after the other.
#[test]
fn a_literal_that_becomes_a_call_leaves_no_copy() {
    for values in [
        &["5", "f1(1)", "f1(6)", "9", "f1(6)"][..],
        &["f1(1)", "5", "f1(1)", "f1(2)", "5"],
    ] {
        let first = lib(values[0]);
        let files = [("main.velt", MAIN), ("use.velt", USE), ("lib.velt", &first)];
        let mut d = Differential::start(&files).expect("the program builds");
        for v in &values[1..] {
            let out = d.reload(&[("lib.velt", &lib(v))]);
            assert!(matches!(out, Reload::Warm), "{values:?}, {v}: {out:?}");
        }
    }
}

/// What each constant of `KINDS` may be: literals, calls, other constants, computed ones.
const NUMBERS: &[&str] = &[
    "5",
    "9",
    "-3",
    "0.5",
    "f1(1)",
    "f1(6)",
    "(f1(2))",
    "f1(2) + 1",
    "BASE",
    "BASE + 1",
    "Size.M",
    "ON ? 1 : 2",
    "TEXT.length",
    "[4, 5][1]",
    "Math.max(BASE, 3)",
];
const TEXTS: &[&str] = &[
    "\"a\"",
    "\"\"",
    "\"dark\"",
    "`t${BASE}`",
    "\"a\" + \"b\"",
    "text(2)",
    "text(BASE)",
    "String(BASE)",
    "OTHER",
    "`${OTHER}-${text(1)}`",
];
const FLAGS: &[&str] = &["true", "false", "yes(1)", "yes(BASE)", "!OFF", "BASE > 3"];
const LISTS: &[&str] = &[
    "[1, 2]",
    "[BASE, 2, 3]",
    "list(2)",
    "[f1(1)]",
    "[...FEW, 1]",
];

/// The name in the template and what it may be.
const KINDS: &[(&str, &[&str])] = &[
    ("%BASE", &["5", "18", "f1(3)", "-1"]),
    ("%ON", FLAGS),
    ("%TEXT", TEXTS),
    ("%LIST", LISTS),
    ("%K", NUMBERS),
    ("%LOCAL", NUMBERS),
    ("%PAD", NUMBERS),
    ("%NAME", TEXTS),
    ("%WIDE", &["K * 2", "K", "f1(K)", "7", "K + LOCAL"]),
    (
        "%LINE",
        &[
            "`${K}/${TEXT}`",
            "TEXT",
            "\"line\"",
            "text(K)",
            "`${Theme.pad}`",
        ],
    ),
];

const LIB: &str = "export function f1(n: number): number { return n + 1; }
export function text(n: number): string { return \"n\" + n; }
export function yes(n: number): boolean { return n > 1; }
export function list(n: number): number[] { return [n, n + 1]; }
export enum Size { S = 1, M = 4 }
export const OTHER = \"other\";
export const OFF = false;
export const FEW: readonly number[] = [7, 8];
export const BASE: number = %BASE;
export const ON: boolean = %ON;
export const TEXT: string = %TEXT;
export const LIST: readonly number[] = %LIST;
export const K: number = %K;
const LOCAL: number = %LOCAL;
export class Theme {
  static readonly pad: number = %PAD;
  static readonly title: string = %NAME;
  draw(): number { return Theme.pad; }
}
export class Dark extends Theme {}
export const WIDE: number = %WIDE;
export const LINE: string = %LINE;
export function near(): number { return LOCAL + K; }
export { LOCAL as Shown };
";
const RE: &str = "export { K as Again, LINE, Shown } from \"./lib\";
export * from \"./lib\";
export * as all from \"./lib\";
";
const READERS: &str = "import { Again, Shown, LINE, all, WIDE, Dark } from \"./re\";
import * as lib from \"./lib\";
export const HELD = { k: Again, line: `<${LINE}>`, wide: WIDE + 1 };
export const TWICE = Shown * 2;
export function pick(n: number): string {
  switch (n) { case lib.K: return \"k\"; case Shown: return \"shown\"; default: return \"no\"; }
}
export function same(): string { return all.TEXT === \"dark\" ? \"dark\" : `not ${all.TEXT}`; }
export function sum(): number { let s = 0; for (const n of lib.LIST) s += n; return s + lib.LIST.length; }
export const read = () => `${Dark.pad} ${Dark.title.length} ${lib.ON ? \"on\" : \"off\"} ${HELD.k}`;
";
const SHOW: &str = "import { HELD, pick, read, same, sum, TWICE } from \"./readers\";
import { BASE, K, near, Theme } from \"./lib\";
function show(): string {
  const { k, line } = HELD;
  return [k, line, HELD.wide, TWICE, pick(5), pick(9), same(), sum(), read()].join(\" \");
}
function main() { console.log(show(), near(), new Theme().draw(), K / 4, BASE); }
";

fn filled(chosen: &[usize]) -> String {
    let mut text = LIB.to_string();
    for ((name, values), at) in KINDS.iter().zip(chosen) {
        text = text.replace(&format!("{name};"), &format!("{};", values[*at]));
    }
    text
}

/// Random edits of constants of every kind: read under another name, through a namespace, a class
/// that extends another, a template, a constant computed of them. Every version taken warm is the
/// cold build's (`Differential::reload`). `VELT_WARM_EDITS`: how many (30); `VELT_WARM_SEED`.
#[test]
fn constants_of_every_kind_edited_at_random() {
    let var = |n: &str| std::env::var(n).ok().and_then(|v| v.parse::<u64>().ok());
    let (edits, mut state) = (
        var("VELT_WARM_EDITS").unwrap_or(30),
        var("VELT_WARM_SEED").unwrap_or(7) * 2 + 1,
    );
    let mut random = move |below: usize| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 33) as usize % below
    };
    let mut chosen = vec![0; KINDS.len()];
    let first = filled(&chosen);
    let files = [
        ("main.velt", SHOW),
        ("lib.velt", &*first),
        ("re.velt", RE),
        ("readers.velt", READERS),
    ];
    let mut d = Differential::start(&files).expect("the program builds");
    let (mut warm, mut cold) = (0, vec![]);
    for _ in 0..edits {
        for _ in 0..1 + random(2) {
            let kind = random(KINDS.len());
            chosen[kind] = random(KINDS[kind].1.len());
        }
        let now = filled(&chosen);
        match d.reload(&[("lib.velt", &now)]) {
            Reload::Warm => warm += 1,
            Reload::Refused(why) => cold.push(why),
        }
    }
    eprintln!("{warm} warm, {} cold: {cold:?}", cold.len());
    assert!(warm * 2 > edits, "{warm} of {edits} warm: {cold:?}");
}
