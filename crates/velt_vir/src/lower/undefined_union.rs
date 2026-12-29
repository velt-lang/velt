//! The `undefined` of a union field a constructor leaves unset (#4191). Where a constructor lets
//! `this` escape before it assigns a field of a union with an object member (`Box | string`),
//! JavaScript reads `undefined` there, passes it on and throws a `TypeError` where it is used as
//! an object. Such a field starts with a tag after the union's members' ([`FnLower::undefined_tag`]),
//! which no value has: a test of a member is false for it, and copies and drops find nothing to
//! count. `typeof`, truthiness, `??` and `=== undefined` ask for it first (velt_sema
//! maybe_undefined.rs, `Intrinsic::MayBeUndefined`). A use that needs a member and finds none
//! ([`FnLower::no_member`]) stops with the `TypeError`. A program without such a field, and a union
//! type no such field has, gets none of this.

use std::rc::Rc;

use velt_sema::hir::{self, TyId, TyKind};

use super::{cint, Cx, FnLower, ScopeKind};
use crate::lower::record::Overview;
use crate::vir::{BlockId, Const, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// Where Node reads a member of `undefined`; which one isn't known where no member is found.
const NO_MEMBER: &str = "TypeError: Cannot read properties of undefined";

/// The unions a program's values may be `undefined` in, by the fields a constructor may leave unset.
#[derive(Default)]
pub(super) struct UndefinedUnions {
    /// The members of each such field's union.
    fields: Vec<Vec<TyId>>,
    /// Such a field's type has type parameters, which may stand for any union.
    generic: bool,
}

impl Cx<'_> {
    /// Is `d` a class no value is of: by units, one of a std module the program doesn't have
    /// (`AdtDef::absent`)?
    pub(super) fn absent_class(&mut self, d: hir::DefId) -> bool {
        super::record::answer(
            "absent_class",
            d,
            |_| matches!(self.hir.def(d), hir::Def::Adt(a) if a.absent),
        )
    }

    fn undefined_unions(&mut self, o: Overview<'_>) -> Rc<UndefinedUnions> {
        if let Some(u) = &self.undefined_unions {
            return u.clone();
        }
        let hir = self.hir;
        let mut out = UndefinedUnions::default();
        let mut unset: Vec<_> = hir.unset_fields().all(o).copied().collect();
        unset.sort_unstable_by_key(|(d, i)| (d.0, *i));
        for (d, i) in unset {
            let hir::Def::Adt(a) = hir.def(d) else {
                continue;
            };
            let Some(f) = a.fields.get(i as usize) else {
                continue;
            };
            if self.mentions_params(f.ty) {
                out.generic = true;
            } else if self.is_union(f.ty) {
                let members = self.members_of(f.ty);
                out.fields.push(members);
            }
        }
        let out = Rc::new(out);
        self.undefined_unions = Some(out.clone());
        out
    }

    fn members_of(&mut self, t: TyId) -> Vec<TyId> {
        let TyKind::Adt(d, _) = self.kind(t) else {
            return vec![];
        };
        let n = self.enum_def(d).variants.len() as u32;
        (0..n).flat_map(|v| self.variant_tys(t, v)).collect()
    }

    /// Is `t` a union whose values may be `undefined`: one a field a constructor may leave unset
    /// has as its type, or one with a member of it, which its value may be converted to?
    pub(super) fn may_be_undefined_union(&mut self, t: TyId) -> bool {
        if self.hir.unset_fields().is_empty() || !self.is_union(t) {
            return false;
        }
        super::record::answer("undefined_union", t, |o| {
            let unions = self.undefined_unions(o);
            if unions.generic || unions.fields.is_empty() {
                return unions.generic;
            }
            let members = self.members_of(t);
            (unions.fields.iter()).any(|f| f.iter().any(|m| members.contains(m)))
        })
    }
}

