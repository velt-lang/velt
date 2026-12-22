//! Functions that each return an object literal with an accessor whose methods call the next
//! function (#5545). Such a literal tries each member for its type before checking it, and the
//! try needs the next function's body (what it throws). Undoing the try unchecked that body too,
//! so every function checked the rest of the chain twice: 14 links took over 12 s. The bodies a
//! try had checked stay checked, so each function's body is checked once.

use super::common::programs::load_src;
use super::{check_work, serial};

/// `n` functions, each literal naming the next function (the last one the first): calls in
/// methods written `any`, an arrow property, a method given a callback, and a generic method of
/// an interface the first literal is cast to.
fn shapes(n: usize) -> [(&'static str, String); 4] {
    let chain = |unit: &dyn Fn(usize, usize) -> String, end: &str| {
        let units: String = (0..n).map(|i| unit(i, (i + 1) % n)).collect();
        format!("{units}function main() {{\n  const a = mk0();\n  {end}\n}}\n")
    };
    let literal = |i: usize, members: &str| {
        format!(
            "function mk{i}(): any {{\n  return {{ get v() {{ return {i}; }}, {members} }};\n}}\n"
        )
    };
    let read = "console.log(a.next().next().v);";
    [
        (
            "method",
            chain(
                &|i, j| literal(i, &format!("next(): any {{ return mk{j}(); }}")),
                read,
            ),
        ),
        (
            "arrow",
            chain(&|i, j| literal(i, &format!("next: () => mk{j}()")), read),
        ),
        (
            "callback",
            chain(
                &|i, j| {
                    let next = format!("next(): any {{ return mk{j}(); }}");
                    literal(
                        i,
                        &format!("{next}, m(f: any): any {{ return f(mk{j}()); }}"),
                    )
                },
                "console.log(a.next().v, a.m((x: any) => x.v));",
            ),
        ),
        (
            "interface",
            chain(
                &|i, j| {
                    let next = format!("next(): any {{ return mk{j}(); }}");
                    let made = literal(
                        i,
                        &format!("{next}, m(f: any): any {{ return f(mk{j}()); }}"),
                    );
                    format!(
                        "interface I{i} {{\n  readonly v: number;\n  next(): I{j};\n  \
                         m(f: (x: I{j}) => number): number;\n}}\n{made}"
                    )
                },
                "const b = a as I0;\n  console.log(b.next().next().v, b.m((x) => x.v));",
            ),
        ),
    ]
}

/// The expressions checked per function stay the same from one length to the next: a doubling
/// per function fails at the first step instead of running for minutes.
#[test]
fn chains_of_literals_with_accessors_are_checked_once() {
    let sizes = [3, 6, 12, 24];
    let _serial = serial();
    for shape in 0..shapes(1).len() {
        let mut checks: Vec<u64> = vec![];
        for (i, &n) in sizes.iter().enumerate() {
            let (name, src) = &shapes(n)[shape];
            let loaded = load_src(src);
            let start = check_work().expr_checks;
            let (program, diags) = loaded.check();
            checks.push(check_work().expr_checks - start);
            assert!(program.is_some(), "{name}: {}", loaded.render(&diags));
            eprintln!(
                "{name}, {n:>2} functions: {} expressions checked",
                checks[i]
            );
            if i < 2 {
                continue;
            }
            let slope =
                |b: usize| (checks[b] - checks[b - 1]) as f64 / (sizes[b] - sizes[b - 1]) as f64;
            let (before, now) = (slope(i - 1), slope(i));
            assert!(
                now <= 1.2 * before,
                "{name}: expressions checked per function grew from {before:.0} to {now:.0} at \
                 {n} functions"
            );
        }
    }
}

/// `n` functions that each return a literal with an accessor and `n` interfaces, each cast to
/// once: with member names of their own (`own`), or all with the same ones, so that any of the
/// literals may be any of the interfaces.
fn casts(n: usize, own: bool) -> String {
    let unit = |i: usize| {
        let k = if own { i.to_string() } else { String::new() };
        let callback = match own {
            true => format!("  m{k}<R>(f: (x: number) => R): R;\n"),
            false => String::new(),
        };
        format!(
            "interface I{i} {{\n  readonly v{k}: number;\n  name{k}: string;\n  \
             add{k}(x: number): number;\n{callback}}}\n\
             function mk{i}(): any {{\n  const name: any = \"n{i}\";\n  \
             return {{ get v{k}() {{ return name; }}, name{k}: name, \
             add{k}(x: any): any {{ return x + {i}; }}, m{k}(f: any): any {{ return f({i}); }} }};\n}}\n"
        )
    };
    let uses = |i: usize| {
        let k = if own { i.to_string() } else { String::new() };
        format!("  t += (mk{i}() as I{i}).add{k}(1);\n")
    };
    let units: String = (0..n).map(unit).collect();
    let uses: String = (0..n).map(uses).collect();
    format!("{units}function main() {{\n  let t = 0;\n{uses}  console.log(t);\n}}\n")
}

/// The functions that make a literal the interfaces it may be cast to: none for an interface
/// whose members it lacks, and interfaces whose members have the same types share them, so
/// there are some for each literal, not for each pair.
#[test]
fn literals_cast_to_many_interfaces_get_functions_once() {
    let _serial = serial();
    for own in [true, false] {
        let made = |n: usize| {
            let loaded = load_src(&casts(n, own));
            let start = check_work().literal_slots;
            let (program, diags) = loaded.check();
            assert!(program.is_some(), "{}", loaded.render(&diags));
            let made = check_work().literal_slots - start;
            eprintln!("{n} literals, {n} interfaces, own names {own}: {made} functions made");
            made
        };
        let few = made(20);
        assert!(few > 0, "a literal becomes an interface through functions");
        assert_eq!(made(160), 8 * few, "own names {own}");
    }
}
