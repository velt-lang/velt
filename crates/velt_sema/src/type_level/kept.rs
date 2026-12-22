//! The errors of memoized reductions (`Ctx::reduce_op`), kept to report again where a trial
//! check dropped them (`recheck::Mark::rollback`: a closure group's rounds, a cast's or an
//! operand's trial), so a program that checks clean never holds an `Error` type that lowering
//! would meet (#5158).
//!
//! Each kept error has an id and the index in `Ctx::diags` where it was last placed. It is
//! still reported when the diagnostic at that index is the one placed there: a rollback
//! truncates the diagnostics, and an error placed there since replaces the index's tag. The
//! diagnostics are not compared by content: a reduction's error gains the instantiation's
//! label and note after it is placed (one report each for `view<number[]>` and
//! `view<string[]>`, the same message at the same span before they gain them). The indices
//! hold while the diagnostics are only appended to and truncated: a pass that removes some
//! from the middle (`global_this`'s dedupe of errors) would shift them, and a later memo hit
//! would report a kept error again.

use velt_common::{Diagnostic, Severity};

use crate::ctx::Ctx;
use crate::hir::TyId;

/// The kept errors.
#[derive(Clone, Default)]
pub(crate) struct Kept {
    /// The ids of the errors each memoized reduction reported, by its deferred type.
    pub(crate) of: rustc_hash::FxHashMap<TyId, Vec<u32>>,
    /// Each kept error, by id, as first reported.
    pub(crate) errors: Vec<Diagnostic>,
    /// The index in the diagnostics where each error was last placed, by id; `usize::MAX` for
    /// one loaded with a unit, whose place is not known.
    pub(crate) at: Vec<usize>,
    /// The id of the error last placed at each index of the diagnostics.
    pub(crate) tag: rustc_hash::FxHashMap<usize, u32>,
}

impl Kept {
    /// Kept errors `of` and `errors` loaded with a unit: none placed yet.
    pub(crate) fn loaded(
        of: rustc_hash::FxHashMap<TyId, Vec<u32>>,
        errors: Vec<Diagnostic>,
    ) -> Self {
        let at = vec![usize::MAX; errors.len()];
        Kept {
            of,
            errors,
            at,
            tag: Default::default(),
        }
    }

    /// The id of the kept error placed at index `i`, the diagnostic `d` there, if any.
    fn placed_at(&self, i: usize, d: &Diagnostic) -> Option<u32> {
        let &id = self.tag.get(&i)?;
        let ok = self.at[id as usize] == i && self.errors[id as usize].message == d.message;
        ok.then_some(id)
    }
}

impl Ctx<'_> {
    /// Keeps the errors reduction `t` reported, those from `before` on in the diagnostics. One
    /// a nested reduction already keeps (or reported again) keeps its id: both report it.
    pub(super) fn keep_reduction_errors(&mut self, t: TyId, before: usize) {
        let mut ids = vec![];
        for i in before.min(self.diags.len())..self.diags.len() {
            let d = &self.diags[i];
            if d.severity != Severity::Error {
                continue;
            }
            let kept = &mut self.type_level.kept;
            let id = match kept.placed_at(i, d) {
                Some(id) => id,
                None => {
                    let id = kept.errors.len() as u32;
                    kept.errors.push(d.clone());
                    kept.at.push(i);
                    kept.tag.insert(i, id);
                    id
                }
            };
            ids.push(id);
        }
        if !ids.is_empty() {
            self.type_level.kept.of.insert(t, ids);
        }
    }

    /// The kept errors of memoized reduction `t` that are no longer among the diagnostics,
    /// reported again.
    pub(super) fn report_reduction_again(&mut self, t: TyId) {
        let Some(ids) = self.type_level.kept.of.get(&t) else {
            return;
        };
        for id in ids.clone() {
            let kept = &self.type_level.kept;
            let at = kept.at[id as usize];
            if at == usize::MAX {
                // Loaded with a unit: found by content, the instantiation's label and note
                // aside, at an index no other kept error holds; it holds that index from now on.
                let e = &kept.errors[id as usize];
                let free = |j: &usize| kept.tag.get(j).is_none_or(|&o| o == id);
                let found = (0..self.diags.len()).filter(free).find(|&j| {
                    self.diags[j].message == e.message && starts_like(&self.diags[j], e)
                });
                if let Some(j) = found {
                    let kept = &mut self.type_level.kept;
                    kept.at[id as usize] = j;
                    kept.tag.insert(j, id);
                    continue;
                }
            } else if (self.diags.get(at)).is_some_and(|d| kept.placed_at(at, d) == Some(id)) {
                continue;
            }
            let i = self.diags.len();
            let e = self.type_level.kept.errors[id as usize].clone();
            self.diags.push(e);
            let kept = &mut self.type_level.kept;
            kept.at[id as usize] = i;
            kept.tag.insert(i, id);
        }
    }
}

/// Does `d` begin with `e`'s labels and notes (`d` may have gained more)?
fn starts_like(d: &Diagnostic, e: &Diagnostic) -> bool {
    let labels =
        (e.labels.iter().zip(&d.labels)).all(|(x, y)| x.span == y.span && x.message == y.message);
    labels && d.labels.len() >= e.labels.len() && d.notes.starts_with(&e.notes)
}
