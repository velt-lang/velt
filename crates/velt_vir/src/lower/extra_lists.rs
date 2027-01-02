//! What lists all the members of an object that keeps keys its type lacks (#5360, extra_keys.rs):
//! `console.log` (`extraInspect`), and the entries velt/reflect reads (any_reflect.rs), on which
//! std writes such an object as JSON and compares it. Generated code asks `keepsKeys(x)` first and
//! goes on with the `any` the object converts to; one with none keeps its own code path. The names
//! are `Object.keys`'s through `any`, a value what reading that key gives.

use velt_common::std_hooks::Construct;
use velt_sema::hir::{self, TyId, TyKind};

use super::any_reflect::{OP_COUNT, OP_NAME, OP_VALUE};
use super::glue::Glue;
use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::{cint, FnLower, ScopeKind};
use crate::vir::{self, BinOp, Const, Operand, Place, Proj, Rvalue, Terminator, Ty, STR_AGG};

impl FnLower<'_, '_> {
    /// Has the object at `vp` of type `ty` keys its type lacks (Bool operand)? `None` for a type
    /// whose objects keep none.
    pub(super) fn has_extras(&mut self, vp: &Place, ty: TyId) -> Option<Operand> {
        let ep = self.extras_place(vp, ty)?;
        let e = Operand::Copy(ep);
        Some(self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, e, cint(0, Ty::Ptr))))
    }

    /// `KeepsKeys(x)`; of a `nullAs<T>()`, which is not evaluated: may any object of the type `T`?
    pub(super) fn keeps_keys(&mut self, x: &hir::Expr) -> Operand {
        let t = self.sub(x.ty);
        let no = Operand::Const(Const::Bool(false), Ty::Bool);
        if self.cx.extras_slot(t).is_none() {
            return no;
        }
        if matches!(&x.kind, hir::ExprKind::Call { callee, .. }
            if matches!(callee, hir::Callee::Intrinsic(hir::Intrinsic::NullAs)))
        {
            return Operand::Const(Const::Bool(true), Ty::Bool);
        }
        // An instance of a class that others extend has the field where its own class has it: the
        // `any` it converts to tells.
        if matches!(self.cx.kind(t), TyKind::Adt(d, _) if self.cx.has_subclasses(d)) {
            return Operand::Const(Const::Bool(true), Ty::Bool);
        }
        let v = self.expr(x);
        if self.dead() {
            return no;
        }
        let p = self.place_of(v, t);
        self.has_extras(&p, t).unwrap_or(no)
    }

    /// `KeptKey(x, k, other)`: has the object `x` the key `k`, which its type lacks? `other` is
    /// the answer for an object with its type's keys alone, `false` without one.
    pub(super) fn kept_key(
        &mut self,
        x: &hir::Expr,
        k: &hir::Expr,
        other: Option<&hir::Expr>,
    ) -> Operand {
        let t = self.sub(x.ty);
        let bool_ = self.cx.intern(TyKind::Bool);
        let expr = |kind, ty| hir::Expr {
            kind,
            ty,
            span: x.span,
        };
        // As sema answers `"k" in x` for a type without `k` (`key_in`).
        let no = || {
            let arm = hir::Arm {
                pat: hir::Pat {
                    kind: hir::PatKind::Wildcard,
                    ty: x.ty,
                    span: x.span,
                },
                guard: None,
                body: expr(hir::ExprKind::Lit(hir::Lit::Bool(false)), bool_),
            };
            let kind = hir::ExprKind::Match {
                scrutinee: Box::new(x.clone()),
                arms: vec![arm],
            };
            expr(kind, bool_)
        };
        if self.cx.extras_slot(t).is_none() {
            return match other {
                Some(e) => self.expr(e),
                None => self.expr(&no()),
            };
        }
        let v = self.expr(x);
        if self.dead() {
            return Operand::Const(Const::Bool(false), Ty::Bool);
        }
        let p = self.place_of(v, t);
        let Some(has) = self.has_extras(&p, t) else {
            return Operand::Const(Const::Bool(false), Ty::Bool);
        };
        let out = Place::local(self.temp(Ty::Bool));
        let (all, own, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(has, all, own);
        self.switch_to(all);
        self.push_scope(ScopeKind::Block);
        let any = self.cx.any_ty();
        let o = self.as_any(&p, t);
        self.own_temp(o.local, any);
        let has = self.any_has_key(&o, k);
        self.assign(out.clone(), Rvalue::Use(has));
        self.pop_scope();
        self.goto(done);
        self.switch_to(own);
        self.push_scope(ScopeKind::Block);
        let has = match other {
            Some(e) => self.expr(e),
            None => Operand::Const(Const::Bool(false), Ty::Bool),
        };
        self.assign(out.clone(), Rvalue::Use(has));
        self.pop_scope();
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// After `delete` of the optional field `index` of the object at `vp` of type `ty`: where it
    /// keeps keys its type lacks, the place this one had among them goes (`extraDelete`).
    pub(super) fn extras_forget(&mut self, vp: &Place, ty: TyId, index: u32) {
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return;
        };
        let Some(ep) = self.extras_place(vp, ty) else {
            return;
        };
        let name = self.cx.adt_def(d).fields[index as usize].name.clone();
        self.extras_boxed(&ep);
        self.extras_own(&ep);
        let e = Operand::Copy(Place::local(self.copy_to_temp(Operand::Copy(ep), Ty::Ptr)));
        let some = Rvalue::Binary(BinOp::Ne, e.clone(), cint(0, Ty::Ptr));
        let some = self.rvalue_temp(Ty::Bool, some);
        let (has, done) = (self.new_block(), self.new_block());
        self.branch(some, has, done);
        self.switch_to(has);
        self.push_scope(ScopeKind::Block);
        let name = self.str_lit(&name);
        let name = Place::local(self.copy_to_temp(name, Ty::Agg(STR_AGG)));
        hooks::extra_delete(
            self,
            Construct::ExtraKeys,
            ty::ExtraKeys::arg(e),
            ty::Str::shared(name),
        )
        .emit(self);
        self.pop_scope();
        self.goto(done);
        self.switch_to(done);
    }

    /// The object at `vp` of type `ty` as an `any` of its own, which the caller drops. One of a class goes in
    /// as its topmost base with room for such keys, whose glue hands it to its own class's
    /// (any_subclass.rs): each subclass would have a whole `any` table otherwise.
    fn as_any(&mut self, vp: &Place, ty: TyId) -> Place {
        let ty = self.cx.top_keeping(ty);
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let out = Place::local(self.temp(avt));
        let v = self.share_value(Operand::Copy(vp.clone()), ty);
        self.any_into(v, ty, any, &out);
        out
    }

    /// `console.log` of the object at `vp` of type `ty`, whose members are at depth `child`: all
    /// of them where it keeps keys its type lacks, after `open` (its name and a space, or
    /// nothing), else on in `rest`.
    pub(super) fn format_extras(
        &mut self,
        buf: &Operand,
        open: &str,
        (vp, ty): (&Place, TyId),
        child: &Operand,
        rest: impl FnOnce(&mut Self),
    ) {
        let Some(has) = self.has_extras(vp, ty) else {
            return rest(self);
        };
        let (all, own, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(has, all, own);
        self.switch_to(all);
        self.push_text(buf, open);
        if let Some(ep) = self.extras_place(vp, ty) {
            let e = Operand::Copy(Place::local(self.copy_to_temp(Operand::Copy(ep), Ty::Ptr)));
            self.extras_source(e.clone(), done, |lw, held, _| {
                let made = lw.source_keys(&held);
                lw.inspect_all(buf, (vp, ty), Operand::Copy(made.clone()), child);
                if let Some(t) = lw.cx.extras_ty() {
                    lw.drop_glue(made, t);
                }
            });
            self.inspect_all(buf, (vp, ty), e, child);
        }
        self.goto(done);
        self.switch_to(own);
        rest(self);
        self.goto(done);
        self.switch_to(done);
    }

    /// [`Self::format_added`] behind the entries of a collection, of which it has none where `empty`.
    pub(super) fn format_added_behind(
        &mut self,
        buf: &Operand,
        empty: Operand,
        at: (&Place, TyId),
        child: &Operand,
    ) {
        if self.cx.extras_slot(at.1).is_none() {
            return;
        }
        let no = Operand::Const(Const::Bool(false), Ty::Bool);
        let entries = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, empty, no));
        let before = self.rvalue_temp(Ty::U32, Rvalue::Cast(entries, Ty::U32));
        self.format_added(buf, (before, &[]), at, child);
    }

    /// In `console.log` of the object at `vp` of type `ty`, a `Map`, a `Set` or an error: the keys its type
    /// lacks, which a view added, and those it has but for `shown`. `before`: what stands before them, as std's
    /// hook has it.
    pub(super) fn format_added(
        &mut self,
        buf: &Operand,
        (before, shown): (Operand, &[String]),
        (vp, ty): (&Place, TyId),
        child: &Operand,
    ) {
        let (Some(has), Some(ep)) = (self.has_extras(vp, ty), self.extras_place(vp, ty)) else {
            return;
        };
        let (some, done) = (self.new_block(), self.new_block());
        self.branch(has, some, done);
        self.switch_to(some);
        self.push_scope(ScopeKind::Block);
        let e = Operand::Copy(Place::local(self.copy_to_temp(Operand::Copy(ep), Ty::Ptr)));
        let x = self.as_any(vp, ty);
        let xa = self.addr(x.clone());
        let str_ = self.cx.str_ty();
        let sa = self.cx.intern(TyKind::Array(str_));
        let own = self.name_array(shown);
        let own = self.array_arg(&own, sa);
        hooks::extra_inspect_added(
            self,
            Construct::ExtraKeys,
            ty::Str::arg(buf.clone()),
            ty::Any::arg(xa),
            ty::ExtraKeys::arg(e),
            ty::Array::<ty::Str>::arg(own),
            ty::U32::arg(before),
            ty::U32::arg(child.clone()),
        )
        .emit(self);
        let any = self.cx.any_ty();
        self.drop_glue(x, any);
        self.pop_scope();
        self.goto(done);
        self.switch_to(done);
    }

    /// [`Self::format_extras`] of an object that keeps the keys `e` its type lacks.
    fn inspect_all(
        &mut self,
        buf: &Operand,
        (vp, ty): (&Place, TyId),
        e: Operand,
        child: &Operand,
    ) {
        self.push_scope(ScopeKind::Block);
        let x = self.as_any(vp, ty);
        let xa = self.addr(x.clone());
        let (any, str_) = (self.cx.any_ty(), self.cx.str_ty());
        let sa = self.cx.intern(TyKind::Array(str_));
        let names = self.own_names(ty);
        let own = self.array_arg(&names, sa);
        let shown = self.shown_accessors(ty);
        let shown = self.name_array(&shown);
        let shown = self.array_arg(&shown, sa);
        hooks::extra_inspect(
            self,
            Construct::ExtraKeys,
            ty::Str::arg(buf.clone()),
            ty::Any::arg(xa),
            ty::ExtraKeys::arg(e),
            ty::Array::<ty::Str>::arg(own),
            ty::Array::<ty::Str>::arg(shown),
            ty::U32::arg(child.clone()),
        )
        .emit(self);
        // The scope drops the names.
        self.drop_glue(x, any);
        self.pop_scope();
    }

    /// In the `AnyReflect` slot body of object type `ty`, for `OP_OPTIONAL`: with the last index there
    /// is, whether the object at `data` keeps keys its type lacks (std/reflect/many_names.velt); on in a
    /// new block for another index.
    pub(super) fn reflect_keeps(&mut self, (data, index): (vir::Local, vir::Local), ty: TyId) {
        let vp = self.any_value_place(data, ty);
        let Some(has) = self.has_extras(&vp, ty) else {
            return;
        };
        let asked = Operand::Copy(Place::local(index));
        let asked = Rvalue::Binary(BinOp::Eq, asked, cint(u64::MAX.into(), Ty::U64));
        let asked = self.rvalue_temp(Ty::Bool, asked);
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(asked, yes, no);
        self.switch_to(yes);
        let has = self.rvalue_temp(Ty::U64, Rvalue::Cast(has, Ty::U64));
        self.terminate(Terminator::Return(has));
        self.switch_to(no);
    }

    /// In the `AnyReflect` slot body of object type `ty`: `op` answered for an object at `data`
    /// that keeps keys its type lacks, by all its keys; on in a new block for one that doesn't.
    pub(super) fn reflect_extras(
        &mut self,
        (data, index): (vir::Local, vir::Local),
        ty: TyId,
        op: i128,
        out: &Place,
    ) {
        let vp = self.any_value_place(data, ty);
        let Some(has) = self.has_extras(&vp, ty) else {
            return;
        };
        let (all, own) = (self.new_block(), self.new_block());
        self.branch(has, all, own);
        self.switch_to(all);
        let str_ = self.cx.str_ty();
        let sa = self.cx.intern(TyKind::Array(str_));
        // The names, as `Object.keys` lists them.
        let svt = self.cx.ty(sa);
        let names = Place::local(self.temp(svt));
        let args = vec![Operand::Copy(Place::local(data)), self.addr(names.clone())];
        // (As the base class's, whose glue hands an object that has other keys to its own class's.)
        let of = self.cx.top_keeping(ty);
        self.call_glue(Glue::AnyKeys, of, args);
        let arr = self.content(&names, sa);
        let len = Operand::Copy(proj(&arr, Proj::Field(1)));
        let len = self.rvalue_temp(Ty::U64, Rvalue::Use(len));
        let zero = cint(0, Ty::U64);
        if op == OP_COUNT {
            self.drop_glue(names, sa);
            self.terminate(Terminator::Return(len));
        } else if op == OP_NAME || op == OP_VALUE {
            let i = Operand::Copy(Place::local(index));
            let inside = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, i.clone(), len));
            let (yes, none) = (self.new_block(), self.new_block());
            self.branch(inside, yes, none);
            self.switch_to(yes);
            let name = self.elem_place(&arr, i, str_);
            if op == OP_NAME {
                let k = self.share_value(Operand::Copy(name), str_);
                self.assign(out.clone(), Rvalue::Use(k));
            } else {
                let x = self.as_any(&vp, ty);
                let (xa, k) = (self.addr(x.clone()), self.addr(name));
                let any = self.cx.any_ty();
                self.push_scope(ScopeKind::Block);
                let (xa, k) = (ty::Any::arg(xa), ty::Str::arg(k));
                let v = hooks::extra_read(self, Construct::ExtraKeys, xa, k).emit_std(self);
                self.pop_scope();
                self.store(out.clone(), v);
                self.drop_glue(x, any);
            }
            self.drop_glue(names.clone(), sa);
            self.terminate(Terminator::Return(zero));
            self.switch_to(none);
            self.drop_glue(names, sa);
            let (text, value) = match op == OP_NAME {
                true => (Some(out), None),
                false => (None, Some(out)),
            };
            self.reflect_nothing(text, value);
        } else {
            self.drop_glue(names, sa);
            self.terminate(Terminator::Return(zero));
        }
        self.switch_to(own);
    }
}

