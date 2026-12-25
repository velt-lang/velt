//! What a round of a check reads again (#7066): the passes that ask what the program converts to and
//! from `any` read each body once until it is written, and a freezable type is compared with the
//! object types of its fields' names, not with all of them.

use super::common::programs::load_src;
use super::{assert_linear_counted, check_work, counted_work, serial};

/// `n` functions that take values out of an `any`, generic ones among them, whose instantiations
/// the passes follow.
fn conversions(n: usize) -> String {
    let one = |i: usize| {
        format!(
            "interface P{i} {{ p{i}: number; run{i}?: () => number }}\n\
             function read{i}<T>(x: any, y: T): T {{ const v = x as {{ at: T }}; return v.at ?? y; }}\n\
             function part{i}(x: any): number {{ const p = x as P{i}; return p.p{i}; }}\n"
        )
    };
    let calls = |i: usize| {
        format!("sum += read{i}<number>({{ at: {i} }}, 1) + part{i}({{ p{i}: {i} }});\n")
    };
    let all: String = (0..n).map(one).collect();
    let used: String = (0..n).map(calls).collect();
    format!("{all}let sum = 0;\n{used}console.log(sum);\n")
}

#[test]
fn a_body_is_read_once_until_it_is_written() {
    let scans = || [check_work().body_scans];
    let _serial = serial();
    let (few, many) = (50, 150);
    let work = |n| counted_work(&load_src(&conversions(n)), &scans)[0];
    let per_function = (work(many) - work(few)) as f64 / (2 * (many - few)) as f64;
    eprintln!("a function's body is read {per_function:.2} times");
    // Not at all would pass as well.
    assert!(per_function >= 1.0, "no body is read");
    assert!(
        per_function <= READS,
        "a function's body is read {per_function:.2} times"
    );
}

/// How often a body is read in [`conversions`]: passes write it between the questions.
const READS: f64 = 100.0;

/// `n` object types with fields of their own, all seen as `any` in a program that makes a proxy and
/// freezes `n` values: each may be any of them.
fn frozen(n: usize) -> String {
    let one = |i: usize| {
        format!(
            "interface F{i} {{ id: number; f{i}: number }}\n\
             const f{i}: F{i} = {{ id: {i}, f{i}: 0 }};\n\
             show(f{i});\nObject.freeze(f{i});\nseen += Object.isFrozen(f{i}) ? 1 : 0;\n"
        )
    };
    let all: String = (0..n).map(one).collect();
    format!(
        "function show(x: any): void {{ x.id = 2; }}\nlet seen = 0;\n\
         const p = new Proxy({{ id: 1 }}, {{ get: (t, k) => Reflect.get(t, k) }});\nshow(p);\n\
         {all}console.log(seen);\n"
    )
}

#[test]
fn frozen_types_are_not_compared_with_every_type() {
    let pairs = || [check_work().frozen_pairs];
    let load = |n| load_src(&frozen(n));
    assert_linear_counted(&[20, 60], load, ["pairs"], pairs, 1.5);
}

/// Two types of `n` levels, each holding the next one twice, with a function written without
/// `throws` at the bottom: they differ in what it throws, and at last in a field of the first level.
/// A copy to one is compared with a write to the other.
fn spelled_twice(n: usize) -> String {
    let spelled = |p: &str, last: &str| {
        let level = |i: usize| match (i, i + 1 == n) {
            (_, true) => format!("type {p}{i} = {{ run: (x: number) => number }};\n"),
            (0, _) => format!("type {p}0 = {{ a: {p}1; b: {p}1; z: {last} }};\n"),
            _ => format!("type {p}{i} = {{ a: {p}{0}; b: {p}{0} }};\n", i + 1),
        };
        (0..n).map(level).collect::<String>()
    };
    format!(
        "{}{}function put(x: A0 & {{ extra: number }}): number {{ const y: A0 = x; return y.z; }}\n\
         function write(x: B0, y: B1): void {{ x.a = y; }}\n\
         console.log(typeof put, typeof write);\n",
        spelled("A", "number"),
        spelled("B", "string")
    )
}

#[test]
fn types_spelled_twice_are_compared_once_per_part() {
    let pairs = || [check_work().alike_pairs];
    let load = |n| load_src(&spelled_twice(n));
    assert_linear_counted(&[6, 14], load, ["pairs"], pairs, 1.5);
    let _serial = serial();
    assert!(
        counted_work(&load(14), &pairs)[0] >= 14,
        "no part is compared"
    );
}
