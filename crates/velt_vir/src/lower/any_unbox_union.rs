//! An `any` converted to a union type: the member its value is of.

use velt_sema::hir::{TyId, TyKind};

use super::operand::proj;
use super::FnLower;
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// The value of the union type `ty` (`string | symbol`, boxable member by member,
    /// `Cx::any_boxable`) the `any` at `p` (owned, consumed here) holds: the member whose type
    /// the value has, else a `TypeError` naming the union.
    pub(super) fn any_unbox_union(&mut self, p: &Place, from: TyId, ty: TyId) -> Operand {
        // A record member views an object of another type (union_record_view.rs).
        self.cx.note_inner_records(ty);
        // Kept or refused, a number is (any_number.rs): its members' own conversions aren't.
        let exact = std::mem::take(&mut self.any_write);
        let vt = self.cx.ty(ty);
        let out = Place::local(self.temp(vt));
        let desc = Operand::Copy(proj(p, Proj::Field(1)));
        let done = self.new_block();
        let n = match self.cx.kind(ty) {
            TyKind::Adt(d, _) => self.cx.enum_def(d).variants.len() as u32,
            _ => 0,
        };
        // A literal member before the others: a `"b"` (`true`) is the `"b"` member of
        // `string | "a" | "b"`, not its `string` one (#5045).
        let literal = |lw: &mut Self, v: u32| matches!(lw.cx.variant_tys(ty, v)[..], [pt] if matches!(lw.cx.kind(pt), TyKind::Literal(_)));
        let mut order: Vec<u32> = (0..n).filter(|&v| literal(self, v)).collect();
        // A member that is a union itself (`T | X` made with a union `T`) after all others: its
        // own conversion finds its member, or stops with the `TypeError`.
        let is_union = |lw: &mut Self, v: u32| matches!(lw.cx.variant_tys(ty, v)[..], [pt] if lw.cx.is_union(pt));
        // An enum's after the plain ones: a number is the `number` member of `Mode | number`.
        let named = |lw: &mut Self, v: u32| matches!(lw.cx.variant_tys(ty, v)[..], [pt] if lw.any_unboxes_enum(pt).is_some());
        let inner = (0..n).find(|&v| is_union(self, v));
        order
            .extend((0..n).filter(|&v| !literal(self, v) && !named(self, v) && !is_union(self, v)));
        order.extend((0..n).filter(|&v| named(self, v)));
        order.extend(inner);
        for v in order {
            let [pt] = self.cx.variant_tys(ty, v)[..] else {
                continue;
            };
            // An enum with payloads (std's own): no `any` holds one.
            let enum_def = self.any_unboxes_enum(pt);
            let nested = self.cx.is_union(pt);
            if self.is_enum(pt) && !nested && enum_def.is_none() {
                continue;
            }
            let ok = match self.cx.kind(pt) {
                _ if nested => Operand::Const(vir::Const::Bool(true), Ty::Bool),
                // An enum's members have no descriptor of the enum: the number or string of one.
                _ if enum_def.is_some() => self.any_holds_member(p, pt),
                TyKind::Adt(class, args) if self.cx.is_class(pt) && args.is_empty() => {
                    let tag = self.any_tag_of(desc.clone());
                    let obj = super::cint(super::any::TAG_OBJECT as i128, Ty::U64);
                    let is_obj = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, obj));
                    let r = Place::local(self.temp(Ty::Bool));
                    let (test, no, join) = (self.new_block(), self.new_block(), self.new_block());
                    self.branch(is_obj, test, no);
                    self.switch_to(test);
                    let t = self.instance_test(p, from, class);
                    self.assign(r.clone(), Rvalue::Use(t));
                    self.goto(join);
                    self.switch_to(no);
                    self.assign(
                        r.clone(),
                        Rvalue::Use(Operand::Const(vir::Const::Bool(false), Ty::Bool)),
                    );
                    self.goto(join);
                    self.switch_to(join);
                    Operand::Copy(r)
                }
                // A literal member (`"a" | "b"`, a key type known per instantiation): the value
                // held is that one.
                TyKind::Literal(l) => self.any_holds_literal_member(p, &l),
                // One that may be missing itself (`R | R[]` at `R = string | undefined`): no value has
                // its descriptor, but its nothing and what it takes do.
                TyKind::Option(..) | TyKind::Unit => self.value_accepts(p, pt),
                _ => {
                    let imp = self.cx.hir.any_impl().unwrap_or(0);
                    let want = self.vtable_addr(super::glue::VtableKey::Impl(imp, pt));
                    self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc.clone(), want))
                }
            };
            let (yes, next) = (self.new_block(), self.new_block());
            self.branch(ok, yes, next);
            self.switch_to(yes);
            // A zero-sized member (a literal type) holds nothing: the box is released.
            let val = match self.cx.is_unit(pt) {
                true => {
                    self.drop_glue(p.clone(), from);
                    super::unit()
                }
                false => self.any_unbox(p, from, pt),
            };
            let view = self.cx.view(ty, v);
            let vp = proj(&out, Proj::Cast(view));
            self.assign(
                proj(&vp, Proj::Field(0)),
                Rvalue::Use(super::cint(v as i128, Ty::U32)),
            );
            if !self.cx.is_unit(pt) {
                self.assign(proj(&vp, Proj::Field(1)), Rvalue::Use(val));
            }
            self.goto(done);
            self.switch_to(next);
        }
        if exact {
            self.union_number_exact(p, from, ty, &out, done);
        }
        // An object or array of another type: a view of it as the union's member, or the
        // `TypeError` (any_unbox_slow.rs).
        self.any_unbox_rest(p, from, ty, &out, done);
        self.switch_to(done);
        self.any_write = exact;
        Operand::Copy(out)
    }
}
