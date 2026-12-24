//! `x.length as number` of an `any` `x` (`AnyTo(AnyGet(x, "length"))` to a float type) without
//! a box: the member read's slot boxes the length it returns, and the conversion unboxes and
//! frees that box at once, a heap block per read. An array view reads its original's length
//! through `any` at every step of a callback method (std/lang/hooks/array_view.velt), so a
//! `map` over a view made one or two of them per element (#379).
//!
//! The table of an array type `T[]` has [`TAG_ARRAY_BIT`] in its tag word ([`Cx::any_tag_extra`]):
//! an `any` holding one points at its header, counted or not (the member read's slot reads the
//! length there, any_glue.rs). When `x`'s table has the bit and the header's data pointer is
//! untagged, the length is the header's, read inline; anything else (a view, a string, a typed
//! array, a proxy, an object with a `length`, `null` / `undefined`) takes the slot and the
//! conversion as before, so every value reads what it read.

use velt_sema::hir::{self, TyId, TyKind};

use super::any::TAG_ARRAY_BIT;
use super::operand::proj;
use super::{cint, Cx, FnLower};
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Ty};

impl Cx<'_> {
    /// The bits besides the `typeof` tag in the tag word of `ty`'s `any` table (module docs).
    pub(super) fn any_tag_extra(&mut self, ty: TyId) -> u64 {
        if self.is_ph(ty) {
            return 0;
        }
        match self.kind(ty) {
            TyKind::Array(_) => TAG_ARRAY_BIT,
            _ => self.symbol_field_bits(ty),
        }
    }
}

impl FnLower<'_, '_> {
    /// [`any_to`](Self::any_to) of `a` = `AnyGet(x, "length")` to the float type `ty` (module
    /// docs), or `None` when `a` is not such a read.
    pub(super) fn any_length_read(&mut self, a: &hir::Expr, ty: TyId) -> Option<Operand> {
        let hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::AnyGet),
            args,
        } = &a.kind
        else {
            return None;
        };
        let [o, k] = args.as_slice() else {
            return None;
        };
        if !matches!(&k.kind, hir::ExprKind::Lit(hir::Lit::Str(s)) if s == "length") {
            return None;
        }
        if !matches!(self.cx.kind(ty), TyKind::Float(_)) || self.cx.boxed(ty) {
            return None;
        }
        let from = self.sub(a.ty);
        let kt = self.sub(k.ty);
        let vt = self.cx.ty(ty);
        let (data, desc) = self.any_receiver(o);
        let kv = self.expr(k);
        if self.dead() {
            return Some(self.zero_value(vt));
        }
        let out = Place::local(self.temp(vt));
        let word = self.any_tag_word(desc.clone());
        let bit = cint(TAG_ARRAY_BIT as i128, Ty::U64);
        let has = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, word, bit));
        let has = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, has, cint(0, Ty::U64)));
        let (arr, plain, slow, done) = (
            self.new_block(),
            self.new_block(),
            self.new_block(),
            self.new_block(),
        );
        self.branch(has, arr, slow);
        self.switch_to(arr);
        let agg = self.cx.array_agg();
        let dp = self.operand_place(data.clone(), Ty::Ptr);
        let hdr = proj(&dp, Proj::Deref(Ty::Agg(agg)));
        // A tagged data pointer is a view's or a proxy's header, or an array over memory it
        // does not own at an odd address: the slot reads all of them.
        let d = Operand::Copy(proj(&hdr, Proj::Field(0)));
        let tagged = self.proxy_tagged(d);
        self.branch(tagged, slow, plain);
        self.switch_to(plain);
        let n = Operand::Copy(proj(&hdr, Proj::Field(1)));
        self.assign(out.clone(), Rvalue::Cast(n, vt));
        self.goto(done);
        self.switch_to(slow);
        let avt = self.cx.ty(from);
        let got = Place::local(self.temp(avt));
        let ga = self.addr(got.clone());
        let kp = self.place_of(kv, kt);
        let ka = self.addr(kp);
        self.any_get_str(&data, &desc, ka, ga);
        let r = self.any_unbox(&got, from, ty);
        self.assign(out.clone(), Rvalue::Use(r));
        self.goto(done);
        self.switch_to(done);
        Some(Operand::Copy(out))
    }
}