impl FnLower<'_, '_> {
    /// The tag a field of the union type `t` starts with where a constructor may leave it unset:
    /// the one after the members'. `None` for a union without a member of a slot type
    /// (`unset_slot_ty`), whose zero is a value (`""` of `string | number`), and any other type.
    pub(super) fn undefined_tag(&mut self, t: TyId) -> Option<Operand> {
        if !self.cx.is_union(t) {
            return None;
        }
        let n = self.union_len(t);
        let object = (0..n).any(|v| match self.cx.variant_tys(t, v)[..] {
            [p] => self.unset_slot_ty(p),
            _ => false,
        });
        object.then(|| cint(i128::from(n), Ty::U32))
    }

    /// May a value of type `t` be `undefined` that no type says: a union, or an array
    /// (undefined_array.rs)?
    pub(super) fn may_be_undefined(&mut self, t: TyId) -> bool {
        self.cx.may_be_undefined_array(t)
            || self.cx.may_be_undefined_union(t) && self.undefined_tag(t).is_some()
    }

    /// The arms of a match over a value of type `t` that a value can take: without the one for
    /// `undefined` where `t` never holds it, and by units those for std's classes the program
    /// doesn't have (`AdtDef::absent`): which they are isn't known while the bodies are checked, so
    /// a match over every class (`Object.getPrototypeOf` of an `any`) has an arm for each.
    pub(super) fn live_arms<'a>(&mut self, arms: &'a [hir::Arm], t: TyId) -> Vec<&'a hir::Arm> {
        let u = self.present_ty(t);
        let keep = arms.iter().any(|a| self.takes_undefined(&a.pat, t)) && self.holds_undefined(u);
        (arms.iter())
            .filter(|a| (keep || !self.takes_undefined(&a.pat, t)) && !self.absent_class(&a.pat))
            .collect()
    }

    /// Does `p` test for a class no value is of?
    fn absent_class(&mut self, p: &hir::Pat) -> bool {
        match p.kind {
            hir::PatKind::InstanceOf(d) => self.cx.absent_class(d),
            _ => false,
        }
    }

    /// Is `p` the pattern of the arm only `undefined` takes (velt_sema maybe_undefined.rs
    /// `undefined_arm`), in a match over a value of type `t`? Also where `t` is no union here: one
    /// whose members are one type (`number | USD`) is that type.
    pub(super) fn takes_undefined(&mut self, p: &hir::Pat, t: TyId) -> bool {
        matches!(p.kind, hir::PatKind::Wildcard) && self.cx.is_never(p.ty) && !self.cx.is_never(t)
    }

    /// The value of a match of type `t` in the arm `undefined` takes, where that arm converts it
    /// (velt_sema `undefined_converted`: its body is `never`): `undefined` in an `any`, an `unknown`,
    /// a union or a `T | undefined`, else the falsy value of a primitive type.
    pub(super) fn converted_undefined(&mut self, t: TyId) -> Operand {
        let vt = self.cx.ty(t);
        if self.cx.is_dynamic(t) {
            let out = Place::local(self.temp(vt));
            self.any_nothing_into(hir::Nothing::Undefined, &out);
            return Operand::Copy(out);
        }
        match self.cx.kind(t) {
            TyKind::Option(..) => self.undefined_nothing(t),
            _ if self.cx.is_union(t) => self.undefined_of(t),
            _ => self.zero_value(vt),
        }
    }

    /// Goes on where the value of type `t` at `p` is `undefined`, else at `fail`.
    pub(super) fn test_undefined(&mut self, p: &Place, t: TyId, fail: BlockId) {
        let u = self.present_ty(t);
        let mut p = p.clone();
        if u != t {
            let some = self.option_is_some(&p, t);
            let next = self.new_block();
            self.branch(some, next, fail);
            self.switch_to(next);
            p = self.some_payload(&p, t);
        }
        let is = self.slot_empty(p, u);
        let next = self.new_block();
        self.branch(is, next, fail);
        self.switch_to(next);
    }

    fn present_ty(&mut self, t: TyId) -> TyId {
        match self.cx.kind(t) {
            TyKind::Option(p, _) => p,
            _ => t,
        }
    }

    /// `undefined` converted to the union type `t`: its tag there, or the zero of a union without
    /// one (`string | number`), a value as for a field of that type. A union whose values aren't
    /// tested for it can't take it: the program stops.
    pub(super) fn undefined_of(&mut self, t: TyId) -> Operand {
        let vt = self.cx.ty(t);
        let Some(tag) = self.undefined_tag(t) else {
            return self.falsy_union(t);
        };
        if !self.may_be_undefined(t) {
            self.no_member_panic();
            let next = self.new_block();
            self.switch_to(next);
        }
        let v = Place::local(self.temp(vt));
        let at = super::operand::proj(&v, Proj::Field(0));
        self.assign(at, Rvalue::Use(tag));
        Operand::Copy(v)
    }

    /// The falsy value of the first primitive member of the union `t`: text before the others, as
    /// the zero of a field of such a type reads.
    fn falsy_union(&mut self, t: TyId) -> Operand {
        let n = self.union_len(t);
        let members: Vec<TyId> = (0..n).map(|v| self.cx.variant_tys(t, v)[0]).collect();
        let text = (members.iter()).position(|m| matches!(self.cx.kind(*m), TyKind::Str));
        let first = members.iter().position(|m| self.primitive_member(*m));
        let k = text.or(first).unwrap_or(0);
        let vt = self.cx.ty(members[k]);
        let zero = self.zero_value(vt);
        self.union_value(t, k as u32, zero, members[k])
    }

    /// `undefined` as a value of the union or option type `t`. An option's payload is a union with
    /// the tag too: what assigned it narrowed the variable to its payload, which is read then.
    pub(super) fn undefined_nothing(&mut self, t: TyId) -> Operand {
        let none = self.none_value(t);
        let u = self.present_ty(t);
        let tag = match u != t && self.may_be_undefined(u) {
            true => self.undefined_tag(u),
            false => None,
        };
        let Some(tag) = tag else {
            return none;
        };
        let vt = self.cx.ty(t);
        let v = Place::local(self.copy_to_temp(none, vt));
        let payload = self.some_payload(&v, t);
        self.assign(
            super::operand::proj(&payload, Proj::Field(0)),
            Rvalue::Use(tag),
        );
        Operand::Copy(v)
    }

    /// The union the member read `e` (also shared) is of, and its type, where that may be
    /// `undefined`.
    pub(super) fn undefined_union_of<'a>(
        &mut self,
        e: &'a hir::Expr,
    ) -> Option<(&'a hir::Expr, TyId)> {
        let mut e = super::unset_reads::unshared(e);
        // A member made a union again (`x === this.u` with `x` narrowed).
        while let hir::ExprKind::Upcast(x) = &e.kind {
            e = super::unset_reads::unshared(x);
        }
        let hir::ExprKind::UnwrapVariant { expr, .. } = &e.kind else {
            return None;
        };
        let t = self.sub(expr.ty);
        self.may_be_undefined(t).then_some((&**expr, t))
    }

    /// Where the member read `e` is of a union that is `undefined`, runs `undefined` instead of
    /// what follows (`unset_join`), which then reads the member.
    pub(super) fn when_union_undefined(
        &mut self,
        e: &hir::Expr,
        undefined: impl FnOnce(&mut Self),
    ) -> Option<BlockId> {
        let (union, t) = self.undefined_union_of(e)?;
        let p = self.place_expr(union);
        Some(self.when_slot_empty(&p, t, undefined))
    }

    /// `lhs op rhs`, of type `ty`; `==` and `!=` ask for `undefined` first ([`Self::undefined_eq`]).
    pub(super) fn binary_of(
        &mut self,
        op: hir::BinOp,
        lhs: &hir::Expr,
        rhs: &hir::Expr,
        ty: TyId,
    ) -> Operand {
        if let Some(v) = self.float_param_ordering(op, lhs, rhs, ty) {
            return v;
        }
        if let Some(v) = self.any_string_test(op, lhs, rhs) {
            return v;
        }
        let compare = |lw: &mut Self| {
            let later = lw.later_of(rhs);
            let l = lw.expr_held(lhs, later);
            let r = lw.expr(rhs);
            lw.binop(op, l, r, lhs.ty, ty)
        };
        match op {
            hir::BinOp::Eq => self.compared(true, (lhs, rhs), compare),
            hir::BinOp::NotEq => self.compared(false, (lhs, rhs), compare),
            _ => compare(self),
        }
    }

    /// The value `build` makes of the member read `e`, of type `ty`, in an owned temporary: a union
    /// or an option again, which is `undefined` (an option's nothing) where `e`'s union is. `None`
    /// for a value that isn't one of those.
    pub(super) fn undefined_kept(
        &mut self,
        e: &hir::Expr,
        ty: TyId,
        build: impl FnOnce(&mut Self) -> Operand,
    ) -> Option<Operand> {
        self.undefined_union_of(e)?;
        // A union of primitives has no `undefined`: the member's falsy value goes into it.
        let u = self.present_ty(ty);
        self.undefined_tag(u)?;
        let vt = self.cx.ty(ty);
        let out = self.temp(vt);
        let at = Place::local(out);
        let after = self.when_union_undefined(e, |lw| {
            let undefined = lw.undefined_nothing(ty);
            lw.assign(at.clone(), Rvalue::Use(undefined));
        });
        self.push_scope(ScopeKind::Temps);
        let v = build(self);
        if let Operand::Copy(p) = &v {
            self.take_temp(p);
        }
        self.assign(at.clone(), Rvalue::Use(v));
        self.pop_scope();
        self.unset_join(after);
        self.own_temp(out, ty);
        Some(Operand::Copy(at))
    }

    /// The member read `e` as an `any` or `unknown` of type `ty` (implementation `impl_index`),
    /// `undefined` where its union is; `None` for any other value.
    pub(super) fn undefined_to_dyn(
        &mut self,
        e: &hir::Expr,
        impl_index: u32,
        ty: TyId,
    ) -> Option<Operand> {
        if !self.cx.is_dynamic(ty)
            || self.cx.is_narrow_dynamic(ty)
            || !self.cx.is_any_impl(impl_index)
        {
            return None;
        }
        self.undefined_union_of(e)?;
        let vt = self.cx.ty(ty);
        let out = self.temp(vt);
        let at = Place::local(out);
        let after =
            self.when_union_undefined(e, |lw| lw.any_nothing_into(hir::Nothing::Undefined, &at));
        self.push_scope(ScopeKind::Temps);
        let v = self.member_to_dyn(e, impl_index, ty);
        // What the join owns, as the `undefined` frees nothing.
        let owned = matches!(&v, Operand::Copy(p) if self.take_temp(p));
        self.assign(at.clone(), Rvalue::Use(v));
        self.pop_scope();
        self.unset_join(after);
        if owned {
            self.own_temp(out, ty);
        }
        Some(Operand::Copy(at))
    }

    /// `a == b` (`eq`, else `a != b`), given by `compare`: [`Self::undefined_eq`] where a side may
    /// be `undefined`.
    pub(super) fn compared(
        &mut self,
        eq: bool,
        (a, b): (&hir::Expr, &hir::Expr),
        compare: impl FnOnce(&mut Self) -> Operand,
    ) -> Operand {
        match [a, b]
            .into_iter()
            .any(|x| self.undefined_union_of(x).is_some())
        {
            true => self.undefined_eq(eq, (a, b), compare),
            false => compare(self),
        }
    }

    /// `a == b` (`eq`, else `a != b`), given by `compare`, where a side is a member read of a
    /// union that may be `undefined`: that equals no value but another `undefined`. The other side
    /// is evaluated all the same.
    fn undefined_eq(
        &mut self,
        eq: bool,
        (a, b): (&hir::Expr, &hir::Expr),
        compare: impl FnOnce(&mut Self) -> Operand,
    ) -> Operand {
        let out = Place::local(self.temp(Ty::Bool));
        let mut joins = vec![];
        for (side, other) in [(a, b), (b, a)] {
            joins.push(self.when_union_undefined(side, |lw| {
                lw.push_scope(ScopeKind::Temps);
                let both = lw.undefined_value(other);
                let answer = match eq {
                    true => Rvalue::Use(both),
                    false => Rvalue::Unary(crate::vir::UnOp::Not, both),
                };
                lw.assign(out.clone(), answer);
                lw.pop_scope();
            }));
        }
        self.push_scope(ScopeKind::Temps);
        let v = compare(self);
        let v = self.pop_temps(v, Ty::Bool);
        self.assign(out.clone(), Rvalue::Use(v));
        joins.into_iter().rev().for_each(|j| self.unset_join(j));
        Operand::Copy(out)
    }

    /// Evaluates `e`: is it `undefined`?
    fn undefined_value(&mut self, e: &hir::Expr) -> Operand {
        if let Some((union, t)) = self.undefined_union_of(e) {
            let p = self.place_expr(union);
            return self.slot_empty(p, t);
        }
        let t = self.sub(e.ty);
        let v = self.expr(e);
        if self.dead() || !self.may_be_undefined(t) {
            return Operand::Const(Const::Bool(false), Ty::Bool);
        }
        let p = self.place_of(v, t);
        self.slot_empty(p, t)
    }

    /// The member read `v` of type `ty` out of the union of type `t` at `p`: of a primitive type
    /// the falsy value where the union is `undefined`, as [`Self::undefined_of`] gives it.
    pub(super) fn member_or_falsy(&mut self, v: Operand, ty: TyId, p: &Place, t: TyId) -> Operand {
        if self.dead() || !self.primitive_member(ty) || !self.may_be_undefined(t) {
            return v;
        }
        let vt = self.cx.ty(ty);
        let out = Place::local(self.temp(vt));
        let after = self.when_slot_empty(p, t, |lw| {
            let zero = lw.zero_value(vt);
            lw.assign(out.clone(), Rvalue::Use(zero));
        });
        self.assign(out.clone(), Rvalue::Use(v));
        self.unset_join(Some(after));
        Operand::Copy(out)
    }

    fn primitive_member(&mut self, t: TyId) -> bool {
        matches!(
            self.cx.kind(t),
            TyKind::Str | TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool
        )
    }

    /// Is `t` a union that may be `undefined`?
    fn holds_undefined(&mut self, t: TyId) -> bool {
        self.cx.is_union(t) && self.may_be_undefined(t)
    }

    /// Runs `undefined` instead of what follows where the value of type `t` at `p` is
    /// `undefined`: the block that goes on after it (for `unset_join`), or `None`, with nothing
    /// emitted, where `t` never holds it.
    pub(super) fn when_undefined(
        &mut self,
        p: &Place,
        t: TyId,
        undefined: impl FnOnce(&mut Self),
    ) -> Option<BlockId> {
        (self.may_be_undefined(t)).then(|| self.when_slot_empty(p, t, undefined))
    }

    /// Ends the block a union of type `t` reaches when it holds no member: the `TypeError` where
    /// it may be `undefined`, else nothing gets here.
    pub(super) fn no_member(&mut self, t: TyId) {
        let t = self.present_ty(t);
        if self.holds_undefined(t) {
            return self.no_member_panic();
        }
        self.terminate(Terminator::Unreachable);
    }

    fn no_member_panic(&mut self) {
        let a = self.panic_text(NO_MEMBER);
        self.panic_call(a);
        self.terminate(Terminator::Unreachable);
    }

    /// Stops where the union of type `t` at `p`, whose member of type `member` is read without a
    /// test (flow narrowed it), is `undefined`: no object is. A primitive member is falsy there
    /// ([`Self::member_or_falsy`]).
    pub(super) fn test_member(&mut self, p: &Place, t: TyId, member: TyId) {
        if self.dead() || self.primitive_member(member) || !self.may_be_undefined(t) {
            return;
        }
        self.test_unset(p.clone(), t, NO_MEMBER);
    }
}
