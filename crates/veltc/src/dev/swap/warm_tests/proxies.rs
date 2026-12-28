//! Warm reloads of a program with a `Proxy`, by which any object may be a view of another or have
//! traps: what the kept check's bodies went by is asked again of the edited source (velt_sema
//! `source_answers`).

use super::{Differential, Reload};

/// Every step of `edits` from `first` gives the program of a fresh check (`Differential::reload`):
/// which were reloaded from the kept check.
fn warm(first: &str, edits: &[String]) -> Vec<bool> {
    let mut d = Differential::start(&[("main.velt", first)]).expect("the program builds");
    (edits.iter())
        .map(|e| matches!(d.reload(&[("main.velt", e.as_str())]), Reload::Warm))
        .collect()
}

/// The program's only `Proxy`, put in and taken away: with none, an object is only what its type says.
#[test]
fn an_edit_of_the_only_proxy_is_the_program_of_a_fresh_check() {
    let program = |body: &str| {
        format!(
            "class Box {{ n = 1; pages = 90; }}
function raise(b: Box): void {{ b.n += 1; }}
function made(): any {{ const b = new Box(); raise(b); {body} }}
function main(): void {{ const b = made(); raise(b as Box); console.log(b.n, b.pages); }}
"
        )
    };
    let none = program("return b;");
    let one = program("return new Proxy(b, {});");
    let two = program("return new Proxy(new Proxy(b, {}), {});");
    let steps = [
        one.clone(),
        two,
        one,
        none.clone(),
        program("raise(b); return b;"),
    ];
    assert_eq!(warm(&none, &steps), [false, true, true, false, true]);
}

/// A program with a `Proxy` whose handler is `handler`; `more` is code beside it.
fn trapped(handler: &str, more: &str) -> String {
    format!(
        "class Box {{ n = 1; }}
const listed: ProxyHandler<any> = {{ get(t: any, k: any): any {{ return k === \"n\" ? 40 : 0; }} }};
const used: any[] = [listed];
function read(b: any): number {{ return b.n; }}
function shown(): string {{ const p: any = new Proxy(new Box(), {handler}); {more} return `${{read(p)}}`; }}
function main(): void {{ console.log(shown(), read(new Box()), used.length); }}
"
    )
}

/// The first trap and the last one change what every read of an object may run; other edits of the
/// function that makes the proxy don't.
#[test]
fn an_edit_of_the_only_trap_is_the_program_of_a_fresh_check() {
    let none = trapped("{}", "");
    let some = trapped("listed", "");
    let text = trapped("listed", "console.log(\"more\");");
    let number = trapped("listed", "console.log(\"more\", 1 + 2);");
    let steps = [
        some.clone(),
        text,
        number,
        some,
        none.clone(),
        trapped("{}", "console.log(1);"),
    ];
    assert_eq!(warm(&none, &steps), [false, true, true, true, false, true]);
}

/// A parameter that a function only calls can't tell which function it was given.
#[test]
fn a_parameter_that_is_more_than_called_is_the_program_of_a_fresh_check() {
    let program = |body: &str| {
        format!(
            "type Cmp = (a: number, b: number) => number;
const by: {{ cmp: Cmp }} = {{ cmp: (a, b) => a - b }};
function pick(f: Cmp, g: Cmp, n: number): string {{ {body} }}
function other(n: number): number {{ return 1; }}
function main(): void {{ console.log(pick(by.cmp, by.cmp, 1), other(2)); }}
"
        )
    };
    let calls = program("return `${f(3, 1) + g(4, 1)}`;");
    let more = program("return `${f(3, 1) + g(4, 1)} more`;");
    let compares = program("return `${f === g} ${f(3, 1) + g(4, 1)}`;");
    // Nobody asked about `other`'s, which is no function.
    let reads = calls.replace("return 1;", "return n;");
    let steps = [more, reads, compares, calls.clone()];
    assert_eq!(warm(&calls, &steps), [true, true, false, false]);
}
