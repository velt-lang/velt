//! Fields unset while a constructor of std's runs (#7329): `new Map(entries)` calls `this.set(…)`, which
//! may be a subclass's own, before the subclass has given its fields a value. As with a base class of the
//! program ([`super::ThisCall::escapes`]), the fields are marked, but only of classes that run such
//! a method of the program's: a class that extends `Map` and overrides nothing pays for no test.
//!
//! What std's constructor calls is read from its source, as its body isn't checked in every program. A
//! unit of std keeps the names instead (`Summaries::ctor_calls`): one from disk has no such source.

use rustc_hash::FxHashMap;
use velt_syntax::ast;

use super::{holds_no_value, std_def};
use crate::ctx::Ctx;
use crate::defs::AdtInfo;
use crate::hir::DefId;
use crate::units::Stage;

/// The own fields of the program's classes that a method of theirs may read while the constructor of the
/// class of std they extend runs.
pub(super) fn unset_fields(cx: &Ctx) -> Vec<(DefId, u32)> {
    let mut marked = vec![];
    for d in (0..cx.defs.len() as u32).map(DefId) {
        if std_def(cx, d) || cx.adt(d).is_none_or(|a| a.base.is_none()) {
            continue;
        }
        let (own, std) = chain(cx, d);
        let called: Vec<String> = std.iter().flat_map(|&s| called_by(cx, s)).collect();
        let overrides = |a: &AdtInfo| {
            let own = |name: &String| a.methods.get(name).is_some_and(|m| !m.is_static);
            called.iter().any(own)
        };
        if !own.iter().any(|&c| cx.adt(c).is_some_and(overrides)) {
            continue;
        }
        for c in own {
            let fields = cx
                .adt(c)
                .map_or(0..0, |a| a.own_fields_start..a.fields.len());
            marked
                .extend((fields.map(|f| (c, f as u32))).filter(|&(c, f)| holds_no_value(cx, c, f)));
        }
    }
    marked
}

/// The program's classes from `d` up, and std's above them.
fn chain(cx: &Ctx, d: DefId) -> (Vec<DefId>, Vec<DefId>) {
    let (mut own, mut std) = (vec![], vec![]);
    let mut next = Some(d);
    // (A class that extends itself is reported elsewhere.)
    while let Some(c) = next.filter(|c| !own.contains(c) && !std.contains(c)) {
        match std_def(cx, c) {
            true => std.push(c),
            false => own.push(c),
        }
        let base = cx.adt(c).and_then(|a| a.base);
        next = base.and_then(|b| cx.class_of(b)).map(|(b, _)| b);
    }
    (own, std)
}

/// The methods the constructor of std's class `d` calls on `this`.
fn called_by(cx: &Ctx, d: DefId) -> Vec<String> {
    match cx.units_stage {
        Stage::App => cx.unit_sums.ctor_calls.get(&d).cloned().unwrap_or_default(),
        _ => called_on_this(cx, d),
    }
}

/// [`crate::units::Summaries::ctor_calls`] of std's finished stage.
pub(crate) fn ctor_calls(cx: &Ctx) -> FxHashMap<DefId, Vec<String>> {
    // A unit made over std's finished one has std's as they were noted: their sources are left out.
    let kept = cx.unit_sums.ctor_calls.clone();
    let classes = (cx.unit_base..cx.info.len() as u32).map(DefId);
    let calls = classes.map(|d| (d, called_on_this(cx, d)));
    (kept.into_iter())
        .chain(calls.filter(|(_, names)| !names.is_empty()))
        .collect()
}

/// The methods the constructor of `d` calls on `this`, as its source has them, but for `private` ones, which
/// no subclass overrides.
fn called_on_this(cx: &Ctx, d: DefId) -> Vec<String> {
    struct Calls<'a>(Vec<&'a str>);
    impl<'a> velt_syntax::visit::Visit<'a> for Calls<'a> {
        fn expr(&mut self, e: &'a ast::Expr) {
            if let ast::ExprKind::Call { callee, .. } = &e.kind {
                if let ast::ExprKind::Member { object, prop, .. } = &callee.kind {
                    if matches!(object.kind, ast::ExprKind::This) {
                        self.0.push(&prop.name);
                    }
                }
            }
        }
    }
    let mut calls = Calls(vec![]);
    let Some(a) = cx.adt(d) else { return vec![] };
    if let Some(ctor) = a.decl.get().and_then(|t| t.constructor.as_ref()) {
        velt_syntax::visit::walk_fn(ctor, &mut calls);
    }
    let overridable = |n: &str| {
        let m = a.methods.get(n).filter(|m| !m.is_static);
        m.is_some_and(|m| !cx.fn_info(m.def).is_private)
    };
    let mut names: Vec<String> = calls.0.into_iter().map(str::to_string).collect();
    names.retain(|n| overridable(n));
    names.dedup();
    names
}
