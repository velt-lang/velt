//! Reads of a class field that may hold nothing (`hir::Program::unset_fields`, #4082): a
//! constructor let `this` escape before assigning it, so code may read it while its slot is
//! still empty, where JavaScript reads `undefined`. Every value read of such a field (`field_expr`),
//! each one a place is formed through (`a.box.v`, `place.rs` `place_expr_with`) and each
//! destructuring of it (`pattern.rs`) tests the slot (its first word is zero, as
//! `Intrinsic::FieldUnset` tests it) and stops with the `TypeError` Node throws there, named as
//! written: `Cannot read properties of undefined (reading 'v')` where a member of it is read or a
//! method of it called, `a.f is not a function` where it is called, else `a.f is read before the
//! constructor assigns it`. A store to the field (`unset_exempt`) isn't a read. A field of a type
//! parameter is tested only where it is instantiated with one of the slot types
//! ([`FnLower::unset_slot_ty`]: a class, a `Map`, a function, an interface, `object`, `Function`).

use velt_sema::hir::{self, TyId, TyKind, UseMode};

use super::rt::Rt;
use super::{cint, FnLower};
use crate::vir::{BinOp, Operand, Place, Proj, Rvalue, Ty};

/// How the value of a tested read is used, as its parent's lowering records it for the read
/// lowered next (`FnLower::unset_use`).
#[derive(Clone, Debug)]
pub(super) enum UnsetUse {
    /// A member of it is read, or a method of it called: the member's name.
    Member(String),
    /// It is called.
    Call,
}

impl FnLower<'_, '_> {
    /// `base.index` as a value, with its slot tested when the field may hold nothing (module
    /// docs).
    pub(super) fn field_expr(&mut self, base: &hir::Expr, index: u32, mode: UseMode) -> Operand {
        let bty = self.sub(base.ty);
        let tested = self.unset_tested(bty, index);
        // A member of a tested field read through this one (`a.box.v`).
        if self.unset_tested_base(base) {
            let member = self.unset_field_name(bty, index);
            self.note_unset_use(base, UnsetUse::Member(member));
        }
        let v = self.field_expr_untested(base, index, mode);
        if tested {
            if let Operand::Copy(p) = &v {
                let msg = self.unset_message(base, bty, index);
                let fty = self.cx.member_ty(bty, index);
                self.test_unset(p.clone(), fty, &msg);
            }
        }
        v
    }

    /// Whether field `index` of a `bty` value is one whose reads are tested here.
    pub(super) fn unset_tested(&mut self, bty: TyId, index: u32) -> bool {
        if self.cx.hir.unset_fields.is_empty() {
            return false;
        }
        let TyKind::Adt(d, _) = self.cx.kind(bty) else {
            return false;
        };
        if !self.cx.hir.unset_fields.contains(&(d, index)) {
            return false;
        }
        let fty = self.cx.member_ty(bty, index);
        self.unset_slot_ty(fty)
    }

    /// Is `t` a type whose set value never has 0 in its first word, so a zero there is a slot a
    /// constructor left unset: a class instance, a `Map`, a function, or an interface value
    /// that holds an object or a box (an interface, `object`, `Function`; sema `dyn_slot`, #4273),
    /// not `any` or `unknown`, which may hold a primitive there.
    pub(super) fn unset_slot_ty(&mut self, t: TyId) -> bool {
        if self.cx.is_class(t) {
            return true;
        }
        // A boxed value (an array, an object type) is the pointer to its box (#4285).
        if self.cx.boxed(t) {
            return true;
        }
        match self.cx.kind(t) {
            TyKind::Map(..) | TyKind::FnPtr { .. } | TyKind::Closure(_) => true,
            TyKind::Promise(..) | TyKind::Symbol | TyKind::Shared(_) => true,
            // An inline tuple or object type holding one (at any position or depth): that
            // part's slot tells (`slot_part`).
            TyKind::Tuple(_) | TyKind::Adt(..) => self.slot_part(t).is_some(),
            TyKind::Dyn(d, _) => {
                let hir = self.cx.hir;
                let any = hir.any_impl.map(|i| hir.impls[i as usize].iface);
                Some(d) != any && Some(d) != hir.unknown
            }
            _ => false,
        }
    }

    /// The `TypeError` of a read of `base.index` that found the slot empty, by the use its
    /// parent recorded for it (`note_unset_use`).
    pub(super) fn unset_message(&mut self, base: &hir::Expr, bty: TyId, index: u32) -> String {
        let field = self.unset_field_name(bty, index);
        let used = match self.unset_use.take() {
            Some((s, i, u)) if s == base.span && i == index => Some(u),
            other => {
                self.unset_use = other;
                None
            }
        };
        if let Some(UnsetUse::Member(m)) = &used {
            return format!("TypeError: Cannot read properties of undefined (reading '{m}')");
        }
        let path = match self.narrowed_path_name(base) {
            Some(root) => format!("{root}.{field}"),
            None => format!("(intermediate value).{field}"),
        };
        match used {
            Some(UnsetUse::Call) => format!("TypeError: {path} is not a function"),
            _ => format!("TypeError: {path} is read before the constructor assigns it"),
        }
    }

