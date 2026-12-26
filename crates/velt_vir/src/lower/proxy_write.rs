//! Writes through typed proxies (#823, proxy_typed.rs): `s.f = v`, `s.f op= v`, and the update
//! and assignment blocks sema writes for `s.f++`, `++s.f` and `(s.f = v)` used as values, which
//! run the `get` trap at most once, as in JavaScript.

use std::collections::VecDeque;

use velt_sema::hir::{self, TyId};

use super::{cint, FnLower, Glue, Work};
use crate::vir::{Callee, Operand, Place, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// Is `e` a field of a proxiable type (a view or a typed proxy may hold it) whose value is a
    /// reference to an object no proxy stands for (an array, a function with properties, a
    /// class instance that is not proxiable)? A write into it (`c.xs[0] = 7`, `c.f.tag = "w"`)
    /// reads the field once, through the trap on a proxy, and writes into what it read: the
    /// one object, as in JavaScript (`place_indices` evaluates it as a root). Also the member of a
    /// union it holds (`c.v[0] = 7` of a `v: string | string[]`).
    pub(super) fn proxy_field_root(&mut self, e: &hir::Expr) -> bool {
        let field = match &e.kind {
            hir::ExprKind::UnwrapVariant { expr, .. } => expr,
            _ => e,
        };
        let hir::ExprKind::Field { base, index, .. } = &field.kind else {
            return false;
        };
        let bty = self.sub(base.ty);
        if !self.cx.trapped_field(bty, *index) || self.is_unit_field(bty, *index) {
            return false;
        }
        let fty = self.sub(e.ty);
        self.cx.ty(fty) == Ty::Ptr && !self.cx.proxiable(fty)
    }

    /// [`Self::proxy_field_root`] `e` evaluated ahead of the right-hand side (`place_indices`),
    /// and held for the statement: the right-hand side may put another object in the field.
    pub(super) fn proxy_root_index(&mut self, e: &hir::Expr, out: &mut VecDeque<Operand>) {
        let v = self.expr(e);
        let v = self.freeze(v, e.ty);
        let ty = self.sub(e.ty);
        if !self.dead() && self.cx.counted(ty) {
            let held = self.copy_to_temp(v.clone(), Ty::Ptr);
            let count = self.count_ptr(Operand::Copy(Place::local(held)), ty);
            self.retain_of(count, ty);
            self.own_temp(held, ty);
        }
        out.push_back(v);
    }

    /// The place of [`Self::proxy_field_root`] `e`, evaluated by `place_indices` or here.
    pub(super) fn proxy_root_place(&mut self, e: &hir::Expr, pre: &mut VecDeque<Operand>) -> Place {
        let v = match pre.pop_front() {
            Some(v) => v,
            None => self.expr(e),
        };
        let ty = self.sub(e.ty);
        self.place_of(v, ty)
    }

    /// The value of `e`, the object a field is written of. Where only the conversions of
    /// `Program::object_views` make views, an element of an array or tuple view (array_view.rs,
    /// tuple_view.rs) on the way to it may be a copy of the original's: it is written back after
    /// the assignment, as in a program without views (a `TypeError` where the original can't
    /// hold it).
    fn proxy_target(&mut self, e: &hir::Expr) -> Operand {
        if self.cx.boxing.proxies_anywhere.get() || !self.view_element(e) {
            return self.expr(e);
        }
        match &e.kind {
            hir::ExprKind::Field { base, index, .. } if self.reads_proxy(base, *index) => {
                let bty = self.sub(base.ty);
                let v = self.proxy_target(base);
                let ptr = self.rvalue_temp(Ty::Ptr, Rvalue::Use(v));
                if self.dead() {
                    return super::unit();
                }
                Operand::Copy(self.proxy_read_at(&ptr, bty, *index))
            }
            hir::ExprKind::UnwrapSome(inner, _) if self.through_proxy(inner) => {
                let (oty, ety) = (self.sub(inner.ty), self.sub(e.ty));
                let v = self.proxy_target(inner);
                if self.dead() {
                    return super::unit();
                }
                let p = self.place_of(v, oty);
                Operand::Copy(self.unwrapped_place(p, oty, ety))
            }
            hir::ExprKind::UnwrapVariant { .. } | hir::ExprKind::Downcast(_)
                if self.through_proxy(e) =>
            {
                self.expr(e)
            }
            _ => Operand::Copy(self.place_expr_with(e, &mut VecDeque::new())),
        }
    }

    /// Is the place `e` reached through an element of an array or tuple view?
    fn view_element(&mut self, e: &hir::Expr) -> bool {
        use hir::ExprKind as K;
        match &e.kind {
            K::Index { base, .. } | K::Field { base, .. } => {
                let t = self.sub(base.ty);
                self.cx.array_view(t) || self.cx.tuple_view(t) || self.view_element(base)
            }
            K::UnwrapSome(x, _) | K::UnwrapVariant { expr: x, .. } | K::Downcast(x) => {
                self.view_element(x)
            }
            _ => false,
        }
    }

    /// Is field `index` of `base` read through a trap where `base` is a view?
    fn reads_proxy(&mut self, base: &hir::Expr, index: u32) -> bool {
        let t = self.sub(base.ty);
        self.cx.trapped_field(t, index) && !self.is_unit_field(t, index)
    }

    /// Is a field of the place `e` one of those?
    fn through_proxy(&mut self, e: &hir::Expr) -> bool {
        use hir::ExprKind as K;
        match &e.kind {
            K::Field { base, index, .. } => {
                self.reads_proxy(base, *index) || self.through_proxy(base)
            }
            K::Index { base: x, .. }
            | K::UnwrapSome(x, _)
            | K::UnwrapVariant { expr: x, .. }
            | K::Downcast(x) => self.through_proxy(x),
            _ => false,
        }
    }

    /// The base of a write to a field of the proxiable `bty`, held (shared) for the statement
    /// when the right-hand side `value` may write memory (and so drop the object), and always
    /// when it holds a proxy: a trap is user code, which may drop the last other reference
    /// (a `get` trap reassigning the variable `s.f += 1` read). The hold is on the cold path.
    fn proxy_hold(&mut self, base: &hir::Expr, bty: TyId, value: &hir::Expr) -> Operand {
        let v = self.proxy_target(base);
        if self.spread_result(base) {
            return self.rvalue_temp(Ty::Ptr, Rvalue::Use(v));
        }
        if self.may_write(value) {
            let s = self.share_value(v, bty);
            let o = self.own_value(s, bty);
            return self.rvalue_temp(Ty::Ptr, Rvalue::Use(o));
        }
        let v = self.rvalue_temp(Ty::Ptr, Rvalue::Use(v));
        let slot = self.temp(Ty::Ptr);
        self.assign(Place::local(slot), Rvalue::Use(cint(0, Ty::Ptr)));
        self.own_temp(slot, bty);
        self.proxy_split(
            &v,
            |lw, u| {
                lw.retain(u);
                lw.assign(Place::local(slot), Rvalue::Use(v.clone()));
            },
            |_| {},
        );
        v
    }

    /// [`proxy_split`](Self::proxy_split) for a write to a field of `base`, held at `ptr`. The
    /// object a spread's fields are set on (`{ ...a, ...b }`) is one just made: no proxy or view
    /// stands for it, and only `hot` is lowered (#6744: the other way was most of the code of
    /// such a literal, once per field).
    fn proxy_split_write(
        &mut self,
        base: Option<&hir::Expr>,
        ptr: &Operand,
        cold: impl FnOnce(&mut Self, Operand),
        hot: impl FnOnce(&mut Self),
    ) {
        match base.is_some_and(|b| self.spread_result(b)) {
            true => hot(self),
            false => self.proxy_split(ptr, cold, hot),
        }
    }

    /// Store the owned `v` into field `index` of the proxiable `bty` value at `base`, through
    /// the `set` trap when it holds a proxy (a key write in a generic body, spread_object.rs).
    pub(super) fn proxy_store(
        &mut self,
        base: &Place,
        bty: TyId,
        index: u32,
        place: &hir::Expr,
        v: Operand,
    ) {
        let hop = self.retained_hop(base, bty);
        let ptr = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(hop)));
        self.proxy_write_at(&ptr, bty, (index, false), place, v);
    }

    /// Store the owned `v` into field `index` of the `bty` value at `ptr`, through the `set`
    /// trap when it holds a proxy. `place` is the HIR target (for a presence flag); `absent`:
    /// `v` is `Intrinsic::FieldAbsent` (`delete s.f`), which leaves the object's field absent.
    fn proxy_write_at(
        &mut self,
        ptr: &Operand,
        bty: TyId,
        (index, absent): (u32, bool),
        place: &hir::Expr,
        v: Operand,
    ) {
        let (name, fty) = self.proxy_field(bty, index);
        let fvt = self.cx.ty(fty);
        let val = self.copy_to_temp(v, fvt);
        let drops = self.cx.needs_drop(fty);
        let base = match &place.kind {
            hir::ExprKind::Field { base, .. } => Some(&**base),
            _ => None,
        };
        self.proxy_split_write(
            base,
            ptr,
            |lw, u| {
                if name.starts_with('#') {
                    return lw.proxy_private(&name);
                }
                let v = Operand::Copy(Place::local(val));
                let direct = (!absent).then(|| lw.view_field_write(&u, (bty, index), place, &v));
                lw.view_member_error(&u, &name, true);
                // The trap's error routed as a call's (proxy_routed.rs).
                if !lw.proxy_set_routed(&u, &name, &Place::local(val), fty) {
                    let key = lw.proxy_key_addr(&name);
                    let vp = lw.addr(Place::local(val));
                    let f = lw.cx.func(Work::Glue(Glue::ProxySet, fty));
                    lw.call(Callee::Func(f), vec![u, key, vp], None, false);
                }
                if let Some(done) = direct.flatten() {
                    if !lw.dead() {
                        lw.goto(done);
                    }
                    lw.switch_to(done);
                }
            },
            |lw| {
                let fp = lw.proxy_hot_place(ptr, bty, index);
                let v = Operand::Copy(Place::local(val));
                // `delete s.f`, as `store_assigned_absent` does it where the value is no proxy's.
                let gone = absent.then(|| fp.clone());
                lw.proxy_hot_store(place, fp, (bty, index), v, drops);
                if let Some(fp) = gone {
                    lw.field_deleted(place, &fp);
                }
            },
        );
    }

    /// `base.f = value` on the proxiable `bty`.
    pub(super) fn proxy_assign(
        &mut self,
        place: &hir::Expr,
        base: &hir::Expr,
        index: u32,
        value: &hir::Expr,
    ) -> Operand {
        if let Some(x) = any_to_value(value) {
            return self.proxy_assign_any(place, (base, index), value, x);
        }
        self.proxy_assign_as(place, (base, index), value, false)
    }

    /// `base.f = x as F` with `x` an `any` (`factory.__props = null as any`): on a proxy or a
    /// view, `x` itself goes to the `set` trap, as Node stores whatever value it is given (a
    /// read of the field checks it as `F`); on the object itself, it is converted to `F` first
    /// (a `TypeError` for a value that is no `F`, which this layout cannot hold).
    fn proxy_assign_any(
        &mut self,
        place: &hir::Expr,
        (base, index): (&hir::Expr, u32),
        value: &hir::Expr,
        x: &hir::Expr,
    ) -> Operand {
        let bty = self.sub(base.ty);
        let ptr = self.proxy_hold(base, bty, value);
        let xt = self.sub(x.ty);
        let v = self.consume(x);
        if self.dead() {
            return super::unit();
        }
        let xvt = self.cx.ty(xt);
        let held = Place::local(self.copy_to_temp(v, xvt));
        let (name, fty) = self.proxy_field(bty, index);
        let drops = self.cx.needs_drop(fty);
        self.proxy_split_write(
            Some(base),
            &ptr,
            |lw, u| {
                if name.starts_with('#') {
                    return lw.proxy_private(&name);
                }
                lw.view_member_error(&u, &name, true);
                let key = lw.proxy_key_addr(&name);
                let vp = lw.addr(held.clone());
                let f = lw.cx.func(Work::Glue(Glue::ProxySet, xt));
                lw.call(Callee::Func(f), vec![u, key, vp], None, false);
            },
            |lw| {
                let v = lw.any_unbox(&held, xt, fty);
                if lw.dead() {
                    return;
                }
                let fp = lw.proxy_hot_place(&ptr, bty, index);
                lw.proxy_hot_store(place, fp, (bty, index), v, drops);
            },
        );
        super::unit()
    }

    /// `base.f = value` where `f` is of one literal (`t: "x"`), which has no storage: the value
    /// goes to a proxy's `set` trap, and an object itself has nothing to store.
    pub(super) fn proxy_assign_literal(
        &mut self,
        (base, bty, index): (&hir::Expr, TyId, u32),
        value: &hir::Expr,
    ) -> Operand {
        let ptr = self.proxy_hold(base, bty, value);
        self.consume(value);
        if self.dead() {
            return super::unit();
        }
        let (name, fty) = self.proxy_field(bty, index);
        let val = self.param_slot(fty);
        self.proxy_split_write(
            Some(base),
            &ptr,
            |lw, u| {
                if name.starts_with('#') {
                    return lw.proxy_private(&name);
                }
                lw.view_member_error(&u, &name, true);
                let key = lw.proxy_key_addr(&name);
                let vp = lw.addr(val.clone());
                let f = lw.cx.func(Work::Glue(Glue::ProxySet, fty));
                lw.call(Callee::Func(f), vec![u, key, vp], None, false);
            },
            |_| {},
        );
        super::unit()
    }

    /// Store the owned `v` into field `index` of the `bty` object itself (not a proxy), at `fp`:
    /// a weak field takes its slot (weak_fields.rs).
    fn proxy_hot_store(
        &mut self,
        place: &hir::Expr,
        fp: Place,
        (bty, index): (TyId, u32),
        v: Operand,
        drops: bool,
    ) {
        match self.cx.weak_field(bty, index) {
            Some(read) => self.weak_store(fp, v, read),
            None => {
                let fty = self.cx.member_ty(bty, index);
                self.store_assigned(place, fp, v, fty, true, drops);
            }
        }
    }

    /// [`proxy_assign`](Self::proxy_assign), also giving the assigned value when `want` (the
    /// assignment used as a value: JavaScript's value is the right-hand side, with no `get`).
    fn proxy_assign_as(
        &mut self,
        place: &hir::Expr,
        (base, index): (&hir::Expr, u32),
        value: &hir::Expr,
        want: bool,
    ) -> Operand {
        let bty = self.sub(base.ty);
        let ptr = self.proxy_hold(base, bty, value);
        let v = self.consume(value);
        if self.dead() {
            return super::unit();
        }
        let v = self.detach(v, place.ty);
        let fty = self.sub(place.ty);
        let out = match (want, self.cx.tracked(fty)) {
            (false, _) => super::unit(),
            (true, false) => {
                let fvt = self.cx.ty(fty);
                Operand::Copy(Place::local(self.copy_to_temp(v.clone(), fvt)))
            }
            (true, true) => {
                let s = self.share_value(v.clone(), fty);
                self.own_value(s, fty)
            }
        };
        self.proxy_write_at(
            &ptr,
            bty,
            (index, super::field_absent::is_field_absent(value)),
            place,
            v,
        );
        out
    }

    /// `base.f op= value` on the proxiable `bty`: the read, the right-hand side, the write.
    pub(super) fn proxy_compound(
        &mut self,
        op: hir::BinOp,
        place: &hir::Expr,
        (base, index): (&hir::Expr, u32),
        value: &hir::Expr,
    ) -> Operand {
        self.proxy_update(op, place, (base, index), value, None);
        super::unit()
    }

    /// [`proxy_compound`](Self::proxy_compound), also giving the field's old value
    /// (`want_old`, a postfix update used as a value) or its new one (a prefix update): the
    /// `get` trap runs once, as in JavaScript. `None` gives unit.
    fn proxy_update(
        &mut self,
        op: hir::BinOp,
        place: &hir::Expr,
        (base, index): (&hir::Expr, u32),
        value: &hir::Expr,
        want_old: Option<bool>,
    ) -> Operand {
        let bty = self.sub(base.ty);
        let ptr = self.proxy_hold(base, bty, value);
        let (_, fty) = self.proxy_field(bty, index);
        let old = self.proxy_read_at(&ptr, bty, index);
        let fvt = self.cx.ty(fty);
        let old = self.copy_to_temp(Operand::Copy(old), fvt);
        let r = self.expr(value);
        if self.dead() {
            return super::unit();
        }
        let v = self.binop(op, Operand::Copy(Place::local(old)), r, place.ty, place.ty);
        let v = match self.cx.tracked(fty) {
            true => self.take_owned(v),
            false => v,
        };
        let out = match want_old {
            Some(true) => Operand::Copy(Place::local(old)),
            Some(false) => Operand::Copy(Place::local(self.copy_to_temp(v.clone(), fvt))),
            None => super::unit(),
        };
        self.proxy_write_at(&ptr, bty, (index, false), place, v);
        out
    }

    /// `s.f++` / `++s.f` used as a value on the proxiable type of `s`, which sema writes as
    /// `{ let tmp = s.f; s.f += 1; tmp }` / `{ s.f += 1; s.f }`: one `get` trap, as in
    /// JavaScript, instead of a second read; and `(s.f = v)` / `(s.f op= v)` used as a value,
    /// `{ s.f = v; s.f }`: the value is `v` (or the computed one), without a read. `None` when
    /// `b` is not such a block.
    pub(super) fn proxy_update_block(&mut self, b: &hir::Block) -> Option<Operand> {
        if !self.cx.has_proxies() {
            return None;
        }
        let value = b.value.as_deref()?;
        let (ca, old) = match b.stmts.as_slice() {
            [hir::Stmt {
                kind:
                    hir::StmtKind::Let {
                        local,
                        init: Some(read),
                    },
                ..
            }, hir::Stmt {
                kind: hir::StmtKind::Expr(ca),
                ..
            }] => {
                let hir::ExprKind::Local(l, _) = &value.kind else {
                    return None;
                };
                (l == local).then_some(())?;
                (ca, read)
            }
            [hir::Stmt {
                kind: hir::StmtKind::Expr(ca),
                ..
            }] => (ca, value),
            _ => return None,
        };
        let want_old = !std::ptr::eq(old, value);
        if let hir::ExprKind::Assign { place, value: rhs } = &ca.kind {
            let hir::ExprKind::Field { base, index, .. } = &place.kind else {
                return None;
            };
            let bty = self.sub(base.ty);
            if want_old
                || !same_place(place, value)
                || !self.cx.trapped_field(bty, *index)
                || self.is_unit_field(bty, *index)
            {
                return None;
            }
            return Some(
                self.with_view_writes(|lw| lw.proxy_assign_as(place, (base, *index), rhs, true)),
            );
        }
        let hir::ExprKind::CompoundAssign {
            op,
            place,
            value: one,
        } = &ca.kind
        else {
            return None;
        };
        let hir::ExprKind::Field { base, index, .. } = &place.kind else {
            return None;
        };
        let bty = self.sub(base.ty);
        let fty = self.sub(place.ty);
        // A postfix update's old value is its `let`; a prefix one (or `(s.f op= v)`) gives the
        // new value, whatever the operand.
        let simple = match want_old {
            true => {
                matches!(one.kind, hir::ExprKind::Lit(_))
                    && matches!(op, hir::BinOp::Add | hir::BinOp::Sub)
            }
            false => true,
        } && same_place(place, old);
        if !simple
            || !self.cx.trapped_field(bty, *index)
            || self.is_unit_field(bty, *index)
            || self.cx.needs_drop(fty)
        {
            return None;
        }
        Some(self.with_view_writes(|lw| {
            lw.proxy_update(*op, place, (base, *index), one, Some(want_old))
        }))
    }
}

