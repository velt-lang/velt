//! `Object.defineProperty` of a value std's table of added properties can't key (`addedDefine`,
//! `body::expr::added_props`): the table keys its entries weakly by objects, and a function
//! value or a tuple, which a conversion to `any` boxes, can't be weakly held (velt_vir
//! `weak_object.rs`), so the call would stop the program at run time. Such a call is refused at
//! compile time, as every call on a dynamic value was before the table:
//! - sigx's `Object.defineProperty(result as object, "dispose", { value })` in a generic
//!   `attach<R>`: at each instantiation that makes the value a function or a tuple;
//! - a value already `any`, `unknown` or `object`: unless everything the program holds as a
//!   dynamic value (descriptors' values too, which a read of their keys gives back) is plain
//!   data, whose reads through `any` give plain data again: primitives, arrays and unions of
//!   them, and object types and classes without methods (nor subclasses) whose fields are
//!   plain data. A function, a tuple, an instance of a class with methods or accessors (or of
//!   a subclass), an interface value, a built-in object (`Promise`, `Map`, a `Date`, …) or a
//!   dynamic value held as one may give the call a value the table can't key, through a field,
//!   an element, a method's result or a method itself (`p.then` of a `Promise`).

use rustc_hash::FxHashSet;
use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

/// Refuses each `Object.defineProperty` whose value std's table may not key (module docs).
pub(crate) fn check(cx: &mut Ctx) {
    if !cx.added_props {
        return;
    }
    let (values, given) = crate::any_iface_sites::added_define_values(cx);
    if values.is_empty() {
        return;
    }
    // The first type held as a dynamic value that isn't plain data, once asked.
    let mut not_plain: Option<Option<TyId>> = None;
    let mut reported: FxHashSet<Span> = FxHashSet::default();
    for (t, span) in values {
        let why = match dynamic(cx, t) {
            true => {
                let found = *not_plain.get_or_insert_with(|| {
                    let mut held = crate::any_iface_sites::held_types(cx);
                    held.extend(given.iter().copied());
                    let mut seen = FxHashSet::default();
                    held.into_iter().find(|&h| !plain_data(cx, h, &mut seen))
                });
                found.map(|h| {
                    let shown = cx.display(h);
                    format!(
                        "`Object.defineProperty` of an `any`, `unknown` or `object` value is not supported yet in a program that holds a `{shown}` as one (#924): only plain data (primitives, arrays and objects of them) may be given it"
                    )
                })
            }
            false => unkeyable(cx, t, 0).then(|| {
                let shown = cx.display(t);
                format!(
                    "`Object.defineProperty` of a value that may be a function or a tuple (`{shown}` here) is not supported yet (#924)"
                )
            }),
        };
        if let Some(msg) = why.filter(|_| reported.insert(span)) {
            cx.err(msg, span);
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

/// Is `t` plain data (module docs): primitives and literals, arrays, options and unions of
/// plain data, and object types and classes without methods or accessors (nor subclasses)
/// whose fields are plain data. `seen` cuts a type
/// that holds itself (`type Tree = { kids: Tree[] }`).
fn plain_data(cx: &mut Ctx, t: TyId, seen: &mut FxHashSet<TyId>) -> bool {
    if !seen.insert(t) {
        return true;
    }
    if let Some(members) = cx.union_def(t).and_then(|_| cx.union_members(t)) {
        return (members.into_iter()).all(|m| plain_data(cx, m, seen));
    }
    match cx.ty.kind(t).clone() {
        TyKind::Int(_)
        | TyKind::Float(_)
        | TyKind::Bool
        | TyKind::Str
        | TyKind::Unit
        | TyKind::Never
        | TyKind::Literal(_) => true,
        TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) => plain_data(cx, e, seen),
        TyKind::Adt(d, args) => {
            // A class's fields include its bases'; a base with methods gives it a vtable. A
            // class another extends may hold an instance of that one, with its methods.
            let subclassed = cx.has_subclass(d);
            let fields: Option<Vec<TyId>> = (cx.adt(d))
                .filter(|a| !subclassed && a.methods.is_empty() && a.vtable.is_empty())
                .map(|a| a.fields.iter().map(|f| f.ty).collect());
            let Some(fields) = fields else {
                return false;
            };
            (fields.into_iter()).all(|f| {
                let f = match args.is_empty() {
                    true => f,
                    false => cx.subst(f, &args),
                };
                plain_data(cx, f, seen)
            })
        }
        _ => false,
    }
}

/// May a value of type `t` be one std's table can't key: a function (a function type,
/// `Function`) or a tuple, or one of an option or a union?
fn unkeyable(cx: &mut Ctx, t: TyId, depth: u32) -> bool {
    if depth > 8 {
        return false;
    }
    match cx.ty.kind(t).clone() {
        TyKind::FnPtr { .. } | TyKind::Closure(_) | TyKind::Tuple(_) => true,
        TyKind::Dyn(d, _) => cx.any.is_some_and(|a| a.function == d),
        TyKind::Option(e, _) | TyKind::Shared(e) => unkeyable(cx, e, depth + 1),
        _ => match cx.union_members(t) {
            Some(members) => (members.into_iter()).any(|m| unkeyable(cx, m, depth + 1)),
            None => false,
        },
    }
}
