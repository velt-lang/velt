//! The table of the program's definitions: what only it is asked.

use std::panic::Location;

use super::{violation, DefTable};

impl DefTable<Option<crate::hir::Def>> {
    /// Every definition there is to write, with its index: [`DefTable::iter_mut`] without those marked
    /// absent ([`DefTable::mark_absent`]), which would each get room of its own.
    #[track_caller]
    pub(crate) fn present_mut(
        &mut self,
    ) -> impl Iterator<Item = (usize, &mut Option<crate::hir::Def>)> {
        if self.frozen_below > 0 {
            violation(Location::caller());
        }
        self.kept.get_mut().scans.clear();
        self.decode_all();
        self.items.own_mut()
    }

    /// The definitions, for `hir::Program`: every entry is filled.
    pub(crate) fn into_program(self) -> crate::hir::Defs {
        self.decode_all();
        let (kept, at) = self.items.into_own(crate::hir::ABSENT);
        let kept: Vec<crate::hir::Def> = (kept.into_iter())
            .map(|d| d.expect("ICE: definition left unfilled without an error"))
            .collect();
        match at {
            Some(at) => crate::hir::Defs::with_absent(kept, at),
            None => kept.into(),
        }
    }

    /// Definition `i` taken out to be read while the rest of the context is changed; the caller
    /// gives it back as it was ([`DefTable::give_back`]), so this is no write of a frozen entry.
    pub(crate) fn lift(&mut self, i: usize) -> Option<crate::hir::Def> {
        self.at_mut(i).take()
    }

    /// Put back definition `i`, which [`DefTable::lift`] took out.
    pub(crate) fn give_back(&mut self, i: usize, def: crate::hir::Def) {
        *self.at_mut(i) = Some(def);
    }

    /// Mark every entry not decoded yet absent, without decoding it: the std definitions a
    /// check by units that nothing lowers never read (`CheckOptions::check_only`), which the
    /// passes over every definition after the bodies would otherwise decode.
    pub(crate) fn absent_unread(&mut self) {
        if self.lazy.is_none() || self.items.full() {
            return;
        }
        for i in 0..self.items.len() {
            if self.items.get(i).or_else(|| self.under(i)).is_none() {
                // SAFETY: a `Def` holds no borrow.
                unsafe { self.items.put_common(i, || Some(crate::hir::Def::Absent)) };
            }
        }
    }

    /// Take the code out of every function, for a check whose program nothing lowers. It is not
    /// freed: the command ends with the check.
    pub(crate) fn leave_out_code(&mut self) {
        for i in 0..self.items.len() {
            if self.items.get(i).is_none() && self.under(i).is_some() {
                self.fill(i);
            }
            // (Asked first: to write an absent one would give it a value of its own.)
            if !matches!(self.items.get(i), Some(Some(crate::hir::Def::Fn(_)))) {
                continue;
            }
            if let Some(Some(crate::hir::Def::Fn(f))) = self.items.get_mut(i) {
                std::mem::forget(std::mem::take(&mut f.body.block.stmts));
                std::mem::forget(f.body.block.value.take());
            }
        }
    }

    /// The name of function `i`, read alone where the entry isn't decoded: it comes first in it.
    /// `None` for what is no function with a body.
    pub(crate) fn fn_name(&self, i: usize) -> Option<String> {
        if let Some(def) = self.items.get(i).or_else(|| self.under(i)) {
            return match def {
                Some(crate::hir::Def::Fn(f)) => Some(f.name.clone()),
                _ => None,
            };
        }
        let lazy = self.lazy.as_ref()?;
        crate::units::codec::fn_name(&lazy.src, lazy.range(i))
    }

    /// Mark entry `i` absent (`hir::Def::Absent`), without decoding it: a build by units' std
    /// definition of a module the program doesn't load (`finalize::mark_absent`). One decoded
    /// already is marked too: which are depends on whether std's unit was just checked or loaded
    /// from disk.
    pub(crate) fn mark_absent(&mut self, i: usize) {
        self.written(i);
        // SAFETY: a `Def` holds no borrow, so `Some(Def::Absent)` is valid for the type the table
        // was made with.
        unsafe { self.items.put_common(i, || Some(crate::hir::Def::Absent)) };
    }
}
