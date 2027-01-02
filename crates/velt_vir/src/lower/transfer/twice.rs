//! Whether a value may reach one object twice (`p.first === p.list[0]`): a deep copy of it needs the
//! transfer map then, so that the object is one in the copy too, as JavaScript's structured clone
//! makes it. Most types can't: every object type is reached by one path, and through no list. Nor can
//! a type whose objects nothing in the program shares (`Cx::counted`). Those are copied without a map.
//!
//! A function, a promise and a `shared` value are left out: a copy refers to the same one.

use rustc_hash::FxHashSet;
use velt_sema::hir::{DefId, TyId, TyKind};

use crate::lower::{Cx, FnLower};

/// An object as a value's type tells it: any class of a hierarchy is one.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Object {
    Class(DefId),
    Other(TyId),
}

/// One question, by what this pass counts or (`all`) as if every object could be shared.
struct Walk {
    all: bool,
    met: FxHashSet<Object>,
    /// Types that lead to no object another path could share.
    clear: FxHashSet<TyId>,
}

impl FnLower<'_, '_> {
    /// May the value of type `ty` that is copied here reach one object twice? A type for which this
    /// turns on what the program shares is recorded as transferred, so that the next pass knows
    /// it (`root_transfers`).
    pub(super) fn copies_twice(&mut self, ty: TyId) -> bool {
        if !self.cx.meets_twice(ty, true) {
            return false;
        }
        self.cx.note_transfer(ty);
        self.cx.meets_twice(ty, false)
    }
}

impl Cx<'_> {
    /// (Asked of types that can't hold a cycle, `may_cycle`: the walk ends.)
    fn meets_twice(&mut self, t: TyId, all: bool) -> bool {
        let mut walk = Walk {
            all,
            met: FxHashSet::default(),
            clear: FxHashSet::default(),
        };
        self.twice_in(t, false, &mut walk)
    }

    /// `many`: an element, of which there may be several.
    fn twice_in(&mut self, t: TyId, many: bool, walk: &mut Walk) -> bool {
        if walk.clear.contains(&t) {
            return false;
        }
        let object = match self.kind(t) {
            TyKind::Adt(d, _) if self.is_class(t) => Some(Object::Class(self.class_root(d))),
            TyKind::Adt(..) | TyKind::Tuple(_) if !self.value_struct(t) => Some(Object::Other(t)),
            TyKind::Array(_) => Some(Object::Other(t)),
            _ => None,
        };
        let before = walk.met.len();
        if let Some(object) = object.filter(|_| walk.all || self.counted(t)) {
            if many || !walk.met.insert(object) {
                return true;
            }
        }
        let found = match self.kind(t) {
            _ if self.is_dynamic(t) => true,
            TyKind::Closure(_) | TyKind::FnPtr { .. } => false,
            TyKind::Shared(_) | TyKind::Promise(..) => false,
            TyKind::Dyn(d, _) if self.hir.function() == Some(d) => false,
            TyKind::Dyn(d, _) => match self.implementor_tys(d) {
                Some(tys) => self.twice_in_one_of(tys, many, walk),
                None => true,
            },
            TyKind::Array(e) => self.twice_in(e, true, walk),
            TyKind::Map(k, v) => self.twice_in(k, true, walk) || self.twice_in(v, true, walk),
            TyKind::Adt(d, _) if self.is_class(t) && self.has_subclasses(d) => {
                self.parts_twice(t, many, walk)
                    || match self.subclass_tys(d) {
                        Some(tys) => self.subclasses_twice(tys, many, walk),
                        None => true,
                    }
            }
            _ => self.parts_twice(t, many, walk),
        };
        if !found && walk.met.len() == before {
            walk.clear.insert(t);
        }
        found
    }

    fn parts_twice(&mut self, t: TyId, many: bool, walk: &mut Walk) -> bool {
        (self.part_types(t).into_iter()).any(|p| self.twice_in(p, many, walk))
    }

    /// The parts of an object of one of the classes `tys`, or of one that extends it.
    fn subclasses_twice(&mut self, mut tys: Vec<TyId>, many: bool, walk: &mut Walk) -> bool {
        while let Some(t) = tys.pop() {
            if let TyKind::Adt(d, _) = self.kind(t) {
                match self.subclass_tys(d) {
                    Some(more) => tys.extend(more),
                    None => return true,
                }
            }
            if self.parts_twice(t, many, walk) {
                return true;
            }
        }
        false
    }

    /// A value of one of the types `tys`, not of several.
    fn twice_in_one_of(&mut self, tys: Vec<TyId>, many: bool, walk: &mut Walk) -> bool {
        let before = walk.met.clone();
        let mut met = before.clone();
        for t in tys {
            walk.met.clone_from(&before);
            if self.twice_in(t, many, walk) {
                return true;
            }
            met.extend(walk.met.iter().copied());
        }
        walk.met = met;
        false
    }
}