/// Do `a` and `b` name the same place (locals, globals, and fields, elements and narrowed
/// payloads of them, with indices that are locals or literals, as sema hoists them for an
/// update), so reading one reads the other? Conservative: `false` for anything else.
fn same_place(a: &hir::Expr, b: &hir::Expr) -> bool {
    use hir::ExprKind as K;
    match (&a.kind, &b.kind) {
        (K::Local(x, _), K::Local(y, _)) => x == y,
        (K::Global(x), K::Global(y)) => x == y,
        (
            K::Field {
                base: x, index: i, ..
            },
            K::Field {
                base: y, index: j, ..
            },
        ) => i == j && same_place(x, y),
        (
            K::Index {
                base: x, index: i, ..
            },
            K::Index {
                base: y, index: j, ..
            },
        ) => same_index(i, j) && same_place(x, y),
        (K::UnwrapSome(x, _), K::UnwrapSome(y, _)) | (K::Downcast(x), K::Downcast(y)) => {
            same_place(x, y)
        }
        (
            K::UnwrapVariant {
                expr: x,
                variant: i,
                ..
            },
            K::UnwrapVariant {
                expr: y,
                variant: j,
                ..
            },
        ) => i == j && same_place(x, y),
        _ => false,
    }
}

/// Are `a` and `b` the same index: one local, or equal literals?
fn same_index(a: &hir::Expr, b: &hir::Expr) -> bool {
    use hir::ExprKind as K;
    match (&a.kind, &b.kind) {
        (K::Local(x, _), K::Local(y, _)) => x == y,
        (K::Lit(x), K::Lit(y)) => x == y && a.ty == b.ty,
        _ => false,
    }
}

/// The `any` that `value` converts with `AnyTo` to a type that is not dynamic, if it is one.
fn any_to_value(value: &hir::Expr) -> Option<&hir::Expr> {
    match &value.kind {
        hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::AnyTo),
            args,
        } => match args.as_slice() {
            [x] => Some(x),
            _ => None,
        },
        _ => None,
    }
}
