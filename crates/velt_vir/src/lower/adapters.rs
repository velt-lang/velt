//! Interface adapters (hir_encodings.md "Interface adapters"): a value of `I<A>` converted to
//! `I<B>` is a counted `<I> adapter` struct wrapping the original interface value. In Node the
//! two are one object, so what tells objects apart looks through the adapter at the value it
//! wraps: `===` (same.rs), the hash of a `Set` / `Map` key (glue/eq.rs), `instanceof` and the
//! downcast after it (class_test.rs); and a conversion to `any`, `unknown` or `object` holds
//! the wrapped value itself (any.rs `make_dyn_any`), so dynamic values never hold an adapter.
//!
//! An adapter's table says `ASK_INNER` in its class id word (glue/vtable.rs), and its data
//! pointer points at the struct, whose one field is the wrapped interface value. A program
//! without adapters compiles as before.

use velt_sema::hir::{self, AdtKind, TyId, TyKind};
use velt_sema::iteration_wrappers::ITERATION_WRAPPERS;

use super::operand::proj;
use super::{cint, Cx, FnLower};
use crate::lower::record::Overview;
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Ty};

/// The class id word of an adapter's table: the value it wraps says what the object is.
pub(super) const ASK_INNER: u64 = u64::MAX - 2;

// The reserved class id words are distinct (class ids count up from 1).
const _: () = assert!(
    ASK_INNER != super::class_test::ASK_OBJECT
        && ASK_INNER != super::any_set_site::ARRAY_ID
        && super::any_set_site::ARRAY_ID != super::class_test::ASK_OBJECT
);

impl Cx<'_> {
    /// Is `ty` (an implementation's self type) an interface adapter: the hidden struct
    /// `<I> adapter` sema makes, whose one field is an interface value? A source type's name
    /// has no space, so the name is the adapter's alone.
    pub(super) fn is_adapter(&self, ty: TyId) -> bool {
        let TyKind::Adt(d, _) = self.kind(ty) else {
            return false;
        };
        // Not a union, which implements a bound's interface too (velt_sema `bound_fields`).
        let hir::Def::Adt(a) = self.hir.def(d) else {
            return false;
        };
        let named = match a.kind {
            AdtKind::Struct => a.name.ends_with(" adapter"),
            AdtKind::Class => ITERATION_WRAPPERS.contains(&a.name.as_str()),
            _ => false,
        };
        named && a.fields.len() == 1 && matches!(self.kind(a.fields[0].ty), TyKind::Dyn(..))
    }

    /// Does the program convert an interface value to another instance of its interface?
    pub(super) fn has_adapters(&mut self) -> bool {
        crate::lower::record::answer("has_adapters", (), |o| self.find_has_adapters(o))
    }

    fn find_has_adapters(&mut self, o: Overview<'_>) -> bool {
        if let Some(b) = self.lay.adapters {
            return b;
        }
        // The prelude's are in every program: one that makes some lists their types.
        let class = |t: TyId| match self.kind(t) {
            TyKind::Adt(d, _) => self.adt_def(d).kind == AdtKind::Class,
            _ => false,
        };
        let b = (self.hir.all_impls(o).iter()).any(|i| self.is_adapter(i.ty) && !class(i.ty))
            || (self.hir.counted_objects().all(o).iter()).any(|&t| class(t) && self.is_adapter(t));
        self.lay.adapters = Some(b);
        b
    }

    /// Values of the interface types adapters wrap are compared by identity too: each keeps
    /// the one object it was made from (`make_dyn`), so two adapters of it wrap the same one.
    fn note_wrapped_identity(&mut self) {
        let wrapped: Vec<TyId> = self
            .hir
            .all_impls(crate::lower::record::never_kept(
                "the interfaces adapters wrap",
            ))
            .iter()
            .filter(|i| self.is_adapter(i.ty))
            .filter_map(|i| match self.kind(i.ty) {
                TyKind::Adt(d, _) => Some(self.adt_def(d).fields[0].ty),
                _ => None,
            })
            .collect();
        for t in wrapped {
            self.note_identity(t);
        }
    }
}

impl FnLower<'_, '_> {
    /// The interface value of type `ty` at `place`, or the value its adapters wrap (a place of
    /// the same layout: every interface value is a data and a table pointer).
    pub(super) fn through_adapters(&mut self, place: &Place, ty: TyId) -> Place {
        // A dynamic value never holds an adapter: converting one to `any`, `unknown` or `object`
        // takes the value it wraps (`owned_unwrapped`).
        if !self.cx.has_adapters() || self.cx.is_dynamic(ty) || self.cx.is_narrow_dynamic(ty) {
            return place.clone();
        }
        self.cx.note_wrapped_identity();
        let vt = self.cx.ty(ty);
        let cur = Place::local(self.temp(vt));
        self.assign(cur.clone(), Rvalue::Use(Operand::Copy(place.clone())));
        let (head, body, done) = (self.new_block(), self.new_block(), self.new_block());
        self.goto(head);
        self.switch_to(head);
        // The key a deleted entry of a map had is no value: it has no table.
        let table = Operand::Copy(proj(&cur, Proj::Field(1)));
        let none = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, table.clone(), cint(0, Ty::Ptr)),
        );
        let some = self.new_block();
        self.branch(none, done, some);
        self.switch_to(some);
        let id = self.vtable_class_id(table);
        let ask = cint(ASK_INNER as i128, Ty::U64);
        let wraps = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, id, ask));
        self.branch(wraps, body, done);
        self.switch_to(body);
        let data = self.operand_place(Operand::Copy(proj(&cur, Proj::Field(0))), Ty::Ptr);
        let inner = proj(&data, Proj::Deref(vt));
        self.assign(cur.clone(), Rvalue::Use(Operand::Copy(inner)));
        self.goto(head);
        self.switch_to(done);
        cur
    }

    /// The object of the owned interface value at `p` (of type `ty`, the downcast of a narrowed
    /// value): its data pointer, or that of the object its adapters wrap
    /// ([`owned_unwrapped`](Self::owned_unwrapped)).
    pub(super) fn owned_through_adapters(&mut self, p: Place, ty: TyId) -> Operand {
        let p = self.owned_unwrapped(p, ty);
        Operand::Copy(proj(&p, Proj::Field(0)))
    }

    /// The owned interface value at `p` (of type `ty`), or, when adapters wrap a value, a new
    /// reference to that value, the adapters released: what a narrowed value passes on and
    /// what a conversion to `any` holds (any.rs `make_dyn_any`), so either is the object itself.
    pub(super) fn owned_unwrapped(&mut self, p: Place, ty: TyId) -> Place {
        if !self.cx.has_adapters() {
            return p;
        }
        let inner = self.through_adapters(&p, ty);
        let vt = self.cx.ty(ty);
        let out = Place::local(self.temp(vt));
        self.assign(out.clone(), Rvalue::Use(Operand::Copy(p.clone())));
        let data = Operand::Copy(proj(&p, Proj::Field(0)));
        let found = Operand::Copy(proj(&inner, Proj::Field(0)));
        let wrapped = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, found, data));
        let (yes, done) = (self.new_block(), self.new_block());
        self.branch(wrapped, yes, done);
        self.switch_to(yes);
        let shared = self.share_value(Operand::Copy(inner), ty);
        self.assign(out.clone(), Rvalue::Use(shared));
        self.drop_glue(p, ty);
        self.goto(done);
        self.switch_to(done);
        out
    }
}
