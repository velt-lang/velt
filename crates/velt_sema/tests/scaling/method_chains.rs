//! Chains of method calls in a program with a `Proxy` (#7195). There a call may pass its object
//! as `this`, so the object is tried for its type before the call is checked; each link of
//! `s.add(1).add(2)` tried the links before it, and checked them once more: 20 links took 15 s.
//! A `concat` did the same in any program, to tell a string's from an array's (#7226).

use super::common::programs::load_src;
use super::{check_work, counted_work, serial, slopes_within};

const HEAD: &str = r#"class Sum {
  constructor(readonly n: number) {}
  add(m: number): Sum { return new Sum(this.n + m); }
  map(f: (s: Sum) => Sum): Sum { return f(this); }
  maybe(): Sum | undefined { return this; }
}
"#;

const PROXY: &str = r#"const seen = new Proxy({ a: 1 }, {
  get(target: any, key: string | symbol, _receiver: any): any { return target[key]; },
});
console.log(seen.a);
"#;

/// Compared after each length: a doubling per link fails at 16 links, before the 32 that would
/// take hours.
#[test]
fn a_link_of_a_chain_costs_the_same_however_long_it_is() {
    let sizes = [4, 8, 16, 32];
    let chains = [
        ("methods", "new Sum(0)", ".add(1)", ".n"),
        (
            "callbacks",
            "new Sum(0)",
            ".map((s) => s.add(1).add(2))",
            ".n",
        ),
        ("optional", "new Sum(0).maybe()", "?.add(1)?.maybe()", "?.n"),
        ("joined arrays", "[1]", ".concat([])", ".length"),
        ("joined texts", "\"a\"", ".concat(\"b\")", ".length"),
        ("joined numbers", "\"a\"", ".concat(\"b\", 1)", ".length"),
        (
            "joined any",
            "\"a\"",
            ".concat(\"b\").concat(1 as any)",
            ".length",
        ),
        ("mixed", "[1]", ".map((x) => x).concat([])", ".length"),
        ("arrays", "[1]", ".map((x) => x + 1)", "[0]"),
        ("texts", "\"a\"", ".replace(\"a\", \"b\")", ".length"),
        (
            "elements",
            "[[1]]",
            ".slice(0).map((x) => x)",
            "[0].slice(0)[0]",
        ),
    ];
    let _serial = serial();
    let programs = [
        ("", HEAD.to_string()),
        (" and a proxy", format!("{HEAD}{PROXY}")),
    ];
    for ((name, first, link, last), (with, head)) in
        (chains.iter()).flat_map(|c| programs.iter().map(move |p| (c, p)))
    {
        let mut checks: Vec<u64> = vec![];
        for (i, &n) in sizes.iter().enumerate() {
            let src = format!("{head}console.log({first}{}{last});\n", link.repeat(n));
            let [c] = counted_work(&load_src(&src), &|| [check_work().expr_checks]);
            eprintln!("{name}{with}, {n:>2} links: {c} expressions checked");
            checks.push(c);
            if i < 2 {
                continue;
            }
            if let Err(e) = slopes_within(&sizes[..=i], &checks, 1.1) {
                panic!("{name}{with}: {e}");
            }
        }
    }
}

/// With a spread among its arguments, or a callback that takes the array, a call asks whether its
/// member is a getter's. The calls in the object ask it once each, and are checked once more in
/// each trial around them: polynomial, where each link doubled the work.
#[test]
fn a_chain_of_calls_with_spreads_grows_polynomially() {
    let sizes = [4, 8, 16];
    let chains = [
        ("rest", "new Sum(0)", ".addAll(...[1])", ".n"),
        ("arrays", "[1]", ".concat(...[[2]])", ".length"),
        ("texts", "\"a\"", ".concat(...[\"b\"])", ".length"),
        (
            "whole array",
            "[1]",
            ".map((x, i, all) => x + all.length)",
            ".length",
        ),
    ];
    let head = HEAD.replace(
        "  maybe()",
        "  addAll(...ms: number[]): Sum { return this.add(ms.length); }\n  maybe()",
    );
    let _serial = serial();
    for (name, first, link, last) in chains {
        let mut checks: Vec<u64> = vec![];
        for (i, &n) in sizes.iter().enumerate() {
            let src = format!("{head}console.log({first}{}{last});\n", link.repeat(n));
            let [c] = counted_work(&load_src(&src), &|| [check_work().expr_checks]);
            eprintln!("{name}, {n:>2} links: {c} expressions checked");
            checks.push(c);
            if i < 2 {
                continue;
            }
            if let Err(e) = slopes_within(&sizes[..=i], &checks, 4.0) {
                panic!("{name}: {e}");
            }
        }
    }
}
