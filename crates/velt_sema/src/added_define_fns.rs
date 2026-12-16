//! `Object.defineProperty` of a dynamic value that may hold a function (sigx's
//! `Object.defineProperty(result as object, "dispose", { value })` in a generic `attach<R>`,
//! instantiated with a function result): std's table of added properties (`addedDefine`,
//! `body::expr::added_props`) keys its entries by objects, so a function there would stop the
//! program at run time. Such a call is refused at compile time, as one on any dynamic value was
//! before the table: at each instantiation that makes the value a function, and for a value
//! already dynamic wherever the program could make a function dynamic by any route: a function,
//! or a value of a class or interface type with methods or accessors (whose results a call or
//! read through `any` gives), held as a dynamic value itself, in a field or an element of one,
//! or as a descriptor's `value`. That is main's refusal of every such call for those programs;
//! the rest keep std's table.

use rustc_hash::FxHashSet;
use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};
use crate::object_copies::holds_by;

/// Refuses each `Object.defineProperty` of a dynamic value that may be a function (module docs).
pub(crate) fn check(cx: &mut Ctx) {
    if !cx.added_props {
        return;
    }
    let (values, given) = crate::any_iface_sites::added_define_values(cx);
    if values.is_empty() {
        return;
    }
    let mut held_fn: Option<bool> = None;
    let mut reported: FxHashSet<Span> = FxHashSet::default();
    for (t, span) in values {
        let fn_value = match dynamic(cx, t) {
            // What a dynamic value holds is any value the program converts to one, and what
            // those hold (a field, an element, …), which a read through `any` gives back, and
            // what their methods and accessors give; also the descriptors' values, which a read
            // of their keys gives back.
            true => *held_fn.get_or_insert_with(|| {
                let mut held = crate::any_iface_sites::held_types(cx);
                held.extend(given.iter().copied());
                let mut seen = FxHashSet::default();
                let is = &mut |cx: &mut Ctx, x: TyId| may_give_function(cx, x);
                (held.into_iter()).any(|h| holds_by(cx, h, is, &mut seen))
            }),
            false => may_be_function(cx, t, 0),
        };
        if fn_value && reported.insert(span) {
            let shown = cx.display(t);
            cx.err(
                format!(
                    "`Object.defineProperty` of a value that may be a function (`{shown}` here) is not supported yet (#924)"
                ),
                span,
            );
        }
    }
}

/// Is `t` `any`, `unknown` or `object`: a value that may hold anything the program converts to
/// one?
fn dynamic(cx: &Ctx, t: TyId) -> bool {
    match (cx.ty.kind(t), cx.any) {
        (TyKind::Dyn(d, _), Some(a)) => [a.any, a.unknown, a.object].contains(d),
        _ => false,
    }
}

/// May a value of type `t` held as `any` give a function: be one, or have methods or accessors
/// (a class's or an interface's), whose results a call or a read through `any` gives?
fn may_give_function(cx: &mut Ctx, t: TyId) -> bool {
    if may_be_function(cx, t, 0) {
        return true;
    }
    match cx.ty.kind(t).clone() {
        TyKind::Adt(d, _) => cx.adt(d).is_some_and(|a| !a.methods.is_empty()),
        TyKind::Dyn(d, _) => !dynamic(cx, t) && cx.iface(d).is_some_and(|i| !i.methods.is_empty()),
        _ => false,
    }
}

/// May a value of type `t` be a function: a function type, `Function`, or one of an option or a
/// union?
fn may_be_function(cx: &mut Ctx, t: TyId, depth: u32) -> bool {
    if depth > 8 {
        return false;
    }
    match cx.ty.kind(t).clone() {
        TyKind::FnPtr { .. } | TyKind::Closure(_) => true,
        TyKind::Dyn(d, _) => cx.any.is_some_and(|a| a.function == d),
        TyKind::Option(e, _) => may_be_function(cx, e, depth + 1),
        _ => match cx.union_members(t) {
            Some(members) => (members.into_iter()).any(|m| may_be_function(cx, m, depth + 1)),
            None => false,
        },
    }
}
