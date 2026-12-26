//! A field read through a view (any_view.rs) of an object of a type the program has a view of at
//! this one (`Program::object_views`): where the object has that very field, of the same type, it
//! is loaded from the object, as from one that is no view, without the read by name through
//! `any`, the box of its answer and the check of its type. A write of one goes the same way.

use velt_sema::hir::{self, TyId, TyKind};

use crate::lower::operand::proj;
use crate::lower::{Cx, FnLower};
use crate::vir::{BinOp, BlockId, Operand, Place, Proj, Rvalue, Ty};

/// The most object types told apart at one read; the objects of others are read by name.
const TYPES: usize = 4;

impl Cx<'_> {
    /// The types of the objects that a view at `bty` may be of and that have the field `name` as
    /// `bty` has it, of type `fty`: one every object of the type has, no accessor. Each with the
    /// index of the field.
    fn viewed_fields(&mut self, bty: TyId, name: &str, fty: TyId) -> Vec<(TyId, u32)> {
        let to = self.canon(bty);
        let from = crate::lower::record::answer("viewed_types", to, |o| {
            let mut pairs = self.object_view_pairs(o);
            pairs.retain(|p| p.1 == to);
            let mut from: Vec<TyId> = pairs.into_iter().map(|p| p.0).collect();
            from.sort_unstable();
            from.dedup();
            from
        });
        let mut out = vec![];
        for s in from {
            let TyKind::Adt(d, _) = self.kind(s) else {
                continue;
            };
            let a = self.adt_def(d);
            if a.kind != hir::AdtKind::Anon || !self.boxed(s) {
                continue;
            }
            let Some(i) = a.fields.iter().position(|f| f.name == name) else {
                continue;
            };
            let f = &a.fields[i];
            if f.optional || f.presence || f.cell || f.weak {
                continue;
            }
            let have = self.member_ty(s, i as u32);
            if self.canon(have) == self.canon(fty) {
                out.push((s, i as u32));
            }
        }
        out.truncate(TYPES);
        out
    }
}

impl FnLower<'_, '_> {
    /// In a read of the field `name` (of type `fty`) of the `Proxy` at `u` (untagged), of the
    /// proxiable type `bty`: through a view of an object of a type known to have it (module docs)
    /// the field is loaded into `out`, borrowed from the object as the field of any object is, and
    /// on to the block returned; anything else goes on in the current block. `None` where no such
    /// object is known.
    pub(in crate::lower) fn view_field_read(
        &mut self,
        u: &Operand,
        bty: TyId,
        (name, fty): (&str, TyId),
        out: &Place,
    ) -> Option<BlockId> {
        let known = self.viewed_fields(bty, name, fty);
        self.viewed_object(u, &known, |lw, at| {
            lw.assign(out.clone(), Rvalue::Use(Operand::Copy(at)));
        })
    }

    /// [`Self::view_field_read`] for a write of the owned `v` to the field `index` of `bty`, at
    /// `place` in the program.
    pub(in crate::lower) fn view_field_write(
        &mut self,
        u: &Operand,
        (bty, index): (TyId, u32),
        place: &hir::Expr,
        v: &Operand,
    ) -> Option<BlockId> {
        let TyKind::Adt(d, _) = self.cx.kind(bty) else {
            return None;
        };
        let f = &self.cx.adt_def(d).fields[index as usize];
        // One a write also makes present, or that is held elsewhere.
        if f.optional || f.presence || f.cell || f.weak {
            return None;
        }
        let (name, fty) = self.proxy_field(bty, index);
        let mut known = self.viewed_fields(bty, &name, fty);
        // An object that may be frozen refuses the write where it is one by name (any_set.rs).
        known.retain(|&(s, _)| !self.cx.freezable(s));
        let drops = self.cx.needs_drop(fty);
        self.viewed_object(u, &known, |lw, at| {
            lw.store_assigned(place, at, v.clone(), fty, true, drops);
        })
    }

    /// [`Cx::viewed_fields`], none where a property defined on an object may answer for its field.
    fn viewed_fields(&mut self, bty: TyId, name: &str, fty: TyId) -> Vec<(TyId, u32)> {
        if self.added_props() || self.cx.is_class(bty) || self.cx.view_fn().is_none() {
            return vec![];
        }
        let mut known = self.cx.viewed_fields(bty, name, fty);
        known.retain(|&(s, _)| match self.cx.kind(s) {
            TyKind::Adt(d, _) => self.dyn_members_of(d).iter().all(|m| m.name != name),
            _ => false,
        });
        known
    }

    /// Where the `Proxy` at `u` is a view of an object of a type of `known`, `each` with the place
    /// of the field in it, and on to the block returned; anything else goes on in the current
    /// block. `None` where `known` is empty.
    fn viewed_object(
        &mut self,
        u: &Operand,
        known: &[(TyId, u32)],
        mut each: impl FnMut(&mut Self, Place),
    ) -> Option<BlockId> {
        if known.is_empty() {
            return None;
        }
        let (pd, pty) = self.proxy_def();
        let is = self.proxy_hot_place(u, pty, self.proxy_field_index(pd, "#view"));
        let (view, slow, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(Operand::Copy(is), view, slow);
        self.switch_to(view);
        let i = self.proxy_field_index(pd, "#target");
        let target = self.proxy_hot_place(u, pty, i);
        let word = |k: u32| Operand::Copy(proj(&target, Proj::Field(k)));
        let (data, table) = (word(0), word(1));
        for &(s, i) in known {
            let of = self.extra_table(s);
            let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, table.clone(), of));
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(is, yes, no);
            self.switch_to(yes);
            let at = self.proxy_hot_place(&data, s, i);
            each(self, at);
            self.goto(done);
            self.switch_to(no);
        }
        self.goto(slow);
        self.switch_to(slow);
        Some(done)
    }
}
