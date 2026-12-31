//! Numbers for what names types that mean the same in a kept check and in its reload ([`super::kept`]).
//!
//! Both have the types of the kept context, each with its number. The passes after it make more, and a reload,
//! which asks some of them about the edited functions alone, makes others and in another order: such a type goes
//! by what it is made of.

use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};
use crate::types::map_children;
use crate::units::codec::content_of;

pub(super) struct Names {
    /// How many types the kept context has.
    kept: usize,
    made: RefCell<FxHashMap<TyId, u64>>,
}

impl Names {
    pub(super) fn of(kept: usize) -> Names {
        Names {
            kept,
            made: Default::default(),
        }
    }

    /// The number of `t`: its own, or one of what it is made of.
    pub(super) fn ty(&self, cx: &Ctx, t: TyId) -> u64 {
        if (t.0 as usize) < self.kept {
            return u64::from(t.0);
        }
        if let Some(&known) = self.made.borrow().get(&t) {
            return known;
        }
        let mut parts = vec![];
        let shape = map_children(cx.ty.table.kind(t), &mut |x| {
            parts.push(x);
            cx.ty.never
        });
        let mut s = DefaultHasher::new();
        content_of(&shape).hash(&mut s);
        for part in parts {
            self.ty(cx, part).hash(&mut s);
        }
        // (No type's own number is as high.)
        let made = s.finish() | 1 << 63;
        self.made.borrow_mut().insert(t, made);
        made
    }

    /// A number for what is in `of`, in whatever order and however often.
    pub(super) fn set<T: Named>(&self, cx: &Ctx, of: &[T]) -> u64 {
        let mut each: Vec<u64> = (of.iter())
            .map(|x| {
                let mut s = DefaultHasher::new();
                x.name(self, cx, &mut s);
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
    fn name(&self, names: &Names, cx: &Ctx, s: &mut DefaultHasher);
}

impl Named for TyId {
    fn name(&self, names: &Names, cx: &Ctx, s: &mut DefaultHasher) {
        names.ty(cx, *self).hash(s);
    }
}

macro_rules! by_itself {
    ($($t:ty)*) => {$(
        impl Named for $t {
            fn name(&self, _: &Names, _: &Ctx, s: &mut DefaultHasher) {
                self.hash(s);
            }
        }
    )*};
}
by_itself!(DefId String bool u32);

impl<T: Named> Named for Option<T> {
    fn name(&self, names: &Names, cx: &Ctx, s: &mut DefaultHasher) {
        self.is_some().hash(s);
        if let Some(x) = self {
            x.name(names, cx, s);
        }
    }
}

impl<A: Named, B: Named> Named for (A, B) {
    fn name(&self, names: &Names, cx: &Ctx, s: &mut DefaultHasher) {
        self.0.name(names, cx, s);
        self.1.name(names, cx, s);
    }
}

impl<A: Named, B: Named, C: Named> Named for (A, B, C) {
    fn name(&self, names: &Names, cx: &Ctx, s: &mut DefaultHasher) {
        self.0.name(names, cx, s);
        self.1.name(names, cx, s);
        self.2.name(names, cx, s);
    }
}

/// `self` with each type in it another.
pub(super) trait Mapped: Sized {
    fn mapped(&self, f: &mut dyn FnMut(TyId) -> TyId) -> Self;
}

impl Mapped for TyId {
    fn mapped(&self, f: &mut dyn FnMut(TyId) -> TyId) -> Self {
        f(*self)
    }
}

macro_rules! has_no_type {
    ($($t:ty)*) => {$(
        impl Mapped for $t {
            fn mapped(&self, _: &mut dyn FnMut(TyId) -> TyId) -> Self {
                self.clone()
            }
        }
    )*};
}
has_no_type!(String bool u32);

impl<T: Mapped> Mapped for Option<T> {
    fn mapped(&self, f: &mut dyn FnMut(TyId) -> TyId) -> Self {
        self.as_ref().map(|x| x.mapped(f))
    }
}

impl<T: Mapped> Mapped for Vec<T> {
    fn mapped(&self, f: &mut dyn FnMut(TyId) -> TyId) -> Self {
        self.iter().map(|x| x.mapped(f)).collect()
    }
}

impl<A: Mapped, B: Mapped> Mapped for (A, B) {
    fn mapped(&self, f: &mut dyn FnMut(TyId) -> TyId) -> Self {
        (self.0.mapped(f), self.1.mapped(f))
    }
}

impl<A: Mapped, B: Mapped, C: Mapped> Mapped for (A, B, C) {
    fn mapped(&self, f: &mut dyn FnMut(TyId) -> TyId) -> Self {
        (self.0.mapped(f), self.1.mapped(f), self.2.mapped(f))
    }
}

/// The types of a kept answer that the kept context doesn't have, to be made again in a reload.
#[derive(Default)]
pub(super) struct Made(FxHashMap<TyId, TyKind>);

impl Made {
    /// Notes `t` and what it is made of, where the first `kept` types don't have it.
    pub(super) fn note(&mut self, cx: &Ctx, kept: usize, t: TyId) {
        if (t.0 as usize) < kept || self.0.contains_key(&t) {
            return;
        }
        let kind = cx.ty.table.kind(t).clone();
        let mut parts = vec![];
        map_children(&kind, &mut |x| {
            parts.push(x);
            x
        });
        self.0.insert(t, kind);
        for part in parts {
            self.note(cx, kept, part);
        }
    }

    /// `t` of the kept check in the reload `cx`.
    pub(super) fn here(&self, cx: &mut Ctx, t: TyId) -> TyId {
        let Some(kind) = self.0.get(&t) else {
            return t;
        };
        let kind = map_children(kind, &mut |x| self.here(cx, x));
        cx.ty.intern(kind)
    }
}
