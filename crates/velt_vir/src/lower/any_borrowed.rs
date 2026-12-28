//! Interface values (`any` above all) holding a string, a number, a boolean (#2057) or a symbol
//! (the address of its record, #5380), a value type that owns parts and is never changed in
//! place (`ShareKind::Value`: above all an object literal no field of which is assigned, #4045),
//! a function value, or a value that owns nothing and is never written in place
//! (`boolean | undefined`; not a struct or a tuple).
//!
//! **Shared boxes.** Such a value's data pointer is a heap box holding it. The value never
//! changes in place, so the box is counted (the count in front of the value, as a counted
//! object's) and a copy of the interface value shares it: `DynShare` adds a reference instead
//! of allocating a box and copying the value into it (part by part, down every `any` a literal
//! holds: a walk over a chain of literals was quadratic), `DynDrop` releases one, and a
//! conversion out of an owned value (`any_unbox`) moves the value out of a box it holds the only
//! reference to and shares it out of any other. What can change inside the value is shared by
//! both ways: an array is one counted array, a method's captured variables are its
//! environment's, and a tuple written in place anywhere is counted (`DynShare` records the
//! value's tuples as copied, boxing/tuples.rs). `DynClone` (a deep copy) still makes a box of
//! its own, and so does a transfer to another thread of a box that is still shared (the counts
//! are not atomic). Programs with a lock set (velt/sync locks over module state,
//! boxing/locks.rs) keep a box per copy: values there are counted through the read-mode-aware
//! scheme, which these boxes do not take part in.
//!
//! **Reads without a share.** `AnyTo(Share(x))` to a primitive type (`typeof x === "string"`
//! narrowing, `x as number`, an argument of type `string`): sema shares the `any` first because
//! the conversion consumes its operand. When `x` holds exactly the target type, the value is
//! read through `x`'s own box and shared (a string's count incremented, a number copied); any
//! other value takes the general path (`any_unbox`) on a share of `x`, unchanged.

use velt_sema::hir::{self, Nothing, TyId, TyKind};

use super::boxing::ShareKind;
use super::glue::VtableKey;
use super::operand::proj;
use super::{cint, Cx};
use crate::lower::FnLower;
use crate::vir::{BinOp, BlockId, Const, Operand, Place, Proj, Rvalue, StaticId, Ty};

impl Cx<'_> {
    /// Is an interface value's box of a `ty` value counted and shared by copies (module docs)?
    pub(super) fn shared_dyn_box(&mut self, ty: TyId) -> bool {
        if self.has_lock_set() {
            return false;
        }
        match self.kind(ty) {
            TyKind::Str | TyKind::Float(_) | TyKind::Int(_) | TyKind::Bool | TyKind::Symbol => {
                !self.boxed(ty)
            }
            _ => match self.share_kind(ty) {
                ShareKind::Value => true,
                // A function value never changes in place either: a shared box keeps its
                // environment, so the copies are the same function (`f === g`). Not one whose
                // environment the weak-capable trace visits: that trace counts a function's box
                // as the `any`'s alone (weak_object.rs `trace_dyn_fn`).
                ShareKind::Closure => !self.weak_graph() || !self.refers(ty),
                ShareKind::Plain => self.immutable_plain(ty),
                _ => false,
            },
        }
    }

    /// Is `ty` a value that owns nothing and that nothing writes in place: a literal
    /// type, an option or union of such values (`boolean | undefined`)? Not a struct
    /// or a tuple, whose fields can be assigned through any copy of the box.
    fn immutable_plain(&mut self, ty: TyId) -> bool {
        !matches!(self.kind(ty), TyKind::Adt(..) | TyKind::Tuple(_))
            && !self.boxed(ty)
            && self.in_place_parts(ty).is_empty()
    }

    /// The immortal box of `null` as an `any` (an `Option<bool>` that holds nothing, under the
    /// `null` table), as [`undefined_box`](Self::undefined_box) is `undefined`'s: every `null`
    /// made into an `any` points at it instead of a heap box of its own (#379). Its bytes past
    /// the payload differ from `undefined`'s, so the two never have one content (std code served
    /// from the std cache names a static by its content).
    pub(super) fn null_box(&mut self) -> StaticId {
        let key = (b"null box".to_vec(), 0);
        if let Some(&id) = self.static_map.get(&key) {
            return id;
        }
        let id = StaticId(self.statics.len() as u32);
        let mut bytes = vec![0; 16];
        bytes[2..6].copy_from_slice(b"null");
        self.statics.push(crate::vir::StaticData {
            bytes,
            align: 8,
            relocs: vec![(8, Const::Static(id))],
            mutable: None,
            ..Default::default()
        });
        self.static_map.insert(key, id);
        id
    }

    /// The immortal box a box of type `ty` may be: `undefined`'s (`Cx::undefined_box`) for
    /// `boolean | undefined`, `null`'s (`Cx::null_box`) for `boolean | null`. Neither has a count.
    pub(super) fn immortal_box(&mut self, ty: TyId) -> Option<StaticId> {
        let bool_ = self.intern(TyKind::Bool);
        match self.kind(ty) {
            TyKind::Option(b, Nothing::Undefined) if b == bool_ => Some(self.undefined_box()),
            TyKind::Option(b, Nothing::Null) if b == bool_ => Some(self.null_box()),
            _ => None,
        }
    }
}

