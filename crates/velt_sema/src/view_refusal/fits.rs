//! How the fields of an object fit those of the type it is seen at ([`Fit`]).

use super::{Fit, Known};
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

impl Ctx<'_> {
    /// The fields of `to` with the object's types of them and how each fits; `None` where one
    /// doesn't. `wide`: with fields of wider types.
    pub(super) fn view_fits(
        &mut self,
        from: TyId,
        to: TyId,
        (known, wide): (&mut Known, bool),
    ) -> Option<Vec<(String, TyId, Fit)>> {
        if let Some(v) = self.view_record(from) {
            return match self.dynamic(v).is_some() {
                true => self.open_record_fits(v, to, known),
                false => self.record_fits(v, to),
            };
        }
        let (have, want) = (known.fields_of(self, from)?, known.fields_of(self, to)?);
        let (mut out, mut shared) = (vec![], false);
        for (name, w, optional) in want.iter().cloned() {
            let (h, fit) = match have.iter().find(|h| h.0 == name) {
                Some(&(_, h, o)) => {
                    shared = true;
                    if self.accessor_throws(from, &name) {
                        return None;
                    }
                    let unwritten =
                        self.getter_alone(from, &name) || self.readonly_field(from, &name);
                    if self.both_nothings(h) || self.both_nothings(w) {
                        known.walked.rule((from, to));
                    }
                    let fit = match self.view_fit((h, o), (w, optional)) {
                        Some(fit) => fit,
                        None if self.gives_nothing(from, &name, h) => Fit::Unwritten(None),
                        // A field that always is there and may hold `undefined`
                        // (`constructor(public p?: T)`) is as one that may be absent. What holds
                        // anything is tested at each read, `undefined` too.
                        None if wide
                            && (optional
                                || !o && !self.undefined_option(h)
                                || self.dynamic(self.view_core(h)).is_some()) =>
                        {
                            if !optional && (o || self.undefined_option(h)) {
                                known.walked.rule((from, to));
                            }
                            Fit::Wide(self.wide_fit(h, w, known)?)
                        }
                        None if wide => self.present_fit(h, w, known)?,
                        None => Fit::Wide(self.open_lists(h, w, known)?),
                    };
                    if matches!(fit, Fit::Wide(_)) && self.some_literals(h, w) {
                        known.walked.rule((from, to));
                    }
                    let fit = match fit {
                        Fit::Same | Fit::Present if unwritten => Fit::Unwritten(None),
                        Fit::Checked(p) if unwritten => Fit::Unwritten(p),
                        Fit::Wide(p) if unwritten && p.is_empty() => Fit::Unwritten(None),
                        Fit::Wide(_) if unwritten => return None,
                        fit => fit,
                    };
                    (h, fit)
                }
                None if known.tested.on && self.replaces_method(from, &name, w) => {
                    shared = true;
                    (w, Fit::Method)
                }
                None => match self.missing_fit(from, w, !optional) {
                    Fit::Unwritten(_) if !optional => return None,
                    fit => (w, fit),
                },
            };
            shared |= matches!(fit, Fit::Missing { .. });
            out.push((name, h, fit));
        }
        shared.then_some(out)
    }

    /// Is `name` of `from` a getter alone that returns nothing: one that always throws, or whose result
    /// is `undefined`? Read as a field of any type, it throws its own error, or the read does; a copy
    /// would run it where nothing reads the field.
    fn gives_nothing(&mut self, from: TyId, name: &str, returned: TyId) -> bool {
        matches!(self.ty.kind(returned), TyKind::Never | TyKind::Unit)
            && self.getter_alone(from, name)
    }

    /// How a view's field of type `want` fits the object's, of type `have`, if it does.
    /// Each with whether it is optional: a field that always is there can't be deleted.
    pub(super) fn view_fit(
        &mut self,
        (have, ho): (TyId, bool),
        (want, wo): (TyId, bool),
    ) -> Option<Fit> {
        if self.one_type(have, want) {
            return (ho == wo).then_some(match self.view_writes(have) {
                true => Fit::Same,
                false => Fit::Read,
            });
        }
        let (h, w) = (self.view_core(have), self.view_core(want));
        // An array at a type that has its `length`: a view of it in turn, also where the view's
        // field may be `null` or `undefined` and the object's never is.
        if self.is_list(h) && self.list_view_type(w).is_some() {
            let fits = self.nothings_fit(have, want) && (wo || !ho);
            return fits.then_some(Fit::Checked(Some((h, w))));
        }
        let optional = match (h != have, w != want) {
            (false, false) => false,
            (true, true) if ho == wo && self.ty.nothing_of(have) == self.ty.nothing_of(want) => {
                false
            }
            (false, true) if wo && !ho && self.undefined_option(want) => true,
            _ => return None,
        };
        // Each value of the view's type is one of the object's: `"a" | "b"` of a `string`. So is a
        // generator, whatever it throws.
        // So may a tag be where the object's field is an `any` or a `string | number` (#7892).
        if self.may_hold_literals(h, w) || self.one_generator(h, w) {
            return Some(match self.view_writes(have) {
                true => Fit::Checked(None),
                false => Fit::Read,
            });
        }
        // An array of them is a view of the object's array: read, not replaced by another.
        if let (&TyKind::Array(h), &TyKind::Array(w)) = (self.ty.kind(h), self.ty.kind(w)) {
            if self.holds_literals_of(h, w) {
                return Some(Fit::Unwritten(None));
            }
        }
        if self.one_type(h, w) {
            return optional.then_some(match self.view_writes(have) {
                true => Fit::Checked(None),
                false => Fit::Read,
            });
        }
        // (One of a class of std's too: `Ctx::views_as` asks whether it may be one.)
        let h = match self.view_object(h) || self.object_class(h) {
            true => h,
            false => self.literal_object(h)?,
        };
        (self.view_object(w)).then_some(Fit::Checked(Some((h, w))))
    }
}
