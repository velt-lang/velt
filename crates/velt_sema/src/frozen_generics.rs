//! Frozen objects and the field writes of generic code (`crate::object_views`): one of a generic
//! object type's field (`x: Box<T>`, `x.tag = t`) reaches a frozen instance, and one of a type
//! parameter's value (`x: T`, `x.n = 1`) any frozen object with that field. Each is tested against
//! the object's mark (`FnCx::frozen_write_check`), at each instance where the value is a `T`.

use velt_common::Diagnostic;

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};
use crate::object_copies::Write;

/// Can a value of type `t` (or `t | null`) be an instance of a frozen object type with type
/// parameters whose fields are named `names` (#5021): an object type with the same fields?
pub(crate) fn instance_shaped(cx: &mut Ctx, t: TyId, names: &[String]) -> bool {
    let t = cx.ty.opt_payload(t).unwrap_or(t);
    let TyKind::Adt(d, _) = *cx.ty.kind(t) else {
        return false;
    };
    if !cx.is_object_type(t) {
        return false;
    }
    let Some(a) = cx.adt(d) else {
        return false;
    };
    a.fields.len() == names.len() && a.fields.iter().all(|f| names.contains(&f.name))
}

/// A frozen literal's own type (`const a = Object.freeze({ n: 1 })`) converts to no type whose fields
/// can be written, but generic code may be given it as its `T` and write a field of its bound
/// (`x.n = 1` with `T extends { n: number }`). Which types reach a `T` isn't followed, so each with
/// that field keeps the mark such a write tests. One that can't be tested is reported.
pub(crate) fn literals_in_generics(cx: &mut Ctx, writes: &[Write], found: &mut Vec<TyId>) {
    let of_param: Vec<&Write> = (writes.iter())
        .filter(|w| w.ty.is_none() && !w.dynamic && w.iface.is_none() && !w.name.is_empty())
        .collect();
    if of_param.is_empty() || cx.objects.frozen_defs.is_empty() {
        return;
    }
    let mut literals: Vec<DefId> = cx.objects.frozen_defs.iter().copied().collect();
    literals.sort_unstable();
    for d in literals {
        let Some(a) = cx.adt(d) else { continue };
        let has = |w: &&&Write| a.fields.iter().any(|f| f.name == w.name);
        let untested = of_param.iter().filter(has).find(|w| !w.checkable);
        let written = of_param.iter().any(|w| has(&w));
        let untested = untested.map(|w| (w.name.clone(), w.span));
        let t = cx.ty.intern(TyKind::Adt(d, vec![]));
        if written && cx.may_be_freezable(t) && !found.contains(&t) {
            found.push(t);
        }
        if let Some((name, span)) = untested {
            let name = cx.shown_name(&name);
            cx.error(
                Diagnostic::error(
                    format!("a write to field `{name}` of a type parameter's value reached through a call, in a program that freezes an object with a `{name}`, is not supported yet"),
                    span,
                )
                .with_note("the write is checked against the object's frozen mark (`Object.freeze`): hold the object in a variable first"),
            );
            return;
        }
    }
}
