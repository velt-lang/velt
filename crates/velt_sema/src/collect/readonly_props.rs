//! A class's field or getter of a narrower type for an interface's `readonly` property (#5885),
//! as TypeScript allows: `readonly size: number` for `readonly size: number | string`,
//! `owner: Dog` for `readonly owner: Animal | null`. The interface only reads it, so its getter
//! slot gets an entry that converts what the class's gives, as for a method's result
//! (`super::covariant`). A property that may be written has to have the interface's type.

use velt_common::Diagnostic;

use super::covariant::{self, conversion, converts_later, Conv, Imp, Pending};
use super::impls::accessor_slot;
use super::lookup::{lookup_method, Found};
use crate::body::expr::converted_results::ConvertedResult;
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

/// The getter of property `name` (of type `want`) of interface `iname` for class `d` (its type
/// `self_ty`), whose own field or getter has another type; `None` when that doesn't convert. `d`
/// is the error if it turns out so once bodies are checked.
pub(super) fn entry(
    cx: &mut Ctx,
    (d, self_ty): (DefId, TyId),
    (iname, name): (&str, &str),
    want: TyId,
    unless: &Diagnostic,
    pending: &mut Vec<Pending>,
) -> Option<DefId> {
    let self_args = match cx.ty.kind(self_ty) {
        TyKind::Adt(_, args) => args.clone(),
        _ => return None,
    };
    let fields = &cx.adt(d)?.fields;
    let field = fields.iter().position(|f| f.name == name);
    // The getter, its class's arguments and what the slot calls.
    let (def, owner_args, get) = match field {
        Some(i) => {
            let ty = fields[i].ty;
            let g = super::getters::field_getter(cx, d, self_ty, i, ty);
            (g, self_args, g)
        }
        None => {
            let f = lookup_method(cx, d, &self_args, name)
                .filter(|f| matches!(f, Found::Class { .. }) && !f.is_static())
                .filter(|f| cx.fn_info(f.def()).is_getter)?;
            let get = accessor_slot(cx, d, self_ty, &f, name, want);
            (f.def(), f.owner_args(), get)
        }
    };
    let imp = Imp {
        def,
        owner_args: &owner_args,
        self_ty,
    };
    let (conv, later) = match conversion(cx, imp, want) {
        Some(c) => (c, false),
        None if converts_later(cx, imp, want) => (Conv::Later(want), true),
        None => return None,
    };
    let e = covariant::entry(cx, (d, imp), (iname, name), get, conv, pending);
    if later {
        cx.converted_results.push(ConvertedResult {
            entry: e,
            method: def,
            site: None,
            unless: unless.clone(),
        });
    }
    Some(e)
}
