//! The errors of memoized reductions (`Ctx::reduce_op`), kept to report again where a trial
//! check dropped them (`recheck::Mark::rollback`: a closure group's rounds, a cast's or an
//! operand's trial), so a program that checks clean never holds an `Error` type that lowering
//! would meet (#5158).
//!
//! Each kept error has an id and the place in the diagnostics where it was last put: the check
//! whose list it is in, and the index there (`body::notes`). It is still reported when the
//! diagnostic at that place is the one put there: a rollback truncates the list, and an error put
//! there since replaces the place's tag. When the outermost check is done its errors move to the
//! lists of all, and their places with them ([`Kept::written_out`]). The
//! diagnostics are not compared by content: a reduction's error gains the instantiation's
//! label and note after it is placed (one report each for `view<number[]>` and
//! `view<string[]>`, the same message at the same span before they gain them). The indices
//! hold while the diagnostics are only appended to and truncated: a pass that removes some
//! from the middle (`global_this`'s dedupe of errors) would shift them, and a later memo hit
//! would report a kept error again.

use velt_common::{Diagnostic, Severity};

use crate::body::Place;
use crate::ctx::Ctx;
use crate::hir::TyId;

/// No place.
const UNKNOWN: Place = (u32::MAX, usize::MAX);

/// The kept errors.
#[derive(Clone, Default)]
pub(crate) struct Kept {
    /// The ids of the errors each memoized reduction reported, by its deferred type.
    pub(crate) of: rustc_hash::FxHashMap<TyId, Vec<u32>>,
    /// Each kept error, by id, as first reported.
    pub(crate) errors: Vec<Diagnostic>,
    /// Where each error was last put, by id; [`UNKNOWN`] for one loaded with a unit.
    pub(crate) at: Vec<Place>,
    /// The id of the error last put at each place.
    pub(crate) tag: rustc_hash::FxHashMap<Place, u32>,
}

impl Kept {
    /// Kept errors `of` and `errors` loaded with a unit: none placed yet.
    pub(crate) fn loaded(
        of: rustc_hash::FxHashMap<TyId, Vec<u32>>,
        errors: Vec<Diagnostic>,
    ) -> Self {
        let at = vec![UNKNOWN; errors.len()];
        Kept {
            of,
            errors,
            at,
            tag: Default::default(),
        }
    }

    /// The outermost check `node` is done and its diagnostics are written out from index `from` on:
    /// the kept errors among them are there from now on.
    pub(crate) fn written_out(&mut self, node: &crate::body::Node, from: usize) {
        if self.errors.is_empty() {
            return;
        }
        let mut moved = vec![];
        node.written_diags(from, &mut |at, to, d| {
            moved.extend(self.placed_at(at, d).map(|id| (id, (0, to))));
        });
        for (id, to) in moved {
            self.at[id as usize] = to;
            self.tag.insert(to, id);
        }
    }

    /// The id of the kept error put at `i`, the diagnostic `d` there, if any.
    fn placed_at(&self, i: Place, d: &Diagnostic) -> Option<u32> {
        let &id = self.tag.get(&i)?;
        let ok = self.at[id as usize] == i && self.errors[id as usize].message == d.message;
        ok.then_some(id)
    }
}

impl Ctx<'_> {
    /// Runs `f`, which reduces deferred types, and forgets the errors of that, each reduction that
    /// reported one, and those `f` gives unless they were reduced before: such a type is as if
    /// nobody had asked for it.
    pub(super) fn reduce_or_forget(&mut self, f: impl FnOnce(&mut Self) -> Vec<TyId>) {
        let before = self.diags.len();
        let old: rustc_hash::FxHashSet<TyId> = self.type_level.kept.of.keys().copied().collect();
        let had: rustc_hash::FxHashSet<TyId> = self.type_level.reduced.keys().copied().collect();
        let mut forget = f(self);
        self.diags.truncate(before);
        let level = &mut self.type_level;
        forget.extend(level.kept.of.keys().filter(|t| !old.contains(t)));
        level.kept.of.retain(|t, _| old.contains(t));
        for t in forget.into_iter().filter(|t| !had.contains(t)) {
            level.reduced.remove(&t);
        }
    }

    /// What deferred type `t` reduces to, unless that reports an error or is one.
    pub(super) fn reduces(&mut self, t: TyId) -> Option<TyId> {
        let before = self.diags.len();
        // (One that failed at a site is not reported there again.)
        let sites = self.type_level.failed_sites.len();
        let known = (sites > 0).then(|| self.type_level.failed_sites.clone());
        let r = self.reduce_op(t);
        if self.type_level.failed_sites.len() > sites {
            self.type_level.failed_sites = known.unwrap_or_default();
        }
        (self.diags.len() == before && !self.ty.has_error(r)).then_some(r)
    }

    /// Keeps the errors reduction `t` reported, those from `before` on in the diagnostics. One
    /// a nested reduction already keeps (or reported again) keeps its id: both report it.
    pub(super) fn keep_reduction_errors(&mut self, t: TyId, before: usize) {
        let list = self.next_place().0;
        let mut ids = vec![];
        for i in before.min(self.diags.len())..self.diags.len() {
            let d = &self.diags[i];
            if d.severity != Severity::Error {
                continue;
            }
            let i = (list, i);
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
            if at == UNKNOWN {
                // Loaded with a unit: found by content, the instantiation's label and note
                // aside, at a place no other kept error holds; it holds that place from now on.
                let e = &kept.errors[id as usize];
                let free = |j: &Place| kept.tag.get(j).is_none_or(|&o| o == id);
                let found = (self.placed_diags().into_iter())
                    .filter(|(j, _)| free(j))
                    .find(|(_, d)| d.message == e.message && starts_like(d, e))
                    .map(|(j, _)| j);
                if let Some(j) = found {
                    let kept = &mut self.type_level.kept;
                    kept.at[id as usize] = j;
                    kept.tag.insert(j, id);
                    continue;
                }
            } else if (self.placed_diags().iter())
                .any(|(p, d)| *p == at && kept.placed_at(at, d) == Some(id))
            {
                continue;
            }
            let i = self.next_place();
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
