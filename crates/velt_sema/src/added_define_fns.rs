//! `Object.defineProperty` of a value std's table of added properties can't key (`addedDefine`,
//! `body::expr::added_props`): the table keys its entries weakly by objects, and a tuple, which
//! a conversion to `any` boxes, can't be weakly held (velt_vir `weak_object.rs`), so the call
//! would stop the program at run time. (A function's properties live in its own table, std's
//! `fnPropSet`, which `addedDefine` routes a function to.) Such a call is refused at compile
//! time, as every call on a dynamic value was before the table:
//! - `Object.defineProperty(result as object, "dispose", { value })` in a generic `attach<R>`:
//!   at each instantiation that makes the value a tuple;
//! - a value already `any`, `unknown` or `object`: unless everything the program holds as a
//!   dynamic value (descriptors' values too, which a read of their keys gives back) is plain
//!   data, whose reads through `any` give plain data again: primitives, arrays and unions of
//!   them, object types and classes (nor subclassed) whose fields, and a user class's methods'
//!   and accessors' results, are plain data, and functions whose results are plain data or
//!   dynamic (a call through `any` gives the result; a dynamic one is a held value itself). A
//!   tuple, an instance of a subclassed class, an interface value, a built-in object (`Promise`,
//!   `Map`, a `Date`, …), a `Function` or a dynamic value held as one may give the call a value
//!   the table can't key, through a field, an element, a method's or a call's result or a
//!   method itself (`p.then` of a `Promise`).

use rustc_hash::FxHashSet;
use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

/// Refuses each `Object.defineProperty` whose value std's table may not key (module docs).
pub(crate) fn check(cx: &mut Ctx) {
    if !cx.added_props {
        return;
    }
    let (values, given) = crate::any_iface_sites::added_define_values(cx);
    if values.is_empty() {
        return;
    }
    // A type held as a dynamic value that isn't plain data, once asked: the first by name, so
    // the message names the same type whatever order the types were interned in (a check by
    // units interns them in another order than one of the whole program).
    let mut not_plain: Option<Option<TyId>> = None;
    let mut reported: FxHashSet<Span> = FxHashSet::default();
    for (t, span) in values {
        let why = match dynamic(cx, t) {
            true => {
                let found = *not_plain.get_or_insert_with(|| {
                    let mut held = crate::any_iface_sites::held_types(cx);
                    held.extend(given.iter().copied());
                    let mut seen = FxHashSet::default();
                    held.iter().find(|&&h| !plain_data(cx, h, &mut seen))?;
                    // Some type isn't: each asked on its own (a shared `seen` answers a type
                    // met inside another as plain), and the first by name shown.
                    let not: Vec<TyId> = (held.into_iter())
                        .filter(|&h| !plain_data(cx, h, &mut FxHashSet::default()))
                        .collect();
                    not.into_iter().min_by_key(|&h| cx.display(h))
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
                    "`Object.defineProperty` of a value that may be a tuple (`{shown}` here) is not supported yet (#924)"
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
/// plain data, object types and classes (without subclasses) whose fields, and a user class's
/// methods' and accessors' results, are plain data, and functions whose results are. `seen`
/// cuts a type that holds itself (`type Tree = { kids: Tree[] }`).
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
            // class another extends may hold an instance of that one, with its methods. A
            // method or accessor of a user class, called or read through `any`, gives its
            // result: plain data when that is (a method read as a value is a function, whose
            // properties go to its own table). A std class's are its own business: refused.
            let subclassed = cx.has_subclass(d);
            let shape = (cx.adt(d)).filter(|_| !subclassed).map(|a| {
                let fields: Vec<TyId> = a.fields.iter().map(|f| f.ty).collect();
                let methods: Vec<DefId> = (a.methods.values())
                    .filter(|m| !m.is_static)
                    .map(|m| m.def)
                    .chain(a.vtable.iter().copied())
                    .collect();
                (fields, methods, a.module)
            });
            let Some((mut parts, methods, module)) = shape else {
                return false;
            };
            if !methods.is_empty() && cx.scopes[module].is_std {
                return false;
            }
            parts.extend(methods.into_iter().map(|m| cx.fn_info(m).ret));
            (parts.into_iter()).all(|f| {
                let f = match args.is_empty() {
                    true => f,
                    false => cx.subst(f, &args),
                };
                plain_data(cx, f, seen)
            })
        }
        // A function: a call through `any` gives its result (what its properties hold is held
        // as a dynamic value itself, and checked as one). A result that is itself dynamic
        // holds values the program converts to one, which are among the held types.
        TyKind::FnPtr { ret, .. } => fn_result(cx, ret, seen),
        TyKind::Closure(d) => {
            let ret = cx.fn_info(d).ret;
            fn_result(cx, ret, seen)
        }
        _ => false,
    }
}

/// Is a function's result of type `ret` plain data for [`plain_data`]: plain data, or a dynamic
/// type (`any`, `unknown`), whose values are the ones the program converts to it, each checked
/// as a held type?
fn fn_result(cx: &mut Ctx, ret: TyId, seen: &mut FxHashSet<TyId>) -> bool {
    dynamic(cx, ret) || plain_data(cx, ret, seen)
}

/// May a value of type `t` be one std's table can't key: a tuple, or one of an option or a
/// union? (A function's properties go to its own table.)
fn unkeyable(cx: &mut Ctx, t: TyId, depth: u32) -> bool {
    if depth > 8 {
        return false;
    }
    match cx.ty.kind(t).clone() {
        TyKind::Tuple(_) => true,
        TyKind::Option(e, _) | TyKind::Shared(e) => unkeyable(cx, e, depth + 1),
        _ => match cx.union_members(t) {
            Some(members) => (members.into_iter()).any(|m| unkeyable(cx, m, depth + 1)),
            None => false,
        },
    }
}