    /// The message of a destructuring of field `index` of a `ty` value that found it empty.
    pub(super) fn unset_bound_message(&mut self, ty: TyId, index: u32) -> String {
        let field = self.unset_field_name(ty, index);
        let class = match self.cx.kind(ty) {
            TyKind::Adt(d, _) => match self.cx.hir.def(d) {
                hir::Def::Adt(a) => a.name.rsplit("::").next().unwrap_or("").to_string(),
                _ => String::new(),
            },
            _ => String::new(),
        };
        format!("TypeError: {class}.{field} is read before the constructor assigns it")
    }

    /// Whether `x` is a field read whose use is worth recording (any program with tested
    /// fields).
    pub(super) fn unset_tested_base(&self, x: &hir::Expr) -> bool {
        matches!(x.kind, hir::ExprKind::Field { .. }) && !self.cx.hir.unset_fields.is_empty()
    }

    pub(super) fn unset_field_name(&mut self, ty: TyId, index: u32) -> String {
        match self.cx.kind(ty) {
            TyKind::Adt(d, _) => match self.cx.hir.def(d) {
                hir::Def::Adt(a) => {
                    (a.fields.get(index as usize)).map_or(String::new(), |f| f.name.clone())
                }
                _ => String::new(),
            },
            // A tuple's element is named by its index, as JavaScript names it (`a.f[1]`).
            TyKind::Tuple(_) => index.to_string(),
            _ => String::new(),
        }
    }

    /// Records that the read `x` lowered next is used as `u` (for its message), when it is a
    /// field read.
    pub(super) fn note_unset_use(&mut self, x: &hir::Expr, u: UnsetUse) {
        if self.cx.hir.unset_fields.is_empty() {
            return;
        }
        if let hir::ExprKind::Field { base, index, .. } = &x.kind {
            self.unset_use = Some((base.span, *index, u));
        }
    }

    /// Records how a call uses a field read as its callee (`a.f()`) or its receiver
    /// (`a.box.m()`), for its message.
    pub(super) fn note_call_use(&mut self, callee: &hir::Callee, args: &[hir::Expr]) {
        if self.cx.hir.unset_fields.is_empty() {
            return;
        }
        // A method of an interface field (`a.shape.area()`, #4273): named by the interface.
        if let (hir::Callee::Dyn { slot, .. }, Some(recv)) = (callee, args.first()) {
            let t = self.sub(recv.ty);
            if let TyKind::Dyn(i, _) = self.cx.kind(t) {
                if let hir::Def::Interface(idef) = self.cx.hir.def(i) {
                    if let Some(m) = idef.methods.get(*slot as usize) {
                        let name = m.name.clone();
                        self.note_unset_use(recv, UnsetUse::Member(name));
                    }
                }
            }
            return;
        }
        let method = match callee {
            hir::Callee::Indirect(f) => return self.note_unset_use(f, UnsetUse::Call),
            hir::Callee::Def(d, _) => match self.cx.hir.def(*d) {
                hir::Def::Fn(f) if f.self_ty.is_some() => Some(*d),
                _ => None,
            },
            hir::Callee::Virtual { slot } => args.first().and_then(|a| {
                let t = self.sub(a.ty);
                match self.cx.kind(t) {
                    TyKind::Adt(c, _) => match self.cx.hir.def(c) {
                        hir::Def::Adt(ad) => ad.vtable.get(*slot as usize).copied(),
                        _ => None,
                    },
                    _ => None,
                }
            }),
            _ => None,
        };
        let (Some(m), Some(mut recv)) = (method, args.first()) else {
            return;
        };
        // An inherited method's receiver is the field read, upcast to the method's class.
        while let hir::ExprKind::Upcast(x) = &recv.kind {
            recv = x;
        }
        let hir::Def::Fn(f) = self.cx.hir.def(m) else {
            return;
        };
        let name = f.name.rsplit(['.', ':']).next().unwrap_or("").to_string();
        self.note_unset_use(recv, UnsetUse::Member(name));
    }

    /// Whether field `index` of a `ty` value is one whose slot may hold nothing
    /// (`unset_tested`), for the generated code that walks or copies fields.
    pub(super) fn unset_slot(&mut self, ty: TyId, index: u32) -> bool {
        self.unset_tested(ty, index)
    }

