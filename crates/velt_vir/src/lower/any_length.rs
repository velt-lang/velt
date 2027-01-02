//! `x.length as number` of an `any` `x` (`AnyTo(AnyGet(x, "length"))` to a float type) without
//! a box: the member read's slot boxes the length it returns, and the conversion unboxes and
//! frees that box at once, a heap block per read. An array view reads its original's length
//! through `any` at every step of a callback method (std/lang/hooks/array_view.velt), so a
//! `map` over a view made one or two of them per element (#379).
//!
//! The table of an array type `T[]` has [`TAG_ARRAY_BIT`] in its tag word ([`Cx::any_tag_extra`]):
//! an `any` holding one points at its header, counted or not (the member read's slot reads the
//! length there, any_glue.rs). When `x`'s table has the bit and the header's data pointer is
//! untagged, the length is the header's, read inline. A tuple's is in its table's tag word, as its
//! type says it ([`TAG_TUPLE_BIT`]): a view of one (`[string, f64]` given as a `readonly Part[]`)
//! asks for it at each read too (#8403). Anything else (a view, a string, a typed
//! array, a proxy, an object with a `length`, `null` / `undefined`) takes the slot and the
//! conversion as before, so every value reads what it read.
//!
//! `v.length` of a `v: { length: number }` that is a view of an array (any_view.rs) takes the same
//! way past the view ([`FnLower::view_length_read`]), where the `get` trap boxed the length too.

use velt_sema::hir::{self, TyId, TyKind};

use super::any::{TAG_ARRAY_BIT, TAG_BUFFER_BIT, TAG_FN_BOX_BIT, TAG_TUPLE_BIT, TAG_TUPLE_LEN};
use super::operand::proj;
use super::{cint, Cx, FnLower};
use crate::vir::{BinOp, BlockId, Operand, Place, Proj, Rvalue, Ty};

impl Cx<'_> {
    /// The bits besides the `typeof` tag in the tag word of `ty`'s `any` table (module docs).
    pub(super) fn any_tag_extra(&mut self, ty: TyId) -> u64 {
        if self.is_ph(ty) {
            return 0;
        }
        match self.kind(ty) {
            TyKind::Array(_) if self.types.is_byte_array(ty) => TAG_ARRAY_BIT | TAG_BUFFER_BIT,
            TyKind::Array(_) => TAG_ARRAY_BIT,
            TyKind::Tuple(es) => TAG_TUPLE_BIT | (es.len() as u64) << TAG_TUPLE_LEN,
            _ if self.holds_env(ty) && self.traces_fn_box(ty) => TAG_FN_BOX_BIT,
            _ if self.traces_value_box(ty) => TAG_FN_BOX_BIT | self.symbol_field_bits(ty),
            _ => self.symbol_field_bits(ty),
        }
    }

    /// May a value of the proxiable type `t` be a view of an array?
    pub(super) fn views_arrays(&mut self, t: TyId) -> bool {
        self.boxing.proxies_anywhere.get()
            || super::record::answer("views_arrays", t, |o| {
                (self.object_view_pairs(o).iter())
                    .any(|&(s, to)| to == t && matches!(self.kind(s), TyKind::Array(_)))
            })
    }
}

impl FnLower<'_, '_> {
    /// The tag comes from the program's table. Asking for the byte array's table here
    /// would itself pull Buffer methods into programs that never hold a Buffer.
    pub(super) fn any_is_buffer(&mut self, a: &hir::Expr) -> Operand {
        let t = self.sub(a.ty);
        let v = self.expr(a);
        if self.dead() {
            return Operand::Const(crate::vir::Const::Bool(false), Ty::Bool);
        }
        let (_, desc) = self.any_parts(v, t);
        let word = self.any_tag_word(desc);
        let bit = cint(TAG_BUFFER_BIT as i128, Ty::U64);
        let has = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitAnd, word, bit));
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, has, cint(0, Ty::U64)))
    }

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
        let done = self.new_block();
        self.array_length_into(&data, &desc, (&out, vt), done);
        let avt = self.cx.ty(from);
        let got = Place::local(self.temp(avt));
        let ga = self.addr(got.clone());
        let kp = self.place_of(kv, kt);
        let ka = self.addr(kp);
        self.any_get_name(&data, &desc, "length", (ka, ga));
        let r = self.any_unbox(&got, from, ty);
        self.assign(out.clone(), Rvalue::Use(r));
        self.goto(done);
        self.switch_to(done);
        Some(Operand::Copy(out))
    }

    /// Where the `any` of `data` and the table `desc` holds an array whose header says its length, or
    /// a tuple: that, as the float `vt`, into `out` and on to `done`. Any other value goes on in the
    /// current block.
    fn array_length_into(
        &mut self,
        data: &Operand,
        desc: &Operand,
        (out, vt): (&Place, Ty),
        done: BlockId,
    ) {
        let word = self.any_tag_word(desc.clone());
        let has = |lw: &mut Self, bit: u64| {
            let bit = cint(bit as i128, Ty::U64);
            let has = Rvalue::Binary(BinOp::BitAnd, word.clone(), bit);
            let has = lw.rvalue_temp(Ty::U64, has);
            lw.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, has, cint(0, Ty::U64)))
        };
        let (arr, plain, slow) = (self.new_block(), self.new_block(), self.new_block());
        let (other, tuple) = (self.new_block(), self.new_block());
        let array = has(self, TAG_ARRAY_BIT);
        self.branch(array, arr, other);
        self.switch_to(other);
        let is = has(self, TAG_TUPLE_BIT);
        self.branch(is, tuple, slow);
        self.switch_to(tuple);
        let by = cint(TAG_TUPLE_LEN as i128, Ty::U64);
        let n = Rvalue::Binary(BinOp::Shr, word.clone(), by);
        let n = self.rvalue_temp(Ty::U64, n);
        self.assign(out.clone(), Rvalue::Cast(n, vt));
        self.goto(done);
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
    }

    /// In a read of the field `name` (of type `fty`) of the `Proxy` at `u` (untagged), of the
    /// proxiable type `bty`: `length` through a view of an array is read from the array's
    /// header into `out`, and on to the block returned; anything else goes on in the current
    /// block. `None` for a field no such view has.
    pub(super) fn view_length_read(
        &mut self,
        u: &Operand,
        bty: TyId,
        (name, fty): (&str, TyId),
        out: &Place,
    ) -> Option<BlockId> {
        if name != "length" || !matches!(self.cx.kind(fty), TyKind::Float(_)) {
            return None;
        }
        if self.cx.boxed(fty) || !self.cx.views_arrays(bty) || self.cx.view_fn().is_none() {
            return None;
        }
        let vt = self.cx.ty(fty);
        let (pd, pty) = self.proxy_def();
        let is = self.proxy_hot_place(u, pty, self.proxy_field_index(pd, "#view"));
        let (view, slow, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(Operand::Copy(is), view, slow);
        self.switch_to(view);
        let i = self.proxy_field_index(pd, "#target");
        let target = self.proxy_hot_place(u, pty, i);
        let word = |k: u32| Operand::Copy(proj(&target, Proj::Field(k)));
        self.array_length_into(&word(0), &word(1), (out, vt), done);
        self.goto(slow);
        self.switch_to(slow);
        Some(done)
    }
}
