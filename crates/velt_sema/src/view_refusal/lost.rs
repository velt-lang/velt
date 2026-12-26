//! Writes a view can't take because it can't be made: an object with a function with properties of
//! another type than the view's (`f: { (x: number): number; tag?: string }`). Lowering has no view
//! of a function, so the cast copies the object, and a write to `v.f.tag` goes to the copy, without
//! a way to tell where it is made. The build says it.

use rustc_hash::FxHashSet;
use velt_common::Diagnostic;

use super::{Known, Uses};
use crate::ctx::Ctx;
use crate::hir::TyId;

impl Ctx<'_> {
    /// Notes the writes to the functions of an object of the first type of `pair` seen at the second,
    /// which is no view, and to those of the objects in its fields.
    pub(super) fn note_lost(&mut self, pair: (TyId, TyId), uses: &Uses, known: &mut Known) {
        if !self.may_be(pair.0, pair.1) {
            return;
        }
        let (mut todo, mut seen) = (vec![pair], FxHashSet::default());
        while let Some((from, to)) = todo.pop() {
            if !seen.insert((from, to)) {
                continue;
            }
            let (have, want) = (known.fields_of(self, from), known.fields_of(self, to));
            let Some((have, want)) = have.zip(want) else {
                continue;
            };
            for (name, w, _) in want.iter() {
                let Some(h) = have.iter().find(|h| h.0 == *name) else {
                    continue;
                };
                let (h, w) = (self.view_core(h.1), self.view_core(*w));
                if self.one_type(h, w) {
                    continue;
                }
                if self.is_callable_object(h) && self.is_callable_object(w) {
                    self.note_writes_to((name, w), pair, uses, known);
                } else {
                    todo.push((h, w));
                }
            }
        }
    }

    /// Notes the writes to a function with properties of type `f`, which the field `name` holds, of
    /// the objects of `pair`, and those to the object itself where it is told (view_refusal/stops.rs).
    fn note_writes_to(
        &mut self,
        (name, f): (&str, TyId),
        (from, to): (TyId, TyId),
        uses: &Uses,
        known: &mut Known,
    ) {
        for w in &uses.writes {
            let (Some(span), Some(at)) = (w.span, w.at) else {
                continue;
            };
            let what = match w.object {
                _ if self.one_type(at, f) => "the function is a copy where its object is cast",
                Some(o) if self.one_type(o, from) && self.one_type(at, to) => {
                    "the object is copied where it is cast"
                }
                _ => continue,
            };
            let to = self.display(to);
            let msg = format!("the write to `{}` may be lost: {what} to `{to}`", w.name);
            let note = format!(
                "`{to}` declares the function `{name}` with other properties than the object has. \
                 Declare them alike, or write the property through the object's own type"
            );
            known.warn(span, Diagnostic::warning(msg, span).with_note(note));
        }
    }
}
