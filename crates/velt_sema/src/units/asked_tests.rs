//! What std's unit keeps of the questions its bodies asked.

use std::collections::BTreeMap;

use super::Question;
use crate::ctx::Ctx;
use crate::units::codec::defs_tests::{check_by_units, inspect_once};
use crate::units::codec::hook::Hook;

/// The names of the functions of std's unit that asked each kind of question, with those the unit
/// lets a check do without (`std_known`), and its generated functions.
struct Found {
    asked: BTreeMap<String, Vec<String>>,
    generated: usize,
    generated_left_out: Vec<String>,
    /// The functions that convert an `any` to a function type (`body::expr::dynamic_fn_views`).
    any_as_fn: Vec<String>,
}

fn found(cx: &Ctx) -> Found {
    let name = |d| cx.try_fn(d).map_or("?".into(), |f| f.name.clone());
    let mut asked: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (d, qs) in &cx.unit_sums.asked {
        for q in qs {
            let what = match q {
                Question::Subclasses(c) => {
                    format!("Subclasses {}", cx.adt(*c).map_or("?", |a| &a.name))
                }
                Question::Implementers(i) => {
                    format!("Implementers {}", cx.iface(*i).map_or("?", |i| &i.name))
                }
                q => format!("{q:?}"),
            };
            asked.entry(what).or_default().push(name(*d));
        }
    }
    asked.values_mut().for_each(|v| v.sort());
    let generated: Vec<_> = (0..cx.info.len() as u32)
        .map(crate::hir::DefId)
        .filter(|d| cx.generator_of(*d).is_some())
        .collect();
    let out = generated
        .iter()
        .filter(|d| cx.unit_sums.known.may_leave_out(**d));
    Found {
        asked,
        generated: generated.len(),
        generated_left_out: out.map(|d| name(*d)).collect(),
        any_as_fn: (0..cx.info.len() as u32)
            .map(|i| name(crate::hir::DefId(i)))
            .filter(|n| n.starts_with("<any as "))
            .collect(),
    }
}

/// Every body that asks a question is noted with it, whoever asked first: std's bodies that ask
/// whether a value may be a proxy, and those that ask what extends a class. And a check never does
/// without a generated function, whose generator reports the types it can't handle.
#[test]
fn std_s_unit_notes_what_its_bodies_asked_of_the_program() {
    let (inspect, got) = inspect_once(found);
    let (program, diags) = check_by_units(
        "console.log(JSON.stringify([1]));\n",
        Hook {
            inspect: Some(inspect),
            program_facts: false,
        },
    );
    assert!(program.is_some(), "{diags:?}");
    let got = got.lock().unwrap().take().expect("std's unit was shown");
    let shown: Vec<String> = (got.asked.iter())
        .map(|(q, fns)| format!("{q}: {} {:?}", fns.len(), &fns[..fns.len().min(12)]))
        .collect();
    eprintln!("{}", shown.join("\n"));
    let errors = got.asked.get("Subclasses Error").map_or(0, Vec::len);
    assert!(errors > 0, "{}", shown.join("\n"));
    assert!(got.generated > 0, "{} generated functions", got.generated);
    assert!(
        got.generated_left_out.is_empty(),
        "{:?}",
        got.generated_left_out
    );
    // Such a function knows the program's function types, those its values are widened to: made in
    // std's own check it would know none of them, and be the program's for the same type.
    assert!(got.any_as_fn.is_empty(), "{:?}", got.any_as_fn);
}

/// The code of each of std's functions, by name and place, without the numbers of types and
/// definitions, and whether its body asked the program something.
fn code(cx: &Ctx) -> Vec<(String, String, bool)> {
    let plain = |text: String| {
        let mut out = String::with_capacity(text.len());
        let mut rest = text.as_str();
        while let Some(at) = ["TyId(", "DefId("]
            .iter()
            .filter_map(|w| Some(rest.find(w)? + w.len()))
            .min()
        {
            out.push_str(&rest[..at]);
            rest = rest[at..].trim_start_matches(|c: char| c.is_ascii_digit());
        }
        out + rest
    };
    (0..cx.info.len() as u32)
        .map(crate::hir::DefId)
        .filter_map(|d| {
            let f = cx.try_fn(d)?;
            let name = format!("{} {}..{}", f.name, f.span.lo, f.span.hi);
            let shown = (&f.throws, &f.throw_srcs, &cx.defs[d.0 as usize]);
            Some((
                name,
                plain(format!("{shown:?}")),
                cx.unit_sums.asked.contains_key(&d),
            ))
        })
        .collect()
}

