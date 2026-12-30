//! Elements of a `[X, ...A]` value (`TyOp::TupleRest`, #943, #4996) in a generic body
//! instantiated with a union `A` of tuples: TypeScript distributes the spread, so the value's
//! type is a union of tuples (`[X, P] | [X, P, Q]`), an enum here. Sema reads an element before
//! the spread as `Field`, at the same index in every member, with the prefix's type in all of
//! them. Its place is reached through the member the value holds: a switch over the members
//! takes the address of that member's field, and the place is the pointer's target, so reads,
//! writes (`t[0] = v`, `t[0] += v`) and writes into the element (`t[0].push(x)`) all reach the
//! value itself. (`t.length` goes through an `any`, which unpacks the union into its member,
//! adt.rs.)

use std::collections::VecDeque;

use velt_sema::hir::{self, TyId, TyKind, UseMode};

use super::async_fn::BoxHold;
use super::FnLower;
use crate::vir::{Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// The concrete type of `base` when it is a `[X, ...A]` instantiated as a union of tuples.
    pub(super) fn tuple_rest_union(&mut self, base: &hir::Expr) -> Option<TyId> {
        if !matches!(
            self.cx.kind(base.ty),
            TyKind::Op(hir::TyOp::TupleRest(_), _)
        ) {
            return None;
        }
        let bty = self.sub(base.ty);
        self.cx.is_union(bty).then_some(bty)
    }

    /// `base.index` as a value used in `mode`, on a union-of-tuples `base` (module docs): copied
    /// out of the member in each arm of the switch (no address taken, so the value stays in
    /// registers), and shared for a move (other code may go on reading the tuple). `None` for
    /// another base.
    pub(super) fn tuple_rest_union_field(
        &mut self,
        base: &hir::Expr,
        index: u32,
        mode: UseMode,
    ) -> Option<Operand> {
        let bty = self.tuple_rest_union(base)?;
        // A read's flag for the owner write it follows (`field_expr_untested` takes it too).
        self.owner_write = false;
        let v = self.projection_base(base, BoxHold::No);
        if self.dead() {
            return Some(super::unit());
        }
        let bp = self.place_of(v, bty);
        let (fty, vt) = self.union_element_ty(bty, index);
        let out = Place::local(self.temp(vt));
        // Assigned on every path: the switch over the members has a default edge.
        let zero = self.zero_value(vt);
        self.assign(out.clone(), Rvalue::Use(zero));
        self.for_each_variant_total(&bp, bty, |lw, _, parts| {
            if let [(pp, pt)] = parts.as_slice() {
                let fp = lw.field_place(pp, *pt, index);
                lw.assign(out.clone(), Rvalue::Use(Operand::Copy(fp)));
            }
        });
        let v = Operand::Copy(out);
        Some(match mode {
            UseMode::Move => {
                let s = self.share_value(v, fty);
                self.own_value(s, fty)
            }
            _ => v,
        })
    }

    /// The place of `e` (`base.index`) on a union-of-tuples `base`, as a store's target or on
    /// the way to a part of it (`place_expr_with`).
    pub(super) fn tuple_rest_union_place(
        &mut self,
        e: &hir::Expr,
        pre: &mut VecDeque<Operand>,
    ) -> Place {
        let hir::ExprKind::Field { base, index, .. } = &e.kind else {
            super::ice("a union tuple's place that is no field")
        };
        let index = *index;
        // A store's own target (`assign_expr` sets it): nothing to test or read there.
        let store = self.unset_exempt.take_if(|s| *s == e.span).is_some();
        let bty = (self.tuple_rest_union(base)).unwrap_or_else(|| super::ice("no union of tuples"));
        // Written in place, as a plain tuple's field place notes it (boxing/tuples.rs): each
        // member's tuple type is boxed, so a union made of a caller's tuple holds that tuple,
        // and the write reaches it.
        for m in self.union_members(bty) {
            self.cx.note_tuple_write(m);
        }
        let bp = self.place_expr_with(base, pre);
        let barrier = !self.captured_root(base);
        self.union_field_target(&bp, bty, index, barrier, store)
    }

    /// The place of field `index` of the member union `bty` at `bp` holds, and its type: the
    /// target of a pointer each member's arm sets to its own field. With `barrier` (a place
    /// formed as a store's target, or on the way to one), each arm writes back what a tuple view
    /// or lock of its member needs, as `place_expr_with` does for one tuple.
    /// `store`: the place is the one stored to ([`Self::field_target`]).
    fn union_field_target(
        &mut self,
        bp: &Place,
        bty: TyId,
        index: u32,
        barrier: bool,
        store: bool,
    ) -> Place {
        let (_, vt) = self.union_element_ty(bty, index);
        let at = Place::local(self.temp(Ty::Ptr));
        // Assigned on every path: the switch over the members has a default edge.
        let null = self.zero_value(Ty::Ptr);
        self.assign(at.clone(), Rvalue::Use(null));
        self.for_each_variant_total(bp, bty, |lw, _, parts| {
            if let [(pp, pt)] = parts.as_slice() {
                let fp = lw.field_target(pp, *pt, index, barrier, store);
                let a = lw.addr(fp);
                lw.assign(at.clone(), Rvalue::Use(a));
            }
        });
        Place {
            local: at.local,
            proj: [Proj::Deref(vt)].into(),
        }
    }

    /// The type of element `index` of union-of-tuples `bty` (the same in every member: it is
    /// before the spread), and its VIR type.
    fn union_element_ty(&mut self, bty: TyId, index: u32) -> (TyId, Ty) {
        let first = self.union_members(bty).first().copied();
        let first = first.unwrap_or_else(|| super::ice("a union of tuples without members"));
        let fty = self.cx.member_ty(first, index);
        (fty, self.cx.ty(fty))
    }
}
