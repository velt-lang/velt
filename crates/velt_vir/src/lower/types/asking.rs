//! Questions about types (`Cx::asking`). `Cx::canon` keeps what it makes of a type, with the shapes it meets on the
//! way. A question may meet a type that can't be reduced (`Cx::unreduced`), where `()` stands for a part of it; that
//! is no error, and must not stay: code that has the type gets its error, and no other code does. So while something
//! is asked, what is kept is noted, and taken back if that happened.

use velt_sema::hir::TyId;

use super::{AnonShapes, ShapeField};
use crate::lower::Cx;

/// What is kept of types while something is asked.
#[derive(Default)]
pub(in crate::lower) struct Asked {
    /// How many questions are being asked, one within another.
    open: u32,
    kept: Vec<Kept>,
}

enum Kept {
    Canon(TyId),
    Shape(Vec<ShapeField>),
    Recursive(Vec<ShapeField>),
    Union(Vec<TyId>),
}

impl Cx<'_> {
    /// `look`, which only asks: for a table of the program or about a type, not for code.
    pub(in crate::lower) fn asking<T>(&mut self, look: impl FnOnce(&mut Self) -> T) -> T {
        let (errors, kept) = (self.unreduced.len(), self.asked.kept.len());
        self.asked.open += 1;
        let out = look(self);
        self.asked.open -= 1;
        if self.unreduced.len() > errors {
            self.unreduced.truncate(errors);
            for k in self.asked.kept.drain(kept..) {
                self.anon.take_back(k);
            }
        }
        if self.asked.open == 0 {
            self.asked.kept.clear();
        }
        out
    }

    /// Keeps `answer` as the canonical type of `t`.
    pub(in crate::lower) fn keep_canon(&mut self, t: TyId, answer: TyId) {
        if self.asked.open > 0 {
            self.asked.kept.push(Kept::Canon(t));
        }
        self.anon.memo.insert(t, answer);
    }

    /// The type `t` for itself while its parts are made canonical, if it has no answer.
    pub(in crate::lower) fn keep_as_itself(&mut self, t: TyId) {
        if self.anon.memo.get(t).is_none() {
            self.keep_canon(t, t);
        }
    }

    /// The type of the shape `key`: the one kept, or from now on `t`.
    pub(in crate::lower) fn type_of_shape(&mut self, key: Vec<ShapeField>, t: TyId) -> TyId {
        if let Some(&known) = self.anon.reps.get(&key) {
            return known;
        }
        if self.asked.open > 0 {
            self.asked.kept.push(Kept::Shape(key.clone()));
        }
        self.anon.reps.insert(key, t);
        t
    }

    /// The same of an instance that reaches itself.
    pub(in crate::lower) fn type_of_recursive_shape(
        &mut self,
        key: Vec<ShapeField>,
        t: TyId,
    ) -> TyId {
        if let Some(&known) = self.anon.recursive_shapes.get(&key) {
            return known;
        }
        if self.asked.open > 0 {
            self.asked.kept.push(Kept::Recursive(key.clone()));
        }
        self.anon.recursive_shapes.insert(key, t);
        t
    }

    /// The same of a union, by its members.
    pub(in crate::lower) fn type_of_members(&mut self, members: Vec<TyId>, t: TyId) -> TyId {
        if let Some(&known) = self.anon.union_reps.get(&members) {
            return known;
        }
        if self.asked.open > 0 {
            self.asked.kept.push(Kept::Union(members.clone()));
        }
        self.anon.union_reps.insert(members, t);
        t
    }
}

impl AnonShapes {
    fn take_back(&mut self, kept: Kept) {
        match kept {
            Kept::Canon(t) => self.memo.forget(t),
            Kept::Shape(key) => drop(self.reps.remove(&key)),
            Kept::Recursive(key) => drop(self.recursive_shapes.remove(&key)),
            Kept::Union(members) => drop(self.union_reps.remove(&members)),
        }
    }
}
