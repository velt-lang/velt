//! Read-only arrays in the signatures of methods that implement or override others (#5884). As
//! in TypeScript, a method may return a `T[]` where the other returns a `readonly T[]` (also
//! inside the result: `Promise<T[]>`, `T[] | null`, `{ l: T[] }`), and take a `readonly T[]`
//! where the other takes a `T[]`. Both arrays are one type for lowering (`crate::readonly`), so
//! such a method fills the other's entry as it is.
//!
//! TypeScript also lets it take a `T[]` where the other takes a `readonly T[]` (a method's
//! parameters are bivariant). Velt doesn't: a `Dog[]` converts to a `readonly Animal[]` because
//! nothing writes to it there, and such a method could store a `Cat`.

use crate::ctx::Ctx;
use crate::hir::TyId;

impl Ctx<'_> {
    /// The result `have` of a method and the one it has to give, `want`, to be compared: both
    /// with mutable arrays when `have` differs from `want` only as the module says, else as
    /// they are.
    pub(crate) fn result_pair(&mut self, have: TyId, want: TyId) -> (TyId, TyId) {
        match self.arrays_widen(have, want) {
            true => (self.plain_arrays(have), self.plain_arrays(want)),
            false => (have, want),
        }
    }

    /// Is `have` the result `want`, read-only arrays compared as [`Self::result_pair`] does?
    pub(crate) fn same_result(&mut self, have: TyId, want: TyId) -> bool {
        let (have, want) = self.result_pair(have, want);
        self.same_ty(have, want)
    }

    /// Are the parameters `have` of a method those of the one it implements or overrides,
    /// `want`, but for read-only arrays?
    pub(crate) fn same_params(&mut self, have: &[TyId], want: &[TyId]) -> bool {
        if have.len() != want.len() {
            return false;
        }
        let mut same = true;
        for (&h, &w) in have.iter().zip(want) {
            let (h, w) = match self.arrays_widen(w, h) {
                true => (self.plain_arrays(h), self.plain_arrays(w)),
                false => (h, w),
            };
            same &= self.same_ty(h, w);
        }
        same
    }

    /// The note for a method refused because it takes a `T[]` (`have`) where the one it
    /// implements or overrides takes a `readonly T[]` (`want`), which TypeScript allows.
    pub(crate) fn mutable_param_note(&mut self, have: &[TyId], want: &[TyId]) -> Option<String> {
        let mut pairs = have.iter().zip(want);
        let (&h, &w) = pairs.find(|&(&h, &w)| self.arrays_widen(h, w))?;
        let (h, w) = (self.display(h), self.display(w));
        Some(format!("this method takes `{h}` where `{w}` is passed, and could write to an array its caller only lent for reading; TypeScript allows this for methods, Velt doesn't: declare the parameter as `{w}`"))
    }

    /// Do `from` and `to` differ in read-only arrays, `from` having the mutable ones? What
    /// promises and functions in them throw is left to the comparison.
    fn arrays_widen(&mut self, from: TyId, to: TyId) -> bool {
        if from == to || !self.ty.has_readonly_arrays() {
            return false;
        }
        let from = self.ty.without_error_types(from);
        let to = self.ty.without_error_types(to);
        from != to && self.readonly_widens(from, to, true, 0)
    }
}
