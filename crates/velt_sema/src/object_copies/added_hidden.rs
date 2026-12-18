//! Values that may show a property `Object.defineProperty` added as non-enumerable (#2554;
//! `body::expr::added_props`, `Ctx::added_hidden`). Node leaves such a property out of
//! `Object.keys`, printing, `JSON.stringify` and spreads. Velt keeps it apart from the object's
//! fields, where none of those sees it, unless the object's type declares a field of that name:
//! then the field may stand for it (the property defined over a field the object has, or a
//! conversion from `any` filling the field from the property, `AnyTo` of an object), and Velt
//! would list it. So where the program prints, serializes, lists the keys of or spreads a value
//! whose type holds an object type of the program declaring a field of such a name, that is an
//! error saying it is not supported yet.

use rustc_hash::FxHashSet;
use velt_common::{Diagnostic, Span};

use super::{holds_by, Seen};
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

/// Reports the looks in `seen` (module docs).
pub(super) fn check(cx: &mut Ctx, seen: &[(TyId, Span, Seen)]) {
    if cx.added_hidden.is_empty() {
        return;
    }
    let keys = cx.added_hidden.clone();
    let mut reported = FxHashSet::default();
    for &(t, span, how) in seen {
        if !matches!(
            how,
            Seen::Printed | Seen::Serialized | Seen::Keys | Seen::Spread(_)
        ) {
            continue;
        }
        let mut found = None;
        let mut has = |cx: &mut Ctx, x: TyId| match hidden_field(cx, x, &keys) {
            Some(k) => {
                found = Some((x, k));
                true
            }
            None => false,
        };
        holds_by(cx, t, &mut has, &mut FxHashSet::default());
        let Some((x, key)) = found else {
            continue;
        };
        if !reported.insert(span) {
            continue;
        }
        let (what, _) = super::report::look_words(cx, t, how, &[]);
        let holder = cx.display(x);
        cx.error(
            Diagnostic::error(
                format!("this program {what}, whose field `{key}` may stand for a property `Object.defineProperty` makes non-enumerable, which Node leaves out: not supported yet"),
                span,
            )
            .with_note(format!("the program defines \"{key}\" with `Object.defineProperty` on a value held as `object` or `any`; Velt lists the field `{key}` of a `{holder}` wherever it shows the object")),
        );
    }
}

/// The first of `keys` that `t`, an object type or class of the program, declares as a field.
fn hidden_field(cx: &Ctx, t: TyId, keys: &[String]) -> Option<String> {
    let TyKind::Adt(d, _) = cx.ty.kind(t) else {
        return None;
    };
    let a = cx.adt(*d)?;
    if cx.scopes[a.module].is_std {
        return None;
    }
    (a.fields.iter())
        .find(|f| keys.contains(&f.name))
        .map(|f| f.name.clone())
}