    /// For generated code that walks or copies fields (glue: `any` reads, printing,
    /// reflection, cloning, comparing): where field `index` of a `ty` value, at `fp`, may hold
    /// nothing and its slot holds nothing, runs `unset` instead of what follows: it reads the
    /// field as JavaScript's `undefined` (boxes it, prints it, skips it), and either ends its
    /// block or falls through to where the code after the field goes on. Returns that block
    /// (the caller jumps to it when the field is done) when the field is tested, else `None`
    /// and nothing is emitted.
    pub(super) fn when_unset(
        &mut self,
        fp: &Place,
        ty: TyId,
        index: u32,
        unset: impl FnOnce(&mut Self),
    ) -> Option<crate::vir::BlockId> {
        if !self.unset_slot(ty, index) {
            return None;
        }
        let fty = self.cx.member_ty(ty, index);
        let empty = self.slot_empty(fp.clone(), fty);
        let (none, set, after) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(empty, none, set);
        self.switch_to(none);
        unset(self);
        if !self.dead() {
            self.goto(after);
        }
        self.switch_to(set);
        Some(after)
    }

    /// Ends the field's set path at `after` (from `when_unset`) and goes on there.
    pub(super) fn unset_join(&mut self, after: Option<crate::vir::BlockId>) {
        if let Some(b) = after {
            if !self.dead() {
                self.goto(b);
            }
            self.switch_to(b);
        }
    }

    /// The first part (element or field, by index) of an inline tuple or object type `t` whose
    /// type is a slot type (`unset_slot_ty`): a set value has a nonzero word there. `None` for
    /// any other type, and for a boxed one (its box pointer is the slot).
    fn slot_part(&mut self, t: TyId) -> Option<(u32, TyId)> {
        if self.cx.boxed(t) {
            return None;
        }
        let parts: Vec<TyId> = match self.cx.kind(t) {
            TyKind::Tuple(es) => es,
            TyKind::Adt(d, _) => match self.cx.hir.def(d) {
                hir::Def::Adt(a) if a.kind != hir::AdtKind::Class => {
                    let n = a.fields.len() as u32;
                    (0..n).map(|i| self.cx.member_ty(t, i)).collect()
                }
                _ => return None,
            },
            _ => return None,
        };
        (parts.into_iter().enumerate())
            .find(|&(_, e)| self.unset_slot_ty(e))
            .map(|(i, e)| (i as u32, e))
    }

    /// Whether the slot at `p`, of slot type `t` (`unset_slot_ty`), holds nothing: its first
    /// word is zero; for an inline tuple or object type, that of its first part of a slot type
    /// (`slot_part`), wherever its layout puts it.
    pub(super) fn slot_empty(&mut self, mut p: Place, mut t: TyId) -> Operand {
        while let Some((i, e)) = self.slot_part(t) {
            p = self.field_place(&p, t, i);
            t = e;
        }
        let at = self.rvalue_temp(Ty::Ptr, Rvalue::AddrOf(p));
        let Operand::Copy(at) = at else {
            super::ice("a temporary is a copy")
        };
        let word = Operand::Copy(crate::lower::operand::proj(&at, Proj::Deref(Ty::U64)));
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, word, cint(0, Ty::U64)))
    }

    /// Stops with `msg` when the slot at `p`, of type `t`, holds nothing (`slot_empty`).
    pub(super) fn test_unset(&mut self, p: Place, t: TyId, msg: &str) {
        let unset = self.slot_empty(p, t);
        let (stop, go) = (self.new_block(), self.new_block());
        self.branch(unset, stop, go);
        self.switch_to(stop);
        let a = self.panic_text(msg);
        self.call_rt(Rt::Panic, vec![a], None);
        self.switch_to(go);
    }

    /// Is the HIR `place` an `any` / `unknown` field that starts as the immortal `undefined`
    /// (`alloc_object_raw`, #4285)? A store to it drops the old value only when it isn't that.
    pub(super) fn starts_undefined(&mut self, place: &hir::Expr) -> bool {
        let hir::ExprKind::Field { base, index, .. } = &place.kind else {
            return false;
        };
        if self.cx.hir.unset_fields.is_empty() {
            return false;
        }
        let bt = self.sub(base.ty);
        let TyKind::Adt(d, _) = self.cx.kind(bt) else {
            return false;
        };
        let fty = self.cx.member_ty(bt, *index);
        self.cx.hir.unset_fields.contains(&(d, *index))
            && self.cx.is_dynamic(fty)
            && !self.cx.is_narrow_dynamic(fty)
    }

    /// Drops the `any` at `p` unless it holds the immortal `undefined` (`Cx::undefined_box`):
    /// a compare, no call.
    pub(super) fn drop_unless_undefined(&mut self, p: Place, ty: TyId) {
        let s = Operand::Const(crate::vir::Const::Static(self.cx.undefined_box()), Ty::Ptr);
        let data = Operand::Copy(crate::lower::operand::proj(&p, Proj::Field(0)));
        let other = self.rvalue_temp(Ty::Bool, Rvalue::Binary(crate::vir::BinOp::Ne, data, s));
        let (drop, done) = (self.new_block(), self.new_block());
        self.branch(other, drop, done);
        self.switch_to(drop);
        self.drop_glue(p, ty);
        self.goto(done);
        self.switch_to(done);
    }
}
