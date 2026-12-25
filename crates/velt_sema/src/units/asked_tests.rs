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
