//! Type aliases that mention each other several times, none of them recursive (#5605): every
//! mention resolved the alias's body again, with every mention in it, so ten levels took seconds
//! and twelve didn't end. An alias is now resolved once in the use around it.

use super::common::programs::load_src;
use super::{check_work, serial};

/// `n` aliases, each mentioning the one before several times, and a function that takes the last.
fn shapes(n: usize) -> Vec<(&'static str, String)> {
    let chain = |first: &str, body: &str, params: &str, arg: &str| {
        let mut out = format!("type L0{params} = {first};\n");
        for i in 1..n {
            let used = body.replace("L#", &format!("L{}", i - 1));
            out += &format!("type L{i}{params} = {used};\n");
        }
        out + &format!(
            "function f(x: L{}{arg}): void {{}}\nfunction main() {{}}\n",
            n - 1
        )
    };
    vec![
        (
            "objects",
            chain(
                "{ a: number; b: string }",
                "{ l: L#; r: L#[]; m: Map<string, L#> }",
                "",
                "",
            ),
        ),
        (
            "tuples and functions",
            chain(
                "{ a: number }",
                "{ r: [L#, L#[]]; f: (x: L#) => L# }",
                "",
                "",
            ),
        ),
        (
            "unions",
            chain(
                "{ k0: number }",
                "{ k: L# | null; o: L# | string } | { z: L# }",
                "",
                "",
            ),
        ),
        (
            "promises",
            chain(
                "{ a: number }",
                "{ p: Promise<L#>; f: () => Promise<L#>; g: L# }",
                "",
                "",
            ),
        ),
        (
            "generic",
            chain(
                "{ v: T }",
                "{ l: L#<T>; r: L#<T>[]; o: L#<T> | null }",
                "<T>",
                "<number>",
            ),
        ),
        (
            "with a recursive one",
            format!(
                "type J = string | J[] | {{ [key: string]: J }};\n{}",
                chain("{ j: J; k: J }", "{ l: L#; r: L#[]; j: J }", "", "")
            ),
        ),
    ]
}

#[test]
fn an_alias_is_resolved_once_in_the_use_around_it() {
    let _serial = serial();
    for shape in 0..shapes(1).len() {
        // The bodies resolved for 10, 20 and 40 aliases, those std's code uses left out.
        let bodies = [1, 10, 20, 40].map(|n| {
            let (name, src) = &shapes(n)[shape];
            let loaded = load_src(src);
            let start = check_work().alias_bodies;
            let (program, diags) = loaded.check();
            let c = check_work().alias_bodies - start;
            assert!(program.is_some(), "{name}: {}", loaded.render(&diags));
            c
        });
        let name = shapes(1)[shape].0;
        eprintln!("{name}: {bodies:?} bodies for 1, 10, 20 and 40 aliases");
        let more = |i: usize| bodies[i] - bodies[0];
        assert!(more(1) <= 10 * 8, "{name}: {bodies:?}");
        assert!(more(3) <= 3 * more(2), "{name}: {bodies:?}");
    }
}

/// A mistake in an alias is reported once per use of the alias around it, not once per path.
#[test]
fn a_mistake_in_an_alias_is_reported_once_per_use() {
    let _serial = serial();
    let mut src = "type L0 = { a: Nope };\n".to_string();
    for i in 1..30 {
        src += &format!(
            "type L{i} = {{ l: L{p}; r: L{p}[]; t: [L{p}, L{p}] }};\n",
            p = i - 1
        );
    }
    src += "function f(x: L29): void {}\nfunction main() {}\n";
    let loaded = load_src(&src);
    let (_, diags) = loaded.check();
    let text = loaded.render(&diags);
    let found = text.matches("cannot find type `Nope`").count();
    assert!((1..=2).contains(&found), "{found} times:\n{text}");
}