impl FnLower<'_, '_> {
    /// For an interface value's box of type `boolean | undefined` or `boolean | null`: branches
    /// to the returned block when `data` is the immortal `undefined` or `null` (`Cx::immortal_box`:
    /// static, never freed, no count) and goes on in a new block otherwise. `None` (nothing
    /// emitted) for other types.
    pub(super) fn unless_immortal_box(&mut self, data: Operand, ty: TyId) -> Option<BlockId> {
        let s = self.cx.immortal_box(ty)?;
        let s = Operand::Const(Const::Static(s), Ty::Ptr);
        let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, data, s));
        let (undefined, other) = (self.new_block(), self.new_block());
        self.branch(is, undefined, other);
        self.switch_to(other);
        Some(undefined)
    }

    /// A new heap box for an interface value's data of type `ty`, holding nothing yet: counted
    /// (count 1) for a shared box (module docs).
    pub(super) fn dyn_box_alloc(&mut self, ty: TyId) -> Operand {
        let vt = self.cx.ty(ty);
        match self.cx.shared_dyn_box(ty) {
            true => self.counted_alloc(vt),
            false => self.alloc(vt),
        }
    }

    /// A heap box for an interface value's data holding `v` of type `ty` (`dyn_box_alloc`), or
    /// the immortal box (`Cx::immortal_box`) where `ty` is `boolean | undefined` or
    /// `boolean | null` and `v` holds nothing: a `null` field of an object literal typed `any`
    /// allocates nothing (#379). The test folds away for a literal.
    pub(super) fn dyn_box_new(&mut self, v: Operand, ty: TyId) -> Operand {
        let vt = self.cx.ty(ty);
        let Some(s) = self.cx.immortal_box(ty) else {
            let b = self.dyn_box_alloc(ty);
            let bp = self.operand_place(b.clone(), Ty::Ptr);
            self.store(proj(&bp, Proj::Deref(vt)), v);
            return b;
        };
        let p = self.place_of(v, ty);
        let out = Place::local(self.temp(Ty::Ptr));
        let some = self.option_is_some(&p, ty);
        let (yes, no, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(some, yes, no);
        self.switch_to(yes);
        let b = self.dyn_box_alloc(ty);
        let bp = self.operand_place(b.clone(), Ty::Ptr);
        self.store(proj(&bp, Proj::Deref(vt)), Operand::Copy(p));
        self.assign(out.clone(), Rvalue::Use(b));
        self.goto(done);
        self.switch_to(no);
        let s = Operand::Const(Const::Static(s), Ty::Ptr);
        self.assign(out.clone(), Rvalue::Use(s));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// The value of type `ty` held by the box `data` of an interface value given up here (not
    /// a class or a boxed type): moved out of a box this was the only reference to, which is
    /// freed, and shared out of a shared box another value still references.
    pub(super) fn dyn_box_take(&mut self, data: Operand, ty: TyId) -> Operand {
        let vt = self.cx.ty(ty);
        let dp = self.operand_place(data.clone(), Ty::Ptr);
        let held = Operand::Copy(proj(&dp, Proj::Deref(vt)));
        if !self.cx.shared_dyn_box(ty) {
            let v = self.copy_to_temp(held, vt);
            // The immortal `undefined` or `null` (a program with a lock set) is never freed.
            let skip = self.unless_immortal_box(data.clone(), ty);
            self.free(data, vt);
            if let Some(done) = skip {
                self.goto(done);
                self.switch_to(done);
            }
            return Operand::Copy(Place::local(v));
        }
        let out = Place::local(self.temp(vt));
        let undefined = self.unless_immortal_box(data.clone(), ty);
        let c = self.count_place(data.clone());
        let n = self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(c.clone())));
        let one = Rvalue::Binary(BinOp::Eq, n.clone(), cint(1, Ty::U64));
        let one = self.rvalue_temp(Ty::Bool, one);
        let (last, shared, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(one, last, shared);
        self.switch_to(last);
        self.assign(out.clone(), Rvalue::Use(held.clone()));
        self.counted_free(data, vt);
        self.goto(done);
        self.switch_to(shared);
        let s = self.share_value(held.clone(), ty);
        self.assign(out.clone(), Rvalue::Use(s));
        let m = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Sub, n, cint(1, Ty::U64)));
        self.assign(c, Rvalue::Use(m));
        self.goto(done);
        if let Some(u) = undefined {
            self.switch_to(u);
            self.assign(out.clone(), Rvalue::Use(held));
            self.goto(done);
        }
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// A shared box (any_borrowed.rs) at `data`, about to enter another thread: a
    /// box of its own (a copy of the value) when other references share it, since its count is
    /// not atomic; the sender's reference to the old one is given up.
    pub(super) fn unshare_dyn_box(&mut self, data: crate::vir::Local, ty: TyId) {
        let vt = self.cx.ty(ty);
        let d = Operand::Copy(Place::local(data));
        // The immortal `undefined` or `null` stays where it is: no thread frees or writes it.
        let undefined = self.unless_immortal_box(d.clone(), ty);
        let c = self.count_place(d.clone());
        let n = self.rvalue_temp(Ty::U64, Rvalue::Use(Operand::Copy(c.clone())));
        let one = Rvalue::Binary(BinOp::Eq, n.clone(), cint(1, Ty::U64));
        let one = self.rvalue_temp(Ty::Bool, one);
        let (shared, done) = (self.new_block(), self.new_block());
        self.branch(one, done, shared);
        self.switch_to(shared);
        let b = self.counted_alloc(vt);
        let bp = self.operand_place(b.clone(), Ty::Ptr);
        let src = self.deref_param(data, ty);
        let dst = proj(&bp, Proj::Deref(vt));
        match self.cx.share_kind(ty) {
            // A share of the function value, as each copy had its own box of before: the same
            // environment, which the transfer then moves or copies as the function value's.
            ShareKind::Closure => self.share_into(src, dst, ty),
            _ => self.clone_into(src, dst, ty),
        }
        let m = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Sub, n, cint(1, Ty::U64)));
        self.assign(c, Rvalue::Use(m));
        self.assign(Place::local(data), Rvalue::Use(b));
        self.goto(done);
        self.switch_to(done);
        if let Some(u) = undefined {
            self.goto(u);
            self.switch_to(u);
        }
    }

    /// [`any_to`](Self::any_to) of `a` = `Share(x)` to the primitive `ty` without a new box,
    /// or `None` when `a` is not such a share (see the module docs).
    pub(super) fn any_to_borrowed(&mut self, a: &hir::Expr, ty: TyId) -> Option<Operand> {
        let hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::Share),
            args,
        } = &a.kind
        else {
            return None;
        };
        let [x] = args.as_slice() else {
            return None;
        };
        if !matches!(
            self.cx.kind(ty),
            TyKind::Str | TyKind::Float(_) | TyKind::Int(_) | TyKind::Bool
        ) || self.cx.boxed(ty)
        {
            return None;
        }
        let from = self.sub(x.ty);
        if !self.cx.is_dynamic(from) || self.frozen_root(x) {
            return None;
        }
        self.cx.hir.any_impl()?;
        let v = self.expr(x);
        let vt = self.cx.ty(ty);
        if self.dead() {
            return Some(self.zero_value(vt));
        }
        let p = self.place_of(v, from);
        let out = Place::local(self.temp(vt));
        let desc = Operand::Copy(proj(&p, Proj::Field(1)));
        let want = Operand::Const(Const::Static(self.cx.table_mark(ty)), Ty::Ptr);
        let same = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, want));
        let (hit, other, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(same, hit, other);
        self.switch_to(hit);
        let data = Operand::Copy(proj(&p, Proj::Field(0)));
        let dp = self.operand_place(data, Ty::Ptr);
        let held = proj(&dp, Proj::Deref(vt));
        if matches!(self.cx.kind(ty), TyKind::Str) {
            self.cx.note_share(ty);
            self.str_share_local(held, out.clone());
        } else {
            let s = self.share_value(Operand::Copy(held), ty);
            self.assign(out.clone(), Rvalue::Use(s));
        }
        self.goto(done);
        self.switch_to(other);
        let fvt = self.cx.ty(from);
        let copy = self.share_value(Operand::Copy(p), from);
        let q = Place::local(self.copy_to_temp(copy, fvt));
        let r = self.any_unbox(&q, from, ty);
        if !self.dead() {
            self.assign(out.clone(), Rvalue::Use(r));
            self.goto(done);
        }
        self.switch_to(done);
        Some(self.own_value(Operand::Copy(out), ty))
    }
}
