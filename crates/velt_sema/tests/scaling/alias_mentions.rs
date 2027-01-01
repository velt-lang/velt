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

/// Function types that name the one before three times: matching a parameter's type with an
/// argument's walked every mention, so fourteen levels took five seconds (#5657).
#[test]
fn a_match_looks_at_a_pair_of_types_once() {
    let _serial = serial();
    let steps = [1, 10, 20, 40].map(|n| {
        let mut src = "type L0 = { v: number };\n".to_string();
        for i in 1..n {
            src += &format!("type L{i} = (a: L{p}, b: L{p}) => L{p};\n", p = i - 1);
        }
        src += &format!(
            "const xs: L{l}[] = [];\nfunction f(x: L{l} | null): number {{\n  return x === null ? 1 : 2;\n}}\nfunction main() {{\n  console.log(xs.length, f(null));\n}}\n",
            l = n - 1
        );
        let loaded = load_src(&src);
        let start = check_work().match_steps;
        let (program, diags) = loaded.check();
        let c = check_work().match_steps - start;
        assert!(program.is_some(), "{}", loaded.render(&diags));
        c
    });
    eprintln!("functions: {steps:?} steps for 1, 10, 20 and 40 aliases");
    let more = |i: usize| steps[i].saturating_sub(steps[0]);
    assert!(more(3) <= 4 * more(2).max(500), "{steps:?}");
}

/// Every other walk over a type (its parameters, its spelling, what it holds): sixty levels
/// have 2^60 mentions, so this ends only where each type is looked at once. (At thirty a walk of
/// every mention still ended, after minutes.)
#[test]
fn sixty_levels_of_each_kind_of_type_are_checked() {
    let _serial = serial();
    for (first, body) in [
        ("[string, number]", "[L#, L#]"),
        ("string | number", "[L#, L#] | null"),
        ("number", "Map<string, [L#, L#]>"),
        ("{ v: number }", "() => Promise<[L#, L#]>"),
        (
            "{ xs: readonly number[] }",
            "(a: readonly L#[], b: L#) => L#",
        ),
    ] {
        let mut src = format!("type L0 = {first};\n");
        for i in 1..60 {
            let used = body.replace("L#", &format!("L{}", i - 1));
            src += &format!("type L{i} = {used};\n");
        }
        src += "function id<T>(x: T): T { return x; }
function f(x: L59 | null): number { return x === null ? 1 : 0; }
async function g(): Promise<L59 | null> { return null; }
function main() {
  const xs: L59[] = [];
  let u: L59 | undefined;
  const y = id(u);
  const h = (z: L59 | null) => f(z);
  console.log(xs.map((q) => id(q)).length, y === undefined, h(null));
  g().then((r) => console.log(r === null));
}
";
        let loaded = load_src(&src);
        let (program, diags) = loaded.check();
        assert!(program.is_some(), "{body}: {}", loaded.render(&diags));
    }
}

/// A value of such a type converted to `any`: the hooks it reaches (`replaced_holders::implicit`)
/// and whether it holds a type parameter's value (`fn_hiding::instances::holds_param`) are asked
/// once of each type in it, not once per way to it, twice as many with each level.
#[test]
fn sixty_levels_held_as_any_are_looked_at_once() {
    let _serial = serial();
    let mut src = "type L0 = [string, number];\n".to_string();
    for i in 1..60 {
        src += &format!("type L{i} = [L{p}, L{p}];\n", p = i - 1);
    }
    src += "function hold(x: L59 | null): any { return x; }
function box<T>(x: T): any { return x; }
function main() {
  const less = box(() => 5) as () => number;
  const more: (n: number) => number = less;
  console.log(hold(null) === null, more(1));
}
";
    let loaded = load_src(&src);
    let (program, diags) = loaded.check();
    assert!(program.is_some(), "{}", loaded.render(&diags));
}

/// The same where a class at the bottom has a method with a deferred type, which a value read by name
/// may run: the classes each type names, and how deep it nests (`type_level::by_name`), are asked
/// once of each type too. (28 levels: of 34 generic ones the program is refused.)
#[test]
fn levels_over_a_class_with_a_deferred_type_are_looked_at_once() {
    let _serial = serial();
    let levels = 28;
    let mut src = "type Item<T> = T extends (infer U)[] ? U : T;
class Cell<T> {
  constructor(readonly value: T) {}
  items(): number { const a: Item<T>[] = []; return a.length; }
}
type L0<T> = [Cell<T>, T];\n"
        .to_string();
    for i in 1..levels {
        src += &format!("type L{i}<T> = [L{p}<T>, L{p}<T>];\n", p = i - 1);
    }
    let last = levels - 1;
    src += &format!(
        "function hold<T>(x: L{last}<T> | null): any {{ return x; }}
function main() {{
  const c: any = new Cell<string[]>([\"x\"]);
  const of: L{last}<number> | null = null;
  console.log(hold(of) === null, hold<string>(null) === null, c.items());
}}
"
    );
    let loaded = load_src(&src);
    let (program, diags) = loaded.check();
    assert!(program.is_some(), "{}", loaded.render(&diags));
}
