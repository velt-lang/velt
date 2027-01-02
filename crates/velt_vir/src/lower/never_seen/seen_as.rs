//! An `Upcast` that makes nothing: the value is seen through another type (an object type that
//! differs in `readonly`, one whose functions take `never`, a container of one that extends the other).
//! Its boxes, and those it holds, were allocated at the type it had, and code that puts what it sees
//! into an `any` names the `any` table of the type it sees. So that counts as made
//! (`glue/vtable.rs` `note_made`), or the value would be held with a table nobody built.

use rustc_hash::FxHashSet;
use velt_sema::hir::{Def, TyId, TyKind};

use crate::lower::{Cx, FnLower};

impl FnLower<'_, '_> {
    /// The `Upcast` of a `from` to a `to` keeps the value as it is.
    pub(in crate::lower) fn seen_as(&mut self, from: TyId, to: TyId) {
        self.never_layout_stop(from, to);
        self.cx.note_proxy_cast(from, to);
        if !self.dead() {
            self.cx.note_seen_as(from, to);
        }
    }
}

impl Cx<'_> {
    /// Values made as a `from` are seen as a `to`: what `to` names and `from` doesn't, in the
    /// same place, counts as made.
    fn note_seen_as(&mut self, from: TyId, to: TyId) {
        #[cfg(test)]
        if crate::lower::SEEN_UNNOTED.with(|n| n.get()) {
            return;
        }
        // A class's bases are made where it is.
        if from == to || self.is_class(from) && self.self_and_bases(from).contains(&to) {
            return;
        }
        let mut seen = FxHashSet::default();
        let mut work = vec![(Some(from), to)];
        while let Some((from, to)) = work.pop() {
            if from == Some(to) || !seen.insert((from, to)) {
                continue;
            }
            // (A type of shared code may hold what stands for any.)
            if matches!(self.raw_kind(to), TyKind::Adt(..)) {
                self.note_made(to);
            }
            let of = self.parts_seen(to);
            let had = from.map(|f| self.parts_seen(f)).unwrap_or_default();
            // Of two that aren't made of the same parts, all of `to` is.
            let pairs = had.len() == of.len();
            work.extend((of.into_iter().enumerate()).map(|(i, t)| (pairs.then(|| had[i]), t)));
        }
    }

    /// The types of what a value of type `t` holds: its type arguments and its fields.
    fn parts_seen(&mut self, t: TyId) -> Vec<TyId> {
        match self.raw_kind(t).clone() {
            TyKind::Adt(d, args) => match self.hir.def(d) {
                Def::Adt(_) => [args, self.adt_field_tys(t)].concat(),
                _ => args,
            },
            TyKind::Tuple(parts) | TyKind::Dyn(_, parts) => parts,
            TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) => vec![e],
            TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => vec![a, b],
            TyKind::FnPtr { params, ret, .. } => [params, vec![ret]].concat(),
            _ => vec![],
        }
    }
}