// The place of an optional field that becomes present among the keys its object has and its type
// lacks. The type's own order (key_order_word.rs) says nothing of those, which are listed after the
// fields: `extraLate` (std/lang/hooks/extra_keys.velt) notes among them that the field came after the
// ones there are.

/// What [`FnLower::late_written`] needs after a write of an optional field: the object's extra
/// keys, whether the field was present before the write, and its name.
pub(super) struct LateWrite {
    ep: Place,
    was: Operand,
    name: String,
}

impl FnLower<'_, '_> {
    /// Before a write of field `index` (at `fp`) of a value of `ty`: `None` where it is always
    /// present, or where the object keeps no keys its type lacks.
    pub(super) fn late_before_write(
        &mut self,
        fp: &Place,
        ty: TyId,
        index: u32,
    ) -> Option<LateWrite> {
        let slot = self.cx.extras_slot(ty)?;
        let TyKind::Adt(d, _) = self.cx.kind(ty) else {
            return None;
        };
        let f = self.cx.adt_def(d).fields.get(index as usize)?;
        // `Object.keys` lists no symbol key.
        if !f.optional || f.cell || f.name.starts_with('\u{FFFF}') {
            return None;
        }
        let name = f.name.clone();
        let mut ep = fp.clone();
        match ep.proj.last_mut() {
            Some(Proj::Field(x)) => *x = slot,
            _ => return None,
        }
        let present = match self.cx.is_class(ty) {
            true => self.class_present(fp, ty, index)?,
            false => {
                let t = self.cx.member_ty(ty, index);
                self.field_present(fp, ty, index, t)
            }
        };
        let was = self.rvalue_temp(Ty::Bool, Rvalue::Use(present));
        Some(LateWrite { ep, was, name })
    }

