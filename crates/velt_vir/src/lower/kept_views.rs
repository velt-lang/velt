//! What a save that adds or takes out types changes of the views the program has of its objects
//! (`hir::Program::object_views`), for the functions that aren't lowered again.
//!
//! Every list of them names the type an object is viewed at, and a conversion to that type asks which types'
//! objects may be viewed there (any_view.rs, any_kept.rs). Who asked is lowered again where the answer is another
//! (`About::Views`).

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, TyId};

use super::super::record::between;
use super::{About, Cx};

/// The pairs one of `was` and `now` alone has.
fn differ(was: &[(TyId, TyId)], now: &[(TyId, TyId)]) -> Vec<(TyId, TyId)> {
    let [a, b] = [was, now].map(|l| l.iter().copied().collect::<FxHashSet<_>>());
    a.symmetric_difference(&b).copied().collect()
}

impl Cx<'_> {
    /// The types that objects of others than in `old` are viewed at; why the program is lowered whole for it.
    pub(super) fn other_views(&mut self, old: &hir::Program) -> Result<Vec<About>, String> {
        let now = &self.hir.program(between()).object_views;
        let was = &old.object_views;
        let first = |a: bool, b: bool| a != b;
        if first(was.pairs.is_empty(), now.pairs.is_empty())
            || first(was.walked.is_empty(), now.walked.is_empty())
            || was.anywhere != now.anywhere
        {
            return Err("the edit changes whether the program views objects as other types".into());
        }
        if was.tested != now.tested || was.proxied_tags != now.proxied_tags {
            return Err(
                "the edit changes which writes to an object another type is tested for".into(),
            );
        }
        let mut at: FxHashSet<TyId> = FxHashSet::default();
        at.extend(differ(&was.pairs, &now.pairs).into_iter().map(|p| p.1));
        at.extend(differ(&was.unkept, &now.unkept).into_iter().map(|p| p.1));
        let [a, b] =
            [&was.uncopied, &now.uncopied].map(|l| l.iter().copied().collect::<FxHashSet<_>>());
        at.extend(a.symmetric_difference(&b));
        if was.walked != now.walked {
            at.extend(was.walked.iter().chain(&now.walked).map(|(_, t, _)| *t));
            self.walked = None;
        }
        let at: FxHashSet<TyId> = at.into_iter().map(|t| self.canon(t)).collect();
        Ok(at.into_iter().map(About::Views).collect())
    }
}
