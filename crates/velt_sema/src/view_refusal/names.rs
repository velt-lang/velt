//! Numbers for what names types, the same in a kept check and in its reload ([`super::kept`]).
//!
//! Both have the types of the kept context, each with its number. The passes after it make more, and a reload,
//! which asks some of them about the edited functions alone, may make others, or in another order: a number
//! says something only up to where the types of both are the same. So the highest one asked about is kept.

use std::cell::Cell;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use crate::hir::{DefId, TyId};
use crate::units::codec::content_of;

#[derive(Default)]
pub(super) struct Names {
    /// One past the highest number asked about.
    end: Cell<usize>,
}

impl Names {
    /// How many types there have to be for each asked about to be one of them.
    pub(super) fn end(&self) -> usize {
        self.end.get()
    }

    /// The number of `t`.
    pub(super) fn ty(&self, t: TyId) -> u32 {
        self.end.set(self.end.get().max(t.0 as usize + 1));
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
