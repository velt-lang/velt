//! The optional fields of a view (`crate::view_refusal`) that the object lacks: which of them a write
//! may add to it, and the objects that get one (#5791, `Views::extended`).

use super::{Fit, Known, Uses};
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

impl Ctx<'_> {
    /// Does the program write one of the fields `names` of a value of object type `t`, or, where
    /// `any` counts them, one of an interface's or of a type parameter's, which may be of `t`?
    pub(super) fn writes_one(&mut self, t: TyId, names: &[&str], uses: &Uses, any: bool) -> bool {
        let writes = |n: &str| names.iter().any(|&f| n.is_empty() || n == f);
        (uses.writes.iter()).any(|w| {
            !w.delete
                && writes(&w.name)
                && match w.at {
                    Some(at) => at == t || self.one_type(at, t),
                    None => any,
                }
        })
    }

    /// Has object type `to` an optional field the object of type `from` lacks?
    pub(super) fn lacks_optional_of(&mut self, from: TyId, to: TyId) -> bool {
        let (Some(have), Some(want)) = (self.view_fields(from), self.view_fields(to)) else {
            return false;
        };
        (want.iter()).any(|w| w.2 && !have.iter().any(|h| h.0 == w.0))
    }

    /// How a view's optional field of type `want` fits an object of type `from` that lacks it.
    pub(super) fn missing_fit(&mut self, from: TyId, mut want: TyId) -> Fit {
        // `x?: T | null` is an option in an option.
        while let Some(t) = self.ty.opt_payload(want) {
            want = t;
        }
        let keeps = match *self.ty.kind(from) {
            TyKind::Adt(d, _) => {
                crate::extra_keys::keeps(self, d) || crate::extra_keys::class_keeps(self, d)
            }
            _ => false,
        };
        match keeps && self.view_writes(want) {
            true => Fit::Missing,
            false => Fit::Unwritten(None),
        }
    }

    /// Those of the objects of the accepted `pairs` that a write through a view adds a field to.
    pub(super) fn extended_by(
        &mut self,
        pairs: &[(TyId, TyId)],
        uses: &Uses,
        known: &mut Known,
    ) -> Vec<TyId> {
        let mut out = vec![];
        for &(from, to) in pairs {
            let fits = (self.view_fits(from, to, (&mut *known, true))).unwrap_or_default();
            let missing: Vec<&str> = (fits.iter().filter(|f| matches!(f.2, Fit::Missing)))
                .map(|f| f.0.as_str())
                .collect();
            if !out.contains(&from) && self.writes_one(to, &missing, uses, true) {
                out.push(from);
            }
        }
        out
    }
}
