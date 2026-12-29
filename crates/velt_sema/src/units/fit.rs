//! Does a unit with the program's packages in it fit the program? Its bodies were checked before
//! there was a program, with the answers that held then: no value is a proxy, no type is frozen, a
//! function type written without `throws` throws nothing. A program that changes one is checked again over std's unit alone,
//! its packages with it (`at::check_again`), so that no answer is used that isn't the program's.
//!
//! Std's bodies are asked again one by one instead (`units::glue`, `units::raised`,
//! `units::std_calls`), and the packages' with them for the methods a program implements; for the
//! rest packages take this coarse rule until they are too (#7066 part B).

use super::Stage;
use crate::body::lazy_std::Assumed;
use crate::ctx::Ctx;
use crate::hir::DefId;

/// What of the program (or, in the unit's own stage, of the packages) the unit's bodies don't
/// know, the first there is, after the rounds that ended in `cx` with `assumed`.
pub(crate) fn unknown_to_packages(cx: &Ctx, assumed: &Assumed) -> Option<&'static str> {
    // Of the packages alone, also over std's finished unit.
    let no_program = cx.units_stage != Stage::App || cx.makes_unit();
    if super::at::trial() {
        say_where(cx, assumed, no_program);
    }
    // What the rounds found that bodies are checked otherwise for: the next stage and the program
    // that takes the unit from disk begin without it.
    let found = assumed
        .changes_bodies()
        .or_else(|| cx.fn_sites.seeds.changes_bodies())
        .or_else(|| (!cx.union_views.assumed.is_empty()).then_some("sees unions as others"));
    // The calls of `gpuCode` are numbered in the whole program, and its functions checked together.
    let found = found
        .or_else(|| (no_program && cx.gpu.used()).then_some("has functions for the graphics card"));
    // Their types are found when the program's bodies are checked, which starts over with them: in a
    // finished unit such a field has none.
    let found = found.or_else(|| {
        let open = no_program && crate::field_inference::any_pending(cx);
        open.then_some("has fields without a written type")
    });
    let found = found.or_else(|| {
        (no_program && cx.added_keys.writes()).then_some("gives an object a key its type lacks")
    });
    // Which keys a type lacks its objects have is told by the program's own code.
    let found = found.or_else(|| {
        (no_program && cx.kept_lists.spreads()).then_some("spreads an object into an element")
    });
    let found = found.or_else(|| {
        (no_program && cx.whole.hides()).then_some("copies an object whose type hides keys")
    });
    if found.is_some() || no_program {
        return found;
    }
    if cx.loads_adt("Proxy") {
        return Some("makes proxies");
    }
    // What a subclass changes for its base's code: the method, setter or default that runs, the
    // text and JSON of an object, `this` of a static method, what a member read through `any`
    // throws. Some of it is asked again for the program (`units::std_calls`, `units::asked`), not
    // yet all.
    let extends = (cx.unit_base as usize..cx.info.len())
        .filter_map(|i| crate::collect::base_class(cx, DefId(i as u32)))
        .filter_map(|b| cx.adt(b))
        .any(|a| cx.in_first_unit(a.module) && !cx.modules[a.module].is_std);
    if extends {
        return Some("extends a package's class");
    }
    // What its method does is not known where a package calls it: a borrow is held over the call, a
    // lock is taken around it.
    if implements_what_packages_call(cx) {
        return Some("implements an interface a package calls through");
    }
    // An object type and what extends it share a layout, which is found as they are declared
    // (`collect::extended_layouts`), and with the base in the unit the extension is not even one
    // of the object types (`Ctx::field_only`): the program's interfaces tell.
    let of_package = |d: DefId| {
        let module = cx.iface(d).map(|i| i.module);
        cx.field_only.contains_key(&d) && module.is_some_and(|m| !cx.modules[m].is_std)
    };
    let extends = (cx.unit_base as usize..cx.info.len())
        .filter_map(|i| cx.iface(DefId(i as u32)))
        .any(|i| (i.parents.iter()).any(|p| p.iface.0 < cx.unit_base && of_package(p.iface)));
    extends.then_some("extends a package's object type")
}

/// Does the program implement an interface, a package's or std's, whose methods or fields the code of
/// a package in the unit calls or reads through it?
fn implements_what_packages_call(cx: &Ctx) -> bool {
    let mut added = cx.impls.iter().skip(cx.unit_sums.impls as usize).peekable();
    if added.peek().is_none() {
        return false;
    }
    let of_package = |d: &DefId| {
        let module = cx.try_fn(*d).map(|f| f.module);
        module.is_some_and(|m| !cx.modules[m].is_std)
    };
    let callers = &cx.unit_sums.calls.get().callers;
    added.any(|i| {
        let by = callers.get(&i.iface).into_iter().flatten();
        cx.has_impl(i) && by.into_iter().any(of_package)
    })
}

/// TRIAL: every reason, with the modules it is of.
fn say_where(cx: &Ctx, assumed: &Assumed, no_program: bool) {
    use super::at::units_say;
    let module = |s: &velt_common::Span| {
        let m = cx.modules.iter().find(|m| m.file == s.file);
        m.map_or("?".to_string(), |m| m.path.clone())
    };
    let stage = if no_program { "unit" } else { "program" };
    let say = |what: &str, at: Vec<String>| {
        let mut by: std::collections::BTreeMap<String, usize> = Default::default();
        at.into_iter().for_each(|m| *by.entry(m).or_default() += 1);
        by.retain(|m, _| !m.starts_with("std/"));
        if !by.is_empty() {
            units_say(format_args!("TRIAL {stage} where, {what}: {} modules {by:?}", by.len()));
        }
    };
    let spans = |v: &[velt_common::Span]| v.iter().map(module).collect::<Vec<_>>();
    say("record views", spans(&assumed.record_views));
    say("record copies written", spans(&assumed.record_lost));
    say("literals left out", spans(&assumed.left_out.places().collect::<Vec<_>>()));
    say("kept literals", spans(&assumed.kept_literals.places().collect::<Vec<_>>()));
    say("fields without type", spans(&crate::field_inference::pending_at(cx)));
    for (what, names) in [
        ("frozen", &assumed.frozen),
        ("made interfaces", &assumed.made_ifaces),
        ("static tables", &assumed.static_tables),
        ("literal unions", &assumed.literal_unions),
        ("view tests", &assumed.view_tests),
        ("deleted", &assumed.deleted),
        ("classes added to", &assumed.added_classes),
    ] {
        if !names.is_empty() {
            units_say(format_args!("TRIAL {stage} names, {what}: {} {:?}", names.len(), &names[..names.len().min(12)]));
        }
    }
    super::at::say_all(stage, &[
        (!cx.union_views.assumed.is_empty(), "sees unions as others"),
        (cx.gpu.used(), "gpu"),
        (crate::field_inference::any_pending(cx), "pending fields"),
        (cx.added_keys.writes(), "added keys"),
        (cx.kept_lists.spreads(), "kept lists spread"),
        (cx.whole.hides(), "hides keys"),
        (cx.loads_adt("Proxy"), "loads Proxy"),
        (!no_program && implements_what_packages_call(cx), "implements what packages call"),
    ]);
    if no_program {
        return;
    }
    let bases: Vec<String> = (cx.unit_base as usize..cx.info.len())
        .filter_map(|i| crate::collect::base_class(cx, DefId(i as u32)))
        .filter_map(|b| cx.adt(b))
        .map(|a| cx.modules[a.module].path.clone())
        .collect();
    say("class extended of", bases);
}
