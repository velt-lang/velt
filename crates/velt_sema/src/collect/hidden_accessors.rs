//! Fields hiding an accessor of a std class: `cause` and `stack` of an error class of the
//! program's (`class LoadError extends Error { constructor(m: string, readonly cause: Error) …`).
//! TypeScript's lib declares these members as properties, which a subclass may declare again with
//! a narrower type, and the field is the member the object has, read as an `Error` too. So the
//! class gets a getter and a setter of the field, which fill the accessors' vtable slots.

use velt_common::Diagnostic;

use super::abstracts::inherited;
use super::getters::{field_getter, field_getter_converted, field_setter, field_setter_converted};
use super::lookup::Found;
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId};

/// Is member `key`, which class `d` declares as a field, an accessor `d` inherits from a std
/// class?
pub(super) fn hides(cx: &Ctx, d: DefId, key: &str) -> bool {
    !cx.declared_in_std(d)
        && inherited(cx, d, key).is_some_and(|m| {
            let f = cx.fn_info(m);
            (f.is_getter || key.starts_with("set "))
                && f.owner.is_some_and(|o| cx.declared_in_std(o))
        })
}

/// The method that reads or writes field `index` of class `d` (self type `self_ty`) in the place
/// of the accessor `base` (`key`), converting to and from its type.
pub(super) fn method(
    cx: &mut Ctx,
    d: DefId,
    self_ty: TyId,
    index: usize,
    base: &Found,
    key: &str,
) -> Option<DefId> {
    let ty = cx.adt(d)?.fields[index].ty;
    let setter = key.starts_with("set ");
    let info = cx.fn_info(base.def());
    let member = match setter {
        true => info.params.first()?.ty,
        false => info.ret,
    };
    let member = cx.subst(member, &base.owner_args());
    let same = cx.same_ty(ty, member);
    Some(match (setter, same) {
        (true, true) => field_setter(cx, d, self_ty, index, ty),
        (false, true) => field_getter(cx, d, self_ty, index, ty),
        (true, false) => field_setter_converted(cx, d, self_ty, index, ty, member)?,
        (false, false) => {
            let f = &cx.adt(d)?.fields[index];
            let (name, span) = (f.name.clone(), f.span);
            let want = cx.display(member);
            let unless = Diagnostic::error(
                format!("field `{name}` does not have the type of the property it hides, `{want}` (TypeScript's TS2416)"),
                span,
            );
            field_getter_converted(cx, d, self_ty, index, member, unless)
        }
    })
}
