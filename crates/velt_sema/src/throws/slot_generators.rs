//! Generators that share a vtable slot. Calling a generator throws nothing: what its body
//! throws is the `E` of the value it returns (`Generator<T, E>`), so generators are no members
//! of the dispatch groups (`groups`). But `next()`'s result is laid out by `E`, and a call
//! through the base class reads it as the base method's type has it, so an override's `E` has
//! to be the same (#5935).

use velt_common::Diagnostic;

use super::groups::Groups;
use super::infer::member_final;
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId};

/// Reports each override of a slot whose generator throws other errors than the method it
/// overrides gives. `solved` writes the solved error-set variables into an error type.
pub(super) fn check(
    cx: &mut Ctx,
    groups: &Groups,
    solved: impl Fn(&mut Ctx, Option<TyId>) -> Option<TyId>,
) {
    for &(base, over) in &groups.overrides {
        let generator = |d: DefId| cx.try_fn(d).is_some_and(|f| f.is_generator);
        if !generator(base) && !generator(over) {
            continue;
        }
        // Refused for its signature already (`collect::classes`).
        let at = cx.fn_info(over).name_span;
        let refused =
            |d: &Diagnostic| d.is_error() && d.labels.first().is_some_and(|l| l.span == at);
        if cx.diags.iter().any(refused) {
            continue;
        }
        let (Some(b), Some(o)) = (value_errors(cx, base), value_errors(cx, over)) else {
            continue;
        };
        let b = b.and_then(|t| in_class_of(cx, over, base, t));
        let (b, o) = (solved(cx, b), solved(cx, o));
        if b != o {
            report(cx, (base, b), (over, o));
        }
    }
}

/// What the values of the generator or iterator method `d` returns throw (`Some(None)`:
/// nothing); `None` when it returns neither.
fn value_errors(cx: &mut Ctx, d: DefId) -> Option<Option<TyId>> {
    let f = cx.fn_info(d);
    let (generator, ret) = (f.is_generator, f.ret);
    if generator {
        return Some(member_final(cx, d));
    }
    let (_, args, _) = cx.generator_result_kind(ret)?;
    let e = args.get(1).copied();
    Some(cx.canon_error(e))
}

/// Error type `t` of method `base`, which may mention its class's type parameters, as the class
/// of its override `over` has it.
fn in_class_of(cx: &mut Ctx, over: DefId, base: DefId, t: TyId) -> Option<TyId> {
    if !cx.mentions_params(t) {
        return Some(t);
    }
    let (of, owner) = (cx.fn_info(over).owner?, cx.fn_info(base).owner?);
    let mut cur = cx.adt(of)?.base;
    while let Some((d, args)) = cur.and_then(|c| cx.class_of(c)) {
        if d == owner {
            let t = cx.subst(t, &args);
            return cx.canon_error(Some(t));
        }
        cur = cur.and_then(|c| cx.base_of(c));
    }
    Some(t)
}

fn report(cx: &mut Ctx, (base, b): (DefId, Option<TyId>), (over, o): (DefId, Option<TyId>)) {
    let name = |cx: &Ctx, d: DefId| {
        let n = &cx.fn_info(d).name;
        n.rsplit("::").next().unwrap_or(n).to_string()
    };
    let throws = |cx: &mut Ctx, e: Option<TyId>| match e {
        Some(e) => format!("throws `{}`", cx.display(e)),
        None => "throws nothing".to_string(),
    };
    let (bn, on) = (name(cx, base), name(cx, over));
    let (bt, ot) = (throws(cx, b), throws(cx, o));
    let never = cx.ty.never;
    let both = cx.join_errors(b, o).unwrap_or(never);
    let ret = cx.fn_info(over).ret;
    let want = cx.with_generator_error(ret, both);
    let want = cx.display(want);
    let (at, base_at) = (cx.fn_info(over).name_span, cx.fn_info(base).name_span);
    cx.error(
        Diagnostic::error(
            format!("the generator of `{on}` {ot}, but that of `{bn}`, which it overrides, {bt}"),
            at,
        )
        .with_label(base_at, "the overridden method")
        .with_note(format!(
            "TypeScript allows this; Velt doesn't yet because the error type is part of a generator's type, and a call through the base class reads the result of either method: write the same one in both results, `{want}`"
        )),
    );
}
