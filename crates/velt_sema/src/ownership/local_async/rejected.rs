//! What a promise may reject with, for the walks that look for changes of a captured value
//! ([`super::reach`]). Its type names the class `Error`, as every one's does (`throws::common`), so it
//! says nothing: any promise may reject with what the program throws. A new value with such a promise
//! in it (`new Job(load(box))`) may hold the captured one there, and whoever takes the error out of it
//! (`job.done.catch((e) => { e.box.n++; })`) changes that; it is no captured value itself.
//!
//! What a function value throws is not followed, as what it returns isn't.

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::TyId;

use super::changes::Memo;
use super::held_types::{can_hold, held_types};

/// May a promise that a value of type `part` holds reject with an error that holds a value of type
/// `root`, or something of one?
pub(super) fn can_reject(cx: &mut Ctx, part: TyId, root: TyId, memo: &Memo) -> bool {
    if memo.exact || !held_types(cx, part, memo).promise {
        return false;
    }
    let of = memo.types.thrown.get_or_init(|| thrown_parts(cx)).clone();
    of.is_none_or(|ts| ts.iter().any(|&t| can_hold(cx, t, root, memo)))
}

/// The types of what the errors of the program hold: the fields its classes add to `Error`'s, the
/// causes it gives, and the values it throws that are no `Error`; `None` where one may be anything.
pub(super) fn thrown_parts(cx: &Ctx) -> Option<std::rc::Rc<[TyId]>> {
    let error = cx.prelude_adt("Error")?;
    let mut out = crate::values_thrown::values_thrown(cx)?.clone();
    for &d in cx.adt_defs().iter() {
        let DefInfo::Adt(a) = &cx.info[d.0 as usize] else {
            continue;
        };
        if !cx.declared_in_std(d) && cx.class_extends(d, error) {
            out.extend(a.fields.iter().skip(a.own_fields_start).map(|f| f.ty));
        }
    }
    out.extend(crate::names_cause::causes_given(cx)?);
    let anything = |&t: &TyId| cx.dynamic(t).is_some() || cx.has_type_params(t);
    (!out.iter().any(anything)).then(|| out.into())
}
