//! Numbers for what names types, the same in a kept check and in its reload ([`super::kept`]).
//!
//! Both have the types of the kept context, each with its number. The passes after it make more, and a reload,
//! which asks some of them about the edited functions alone, makes them in another order: with one of those in
//! it, a number says nothing, and no answer is kept.

use std::cell::Cell;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use crate::hir::{DefId, TyId};
use crate::units::codec::content_of;

pub(super) struct Names {
    /// How many types the kept context has.
    kept: usize,
    late: Cell<bool>,
}

impl Names {
    pub(super) fn of(kept: usize) -> Names {
        Names {
            kept,
            late: Cell::new(false),
        }
    }

    pub(super) fn kept(&self) -> usize {
        self.kept
    }

    /// Was one of the types asked about made after the kept context?
    pub(super) fn late(&self) -> bool {
        self.late.get()
    }

    /// The number of `t`.
    pub(super) fn ty(&self, t: TyId) -> u32 {
        if t.0 as usize >= self.kept {
            self.late.set(true);
        }
        t.0
    }

    /// A number for what is in `of`, in whatever order and however often.
    pub(super) fn set<T: Named>(&self, of: &[T]) -> u64 {
        let mut each: Vec<u64> = (of.iter())
            .map(|x| {
                let mut s = DefaultHasher::new();
                x.name(self, &mut s);
                s.finish()
            })
            .collect();
        each.sort_unstable();
        each.dedup();
        content_of(&each)
    }
}

/// What has a number by [`Names`].
pub(super) trait Named {
    fn name(&self, names: &Names, s: &mut DefaultHasher);
}

impl Named for TyId {
    fn name(&self, names: &Names, s: &mut DefaultHasher) {
        names.ty(*self).hash(s);
    }
}

macro_rules! by_itself {
    ($($t:ty)*) => {$(
        impl Named for $t {
            fn name(&self, _: &Names, s: &mut DefaultHasher) {
                self.hash(s);
            }
        }
    )*};
}
by_itself!(DefId String bool u32);

impl<T: Named> Named for Option<T> {
    fn name(&self, names: &Names, s: &mut DefaultHasher) {
        self.is_some().hash(s);
        if let Some(x) = self {
            x.name(names, s);
        }
    }
}

impl<A: Named, B: Named> Named for (A, B) {
    fn name(&self, names: &Names, s: &mut DefaultHasher) {
        self.0.name(names, s);
        self.1.name(names, s);
    }
}

impl<A: Named, B: Named, C: Named> Named for (A, B, C) {
    fn name(&self, names: &Names, s: &mut DefaultHasher) {
        self.0.name(names, s);
        self.1.name(names, s);
        self.2.name(names, s);
    }
}
