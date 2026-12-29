//! A function of the table lent to a pass that reads its body while it uses the context
//! ([`DefTable::lend`]).

use std::rc::Rc;

use super::{DefTable, Layer};
use crate::hir::{Def, DefId, FnDef};

/// A function lent to be read ([`DefTable::lend`]).
pub(crate) struct Lent(Held);

/// (One at a time, on the stack: a box would cost more than its room.)
#[allow(clippy::large_enum_variant)]
enum Held {
    Own(Def),
    /// In one of `_layers`, which are never written (`Slots::seal`) and are there as long as this is.
    Shared {
        f: std::ptr::NonNull<FnDef>,
        _layers: Rc<Layer<Option<Def>>>,
    },
}

impl std::ops::Deref for Lent {
    type Target = FnDef;

    #[inline]
    fn deref(&self) -> &FnDef {
        match &self.0 {
            Held::Own(Def::Fn(f)) => f,
            Held::Own(_) => unreachable!("ICE: only a function is lent"),
            // SAFETY: a filled slot of a sealed layer stays where it is, unwritten, while the
            // layer lives, and this holds the layer.
            Held::Shared { f, .. } => unsafe { f.as_ref() },
        }
    }
}

impl DefTable<Option<Def>> {
    /// Function `d` to read while the context is used otherwise. One all copies share is read where
    /// it is, and stays unwritten; the table's own is taken out until [`DefTable::give`], as
    /// [`DefTable::lift`] does. Nothing may ask the table for `d` meanwhile.
    pub(crate) fn lend(&mut self, d: DefId) -> Option<Lent> {
        let i = d.0 as usize;
        if self.items.get(i).is_none() {
            if let Some(x) = self.under(i) {
                let Some(Def::Fn(f)) = x else { return None };
                let f = std::ptr::NonNull::from(f);
                let _layers = self.under.clone().expect("ICE: a shared table");
                #[cfg(debug_assertions)]
                self.lent.borrow_mut().push(d.0);
                return Some(Lent(Held::Shared { f, _layers }));
            }
        }
        if !matches!(self.at(i), Some(Def::Fn(_))) {
            return None;
        }
        let def = self.at_mut(i).take();
        def.map(|def| Lent(Held::Own(def)))
    }

    /// Function `d` back, which [`DefTable::lend`] gave.
    pub(crate) fn give(&mut self, d: DefId, lent: Lent) {
        match lent.0 {
            Held::Own(def) => *self.at_mut(d.0 as usize) = Some(def),
            Held::Shared { .. } => {
                #[cfg(debug_assertions)]
                self.lent.borrow_mut().retain(|l| *l != d.0);
            }
        }
    }
}