/// Loads most of std.
const MUCH_OF_STD: &str = r#"import type { Cookie } from "velt/net/http";
import { readFileSync } from "velt/fs";
import { ArgParser } from "velt/cli";
import { join } from "velt/path";
const made: any = new Proxy({ a: 1 }, {});
const args = new ArgParser("a");
const c = { name: "a", value: "b" } as Cookie;
console.log(made.a, Symbol.for("x").description, structuredClone([1]), new URL("http://a/").href);
console.log(readFileSync(join("a", "b")).length, c.name, new Date(0).getTime(), typeof args);
fetch("a").then((r) => console.log(r.status));
"#;

/// Std's unit is one for every program: checked as for a program that calls a generator's `throw`
/// and `Object.create(null)`, reads a `constructor`, defines accessors, keeps the `void` members of
/// its unions, freezes, hides and adds properties and may have a proxy anywhere, only the bodies that asked for one of these come out otherwise, and a
/// program with one has those checked again.
#[test]
fn what_a_program_does_changes_only_the_bodies_that_asked() {
    let unit = |program_facts: bool| {
        let (inspect, got) = inspect_once(code);
        let hook = Hook {
            inspect: Some(inspect),
            program_facts,
        };
        let (program, diags) = check_by_units(MUCH_OF_STD, hook);
        assert!(program.is_some(), "{diags:?}");
        let got = got.lock().unwrap().take();
        got.expect("std's unit was shown")
    };
    let (none, all) = (unit(false), unit(true));
    let all: BTreeMap<_, _> = all.into_iter().map(|(n, code, _)| (n, code)).collect();
    let other = |(n, code, _): &&(String, String, bool)| all.get(n) != Some(code);
    let (asked, not): (Vec<_>, Vec<_>) = none.iter().filter(other).partition(|f| f.2);
    assert!(
        asked.len() >= 3,
        "{} bodies come out otherwise",
        asked.len()
    );
    assert!(none.len() > 5000, "{} functions", none.len());
    let not: Vec<_> = not.iter().map(|f| &f.0).collect();
    assert!(not.is_empty(), "no question noted: {not:?}");
}

/// The hook is one for the process, and the tests run beside each other: a check of a whole
/// program doesn't ask it.
#[test]
fn a_check_of_a_whole_program_is_the_same_beside_an_installed_hook() {
    use crate::hir::Def;
    use crate::script_locals::sema_tests::programs;
    let bodies = || -> Vec<String> {
        let p = programs::ok_src("const v: any = { a: 1 };\nconsole.log(v + \"\", `${v}`);\n");
        let checked = |d: &Def| match d {
            Def::Fn(f) if !f.body.block.stmts.is_empty() => Some(f.name.clone()),
            _ => None,
        };
        p.defs.iter().filter_map(checked).collect()
    };
    let hook = Hook {
        inspect: None,
        program_facts: true,
    };
    let beside = crate::units::codec::hook::with(hook, bodies);
    assert!(beside.len() > 100, "{} bodies", beside.len());
    assert_eq!(beside, bodies());
}

/// Whether a check by units was refused is asked after it. One that was told to stop
/// (`velt_common::give_up`) once it was refused leaves the answer behind: the next check isn't refused
/// for it, and made again whole.
#[test]
fn a_refusal_nobody_asked_for_is_not_the_next_checks() {
    crate::units::refuse_stubs("as a check says before it is stopped");
    let hook = Hook {
        inspect: None,
        program_facts: false,
    };
    let (program, said) = check_by_units("console.log(1);\n", hook);
    assert!(program.is_some(), "{said:?}");
    assert!(!crate::take_stubs_refused());
}