    /// After that write: a field that was absent comes after the keys the object has that its type
    /// lacks. Those a source object it was converted from holds come before every such field.
    pub(super) fn late_written(&mut self, LateWrite { ep, was, name }: LateWrite) {
        let (late, some, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(was, done, late);
        self.switch_to(late);
        let e = Operand::Copy(ep.clone());
        let e = Operand::Copy(Place::local(self.copy_to_temp(e, Ty::Ptr)));
        let has = Rvalue::Binary(BinOp::Ne, e.clone(), cint(0, Ty::Ptr));
        let has = self.rvalue_temp(Ty::Bool, has);
        self.branch(has, some, done);
        self.switch_to(some);
        self.extras_source(e, done, |_, _, _| {});
        self.extras_own(&ep);
        let e = Operand::Copy(Place::local(self.copy_to_temp(Operand::Copy(ep), Ty::Ptr)));
        self.push_scope(ScopeKind::Block);
        let name = self.str_lit(&name);
        let name = Place::local(self.copy_to_temp(name, Ty::Agg(STR_AGG)));
        let name = ty::Str::shared(name);
        hooks::extra_late(self, Construct::ExtraKeys, ty::ExtraKeys::arg(e), name).emit(self);
        self.pop_scope();
        self.goto(done);
        self.switch_to(done);
    }
}
