//! A record member of a union (sigx's `KeyJson = string | … | readonly KeyJson[] | { readonly
//! [key: string]: KeyJson }`): an `any` holding an object of another type (an object literal, a
//! `Record<string, string>`) converted to the union is a view of it as that member
//! (record_view.rs, #4809), as `AnyTo` the member alone makes it, where it was the `TypeError`.
//!
//! Such a conversion often runs in std: the element conversion of an array view
//! (`arrayViewSyncAt`), a record view's value conversion. Those don't note view types
//! (`note_record_view`), so a union's record members, and those inside the arrays and records it
//! holds, are noted where the program's own code converts to the union, to an array of it or to
//! a record of it (`note_inner_records`).

use rustc_hash::FxHashSet;
use velt_sema::hir::{TyId, TyKind};

use crate::lower::any::TAG_OBJECT;
use crate::lower::operand::proj;
use crate::lower::{cint, Cx, FnLower};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Ty};

impl Cx<'_> {
    /// Record, for an `AnyTo` in the program's own code to `t` (a union, a record, or an array of
    /// elements `t`), the record types with string keys among `t`'s union members, as an
    /// option's payload or inside an array or record it holds, as view types (module docs).
    pub(in crate::lower) fn note_inner_records(&mut self, t: TyId) {
        if self.lowering_std() {
            return;
        }
        let mut seen = FxHashSet::default();
        let mut work = vec![t];
        while let Some(t) = work.pop() {
            if !seen.insert(t) {
                continue;
            }
            match self.raw_kind(t).clone() {
                TyKind::Array(e) => work.push(e),
                TyKind::Option(x, _) => work.push(x),
                TyKind::Adt(d, _) if self.is_union(t) => {
                    let n = self.enum_def(d).variants.len() as u32;
                    for v in 0..n {
                        work.extend(self.variant_tys(t, v));
                    }
                }
                TyKind::Adt(..) => {
                    if let Some(v) = self.view_record_value(t) {
                        self.facts.record_view_targets.insert(t);
                        self.note_inner_sources(v);
                        // The arrays its values are: converted in std too.
                        let mut arrays = vec![];
                        self.inner_arrays(v, &mut arrays, &mut FxHashSet::default());
                        for a in arrays {
                            self.facts.array_view_targets.insert(a);
                            self.note_row_objects(a);
                        }
                        work.push(v);
                    }
                }
                _ => {}
            }
        }
    }

    /// Where the values `v` of a record that may be a view hold records, those are views too, of
    /// the objects inside the source: these are counted, the one object the source and the
    /// view share, not a copy boxed for the view (as `FnLower::note_viewed` has it for the
    /// views of object types).
    fn note_inner_sources(&mut self, v: TyId) {
        let mut inner = v;
        while let TyKind::Option(x, _) = self.raw_kind(inner).clone() {
            inner = x;
        }
        let parts = match self.is_union(inner) {
            true => self.part_types(inner),
            false => vec![inner],
        };
        if parts
            .into_iter()
            .any(|p| self.view_record_value(p).is_some())
        {
            let any = self.any_ty();
            self.note_identity(any);
        }
    }
}

impl FnLower<'_, '_> {
    /// In `AnyTo` to the union `ty` (`n` variants) of the `any` at `p` (owned) that holds none
    /// of its members: when the union has a record member that is a view type and the `any`
    /// holds an object that is no array, a view of it as that member, into `out`, and on to
    /// `done`. Anything else goes on in the current block.
    pub(in crate::lower) fn union_record_view(
        &mut self,
        p: &Place,
        desc: Operand,
        ty: TyId,
        n: u32,
        out: &Place,
        done: vir::BlockId,
    ) {
        for v in 0..n {
            let [pt] = self.cx.variant_tys(ty, v)[..] else {
                continue;
            };
            if !self.cx.record_view(pt) {
                continue;
            }
            let tag = self.any_tag_of(desc.clone());
            let obj = cint(TAG_OBJECT as i128, Ty::U64);
            let is_obj = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, obj));
            let (object, other) = (self.new_block(), self.new_block());
            self.branch(is_obj, object, other);
            self.switch_to(object);
            // An array stays an array (`union_array_view` views it as an array member).
            let id = self.vtable_class_id(desc);
            let want = cint(crate::lower::any_set_site::ARRAY_ID as i128, Ty::U64);
            let array = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, id, want));
            let record = self.new_block();
            self.branch(array, other, record);
            self.switch_to(record);
            let vt = self.cx.ty(pt);
            let val = Place::local(self.temp(vt));
            let made = self.new_block();
            self.record_view_make(p, pt, &val, made);
            self.switch_to(made);
            let view = self.cx.view(ty, v);
            let vp = proj(out, Proj::Cast(view));
            self.assign(
                proj(&vp, Proj::Field(0)),
                Rvalue::Use(cint(v as i128, Ty::U32)),
            );
            self.assign(proj(&vp, Proj::Field(1)), Rvalue::Use(Operand::Copy(val)));
            self.goto(done);
            self.switch_to(other);
            return;
        }
    }
}
