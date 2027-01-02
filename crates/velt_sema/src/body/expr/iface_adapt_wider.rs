//! A generic interface value where the same interface of a wider type argument is expected
//! (#8405): an `Ev<Input>` as an `Ev<El>` where every `Input` is an `El`. TypeScript takes it
//! whatever the interface does with its parameter. Velt's adapter (`iface_adapt`) takes it where
//! the parameter is only read: a result, a `readonly` field. A method that takes a value of it,
//! or a field that may be written, would get an `El` that is no `Input`: the conversion is an
//! error that says which member it is.

use super::{is_dynamic_arg, Mode};
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

/// Is every value of type `from` one of the wider type `to`: a subclass, a class or an interface
/// that has the interface `to`, an object type with the fields of `to` and others?
pub(in crate::body::expr) fn wider(cx: &mut Ctx, from: TyId, to: TyId) -> bool {
    if from == to || cx.dynamic(from).is_some() || cx.dynamic(to).is_some() {
        return false;
    }
    match (cx.ty.kind(from).clone(), cx.ty.kind(to).clone()) {
        (TyKind::Dyn(i, xs), TyKind::Dyn(j, ys)) => i != j && cx.iface_upcast((i, &xs), (j, &ys)),
        (TyKind::Adt(..), TyKind::Dyn(j, ys)) => {
            cx.find_impl(from, j).is_some_and(|(_, xs, _)| xs == ys)
        }
        (TyKind::Adt(..), TyKind::Adt(..)) if cx.class_of(to).is_some() => extends(cx, from, to),
        (TyKind::Adt(..), TyKind::Adt(..)) => has_fields(cx, from, to),
        _ => false,
    }
}

/// Is the class `from` a subclass of `to`?
fn extends(cx: &mut Ctx, from: TyId, to: TyId) -> bool {
    let mut at = from;
    // (A cycle is reported elsewhere.)
    for _ in 0..64 {
        match cx.base_of(at) {
            Some(b) if b == to => return true,
            Some(b) => at = b,
            None => return false,
        }
    }
    false
}

/// Has the object type `from` each field of the object type `to`, of the same type?
fn has_fields(cx: &mut Ctx, from: TyId, to: TyId) -> bool {
    if !(cx.is_object_type(from) && cx.is_object_type(to)) {
        return false;
    }
    let (have, want) = (cx.public_fields(from), cx.public_fields(to));
    !want.is_empty()
        && (want.iter()).all(|w| {
            (have.iter()).any(|h| h.name == w.name && h.ty == w.ty && h.optional == w.optional)
        })
}

/// The first field of `iface` that may be written and whose type is another one in
/// `iface<from>` than in `iface<to>`, where an argument is a wider type: what is written through
/// the wider interface may be no value of the field's. Says so in `m`.
pub(super) fn written_field(
    cx: &mut Ctx,
    iface: DefId,
    (from, to): (&[TyId], &[TyId]),
    m: &mut Mode,
) -> bool {
    let differs =
        |cx: &mut Ctx, (a, b): (&TyId, &TyId)| !is_dynamic_arg(cx, *b) && wider(cx, *a, *b);
    if !from.iter().zip(to).any(|p| differs(cx, p)) {
        return false;
    }
    let Some(i) = cx.iface(iface) else {
        return false;
    };
    let fields: Vec<(String, TyId)> = (i.fields.iter())
        .filter(|f| !f.readonly)
        .map(|f| (f.name.clone(), f.ty))
        .collect();
    for (name, ty) in fields {
        let (a, b) = (cx.subst(ty, from), cx.subst(ty, to));
        if a != b && !cx.ty.has_error(a) && !cx.ty.has_error(b) && wider(cx, a, b) {
            let (a, b) = (cx.display(a), cx.display(b));
            m.why = Some(format!(
                "its field `{name}` may be written, and a value of type `{b}` put there need not be of type `{a}`: declare the field `readonly` if it is only read"
            ));
            return true;
        }
    }
    false
}

/// The note for the member `name` (a method, or `<field>`) that gives a `have` where the wider
/// interface's gives a `want`, which an adapter doesn't convert (an array, whose elements could be
/// written).
pub(super) fn given_why(cx: &Ctx, name: &str, have: TyId, want: TyId) -> String {
    let (h, w) = (cx.display(have), cx.display(want));
    let name = name.trim_matches(['<', '>']);
    format!("its member `{name}` gives a value of type `{h}`, which is not taken for a `{w}` there")
}

/// The note for a method's parameter that takes `narrow` where the wider interface's takes `wide`.
pub(super) fn taken_why(cx: &mut Ctx, method: &str, narrow: TyId, wide: TyId) -> Option<String> {
    if !wider(cx, narrow, wide) {
        return None;
    }
    let (n, w) = (cx.display(narrow), cx.display(wide));
    Some(format!(
        "its method `{method}` takes a value of type `{n}`, and one of type `{w}` passed to it need not be one"
    ))
}
