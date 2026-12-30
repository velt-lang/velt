//! `v.f` where `v` is a view of a `Record<string, V>` (`(r as unknown as { f: V }).f`,
//! velt_sema `record_cast_views`) and the field's type is `V`, or `V | undefined`: the record's
//! `[RECORD_GET]`, called directly. The `get` of a proxy (`Glue::ProxyGet`) gives the same, by way
//! of an `any` key and an `any` value.
//!
//! So is a record of `any`, a parsed object's, where the field is a number, a string or a boolean and the
//! entry holds one. Another entry goes the way of the glue, which says what is wrong with it, or converts
//! it: an object to a view of its own, a number to one of a size.

use velt_sema::hir::{FloatTy, TyId, TyKind};

use super::operand::proj;
use super::FnLower;
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// The types whose objects may be a view at `to`, also in a program where any conversion makes
    /// one (as opposed to `view_sources`).
    pub(super) fn viewed_as(&mut self, to: TyId) -> Vec<TyId> {
        super::record::answer("viewed_as", to, |o| {
            let pairs = self.cx.object_view_pairs(o);
            (pairs.into_iter().filter(|p| p.1 == to))
                .map(|p| p.0)
                .collect::<Vec<_>>()
        })
    }

    /// In the read of field `name` (of type `fty`) of the untagged proxy `u` at type `bty`: where
    /// it is a view of a record as above, the entry's value, owned, into `out`, and on to the block
    /// given; anything else, a missing entry of a field that must be there too, goes on in the
    /// current block.
    pub(super) fn view_record_read(
        &mut self,
        u: &Operand,
        (bty, fty): (TyId, TyId),
        name: &str,
        out: &Place,
    ) -> Option<vir::BlockId> {
        let done = self.new_block();
        let mut any = false;
        let to = self.cx.canon(bty);
        for from in self.viewed_as(to) {
            let Some(get) = self.record_get_direct(from) else {
                continue;
            };
            let ret = self.cx.canon(get.ret);
            let whole = ret == self.cx.canon(fty);
            let held = match self.cx.kind(get.ret) {
                TyKind::Option(v, _) => self.cx.canon(v) == self.cx.canon(fty),
                _ => false,
            };
            let entry = match self.cx.kind(get.ret) {
                TyKind::Option(v, _) => v,
                _ => get.ret,
            };
            let dynamic = self.cx.is_dynamic(entry) && self.is_held_plain(fty);
            if !whole && !held && !dynamic {
                continue;
            }
            let Some(table) = self.any_table_of(from) else {
                continue;
            };
            any = true;
            let target = self.view_target_place(u);
            let desc = Operand::Copy(proj(&target, Proj::Field(1)));
            // Not a proxy of a record, whose traps answer.
            let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, table));
            let view = self.is_object_view(u);
            let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, is, view));
            let (yes, no) = (self.new_block(), self.new_block());
            self.branch(is, yes, no);
            self.switch_to(yes);
            let data = Operand::Copy(proj(&target, Proj::Field(0)));
            let data = self.copy_to_temp(data, Ty::Ptr);
            let this = self.any_this(data, from);
            let key = self.str_lit(name);
            let key = Place::local(self.copy_to_temp(key, Ty::Agg(vir::STR_AGG)));
            let str_ = self.cx.str_ty();
            let v = self.invoke_ready(&get, this, vec![(key, str_)]);
            let p = self.place_of(v, get.ret);
            if dynamic {
                let p = if entry == get.ret {
                    p
                } else {
                    let there = self.option_present(&p, get.ret);
                    let some = self.new_block();
                    self.branch(there, some, no);
                    self.switch_to(some);
                    self.some_payload(&p, get.ret)
                };
                let is = self.value_accepts(&p, fty);
                let (own, other) = (self.new_block(), self.new_block());
                self.branch(is, own, other);
                self.switch_to(other);
                self.drop_glue(p.clone(), entry);
                self.goto(no);
                self.switch_to(own);
                let v = self.any_unbox(&p, entry, fty);
                self.assign(out.clone(), Rvalue::Use(v));
                self.goto(done);
            } else if whole {
                self.assign(out.clone(), Rvalue::Use(Operand::Copy(p)));
                self.goto(done);
            } else {
                let there = self.option_present(&p, get.ret);
                let some = self.new_block();
                self.branch(there, some, no);
                self.switch_to(some);
                let payload = self.some_payload(&p, get.ret);
                self.assign(out.clone(), Rvalue::Use(Operand::Copy(payload)));
                self.goto(done);
            }
            self.switch_to(no);
        }
        any.then_some(done)
    }

    /// Is `t` a type whose values an `any` holds as they are: a number, a string or a boolean, of no
    /// size and no literal's?
    fn is_held_plain(&mut self, t: TyId) -> bool {
        let t = self.cx.canon(t);
        matches!(
            self.cx.kind(t),
            TyKind::Str | TyKind::Bool | TyKind::Float(FloatTy::F64)
        )
    }

    /// What the untagged proxy `u` stands for: its `any`, in place.
    fn view_target_place(&mut self, u: &Operand) -> Place {
        let (pd, pty) = self.proxy_def();
        let i = self.proxy_field_index(pd, "#target");
        self.proxy_hot_place(u, pty, i)
    }

    /// Is the untagged proxy `u` a view, without traps of its own?
    fn is_object_view(&mut self, u: &Operand) -> Operand {
        let (pd, pty) = self.proxy_def();
        let i = self.proxy_field_index(pd, "#view");
        Operand::Copy(self.proxy_hot_place(u, pty, i))
    }

    /// The address of the `any` table of type `ty`.
    fn any_table_of(&mut self, ty: TyId) -> Option<Operand> {
        let imp = self.cx.hir.any_impl()?;
        Some(self.vtable_addr(super::glue::VtableKey::Impl(imp, ty)))
    }
}
