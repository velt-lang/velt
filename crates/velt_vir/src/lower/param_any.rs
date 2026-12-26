//! A value whose type is a type parameter converted to `any` or `unknown` (issue #1241:
//! `b.dom = n` with `n: H`, `n as unknown as X`). Sema boxes such a value as it is; the
//! instantiation may be a type sema would have unpacked first (`hir_encodings.md` "any and
//! unknown"): an option holds its payload or the dynamic `null` / `undefined`, `void` is
//! `undefined`, a union the member it holds, a literal type its value, an enum its number or
//! string.

use velt_sema::hir::{self, DefId, FloatTy, LitValue, Nothing, PatKind, TyId, TyKind};

use super::any::TYPEOF;

use crate::lower::FnLower;
use crate::vir::{Const, Operand, Place, Rvalue, Terminator, Ty, STR_AGG};

impl FnLower<'_, '_> {
    /// A value boxed and converted back to its own type `ty` (`t as T & object` of a `t: T`
    /// at an interface or class `T`): the value itself, which always has that type.
    pub(super) fn unboxed_own(&mut self, a: &hir::Expr, ty: TyId) -> Option<Operand> {
        let hir::ExprKind::ToDyn { expr, impl_index } = &a.kind else {
            return None;
        };
        if !self.cx.is_any_impl(*impl_index) || self.sub(expr.ty) != ty || self.cx.is_dynamic(ty) {
            return None;
        }
        let v = self.consume(expr);
        Some(self.own_value(v, ty))
    }

    /// Does a value of the concrete type `t` need unpacking on its way into `any`: one sema
    /// unpacks before boxing (options, `void`, unions, literal and enum types)?
    pub(super) fn any_unpacks(&self, t: TyId) -> bool {
        match self.cx.kind(t) {
            TyKind::Option(..) | TyKind::Unit | TyKind::Literal(_) => true,
            _ if self.cx.is_json_value(t) => true,
            TyKind::Adt(d, _) if self.is_enum(t) => {
                let e = self.cx.enum_def(d);
                e.is_union || e.variants.iter().all(|v| v.payload.is_empty())
            }
            _ => false,
        }
    }

    /// The owned value `v` of the concrete type `t` ([`any_unpacks`](Self::any_unpacks)) as the
    /// `any` / `unknown` `ty`.
    pub(super) fn any_unpack(&mut self, v: Operand, t: TyId, ty: TyId) -> Operand {
        let vt = self.cx.ty(ty);
        let out = Place::local(self.temp(vt));
        // Assigned on every path: a union's switch has a default edge.
        let zero = self.zero_value(vt);
        self.assign(out.clone(), Rvalue::Use(zero));
        self.any_into(v, t, ty, &out);
        self.own_value(Operand::Copy(out), ty)
    }

    pub(super) fn any_into(&mut self, v: Operand, t: TyId, ty: TyId, out: &Place) {
        if self.dead() {
            return;
        }
        match self.cx.kind(t) {
            TyKind::Literal(l) => self.any_literal_into(&l, out),
            // `undefined` or `null` alone (an option of `never`): always its nothing.
            TyKind::Option(inner, n) if matches!(self.cx.kind(inner), TyKind::Never) => {
                self.any_nothing_into(n, out)
            }
            TyKind::Option(inner, n) => {
                let vt = self.cx.ty(t);
                let p = Place::local(self.copy_to_temp(v, vt));
                let some = self.option_is_some(&p, t);
                let (yes, no, done) = (self.new_block(), self.new_block(), self.new_block());
                self.branch(some, yes, no);
                self.switch_to(yes);
                let pp = self.some_payload(&p, t);
                self.any_into(Operand::Copy(pp), inner, ty, out);
                self.goto(done);
                self.switch_to(no);
                self.any_nothing_into(n, out);
                self.goto(done);
                self.switch_to(done);
            }
            TyKind::Dyn(..) if !self.cx.is_dynamic(t) => {
                // The owned value it makes moves into `out`.
                let o = self.make_dyn_any(v, t, ty);
                self.move_into(o, out);
            }
            _ if self.cx.is_union(t) => {
                let vt = self.cx.ty(t);
                let p = Place::local(self.copy_to_temp(v, vt));
                let after =
                    self.when_undefined(&p, t, |lw| lw.any_nothing_into(Nothing::Undefined, out));
                self.for_each_variant_total(&p, t, |lw, k, parts| match parts.as_slice() {
                    [(pp, pt)] => lw.any_into(Operand::Copy(pp.clone()), *pt, ty, out),
                    _ => match lw.variant_literal(t, k) {
                        Some(l) => lw.any_literal_into(&l, out),
                        None => lw.any_nothing_into(Nothing::Undefined, out),
                    },
                });
                self.unset_join(after);
            }
            _ if self.is_enum(t) => self.any_enum_into(v, t, out),
            _ => self.any_box_into(v, t, out),
        }
    }

    /// A value of the C-like or string enum `t` (its `I64` discriminant `v`) boxed into `out` as
    /// JavaScript holds it (#1266): a numeric member as its number, a string member as its
    /// string, as sema converts a concrete enum (`enum_to_dynamic`).
    pub(super) fn any_enum_into(&mut self, v: Operand, t: TyId, out: &Place) {
        let TyKind::Adt(d, _) = self.cx.kind(t) else {
            return self.any_box_into(v, t, out);
        };
        let members: Vec<(i64, Option<String>)> = (self.cx.enum_def(d).variants.iter())
            .map(|m| (m.discriminant, m.str_value.clone()))
            .collect();
        let f64_ty = self.cx.intern(TyKind::Float(FloatTy::F64));
        if members.iter().all(|(_, s)| s.is_none()) {
            let n = self.rvalue_temp(Ty::F64, Rvalue::Cast(v, Ty::F64));
            return self.any_box_into(n, f64_ty, out);
        }
        let blocks: Vec<_> = members.iter().map(|_| self.new_block()).collect();
        let done = self.new_block();
        let cases = (members.iter().zip(&blocks))
            .map(|((disc, _), b)| (*disc as i128, *b))
            .collect();
        let default = *blocks.last().unwrap_or(&done);
        self.terminate(Terminator::Switch {
            value: v,
            cases,
            default,
        });
        for ((disc, text), b) in members.into_iter().zip(blocks) {
            self.switch_to(b);
            let lit = match text {
                Some(s) => LitValue::Str(s),
                None => LitValue::Float(FloatTy::F64, (disc as f64).to_bits()),
            };
            self.any_literal_into(&lit, out);
            self.goto(done);
        }
        self.switch_to(done);
    }

    /// A literal type, a union, an interface value or an option of one (`"ok"`,
    /// `string | number | null`), which [`any_into`](Self::any_into) boxes as the value, member
    /// or nothing it holds.
    pub(super) fn union_like(&self, t: TyId) -> bool {
        match self.cx.kind(t) {
            TyKind::Option(inner, _) => self.union_like(inner),
            TyKind::Literal(_) => true,
            TyKind::Dyn(..) => !self.cx.is_dynamic(t),
            _ => self.cx.is_union(t),
        }
    }

    /// The value of literal type `l` boxed into `out`.
    pub(super) fn any_literal_into(&mut self, l: &LitValue, out: &Place) {
        let (v, k) = match l {
            LitValue::Str(s) => (self.str_lit(s), TyKind::Str),
            LitValue::Bool(b) => (Operand::Const(Const::Bool(*b), Ty::Bool), TyKind::Bool),
            LitValue::Int(it, n) => {
                let t = self.cx.intern(TyKind::Int(*it));
                let vt = self.cx.ty(t);
                (Operand::Const(Const::int(*n), vt), TyKind::Int(*it))
            }
            LitValue::Float(_, bits) => {
                let f = Operand::Const(Const::Float(f64::from_bits(*bits)), Ty::F64);
                (f, TyKind::Float(FloatTy::F64))
            }
        };
        let t = self.cx.intern(k);
        self.any_box_into(v, t, out);
    }

    /// `typeof` of a variable whose type is a type parameter, boxed only to ask it (sema's
    /// `param_as_any`): the instantiation's tag without boxing, tested at run time only for an
    /// option (its nothing or its payload). `None` when the box must be asked.
    pub(super) fn typeof_folded(&mut self, a: &hir::Expr) -> Option<Operand> {
        let local = boxed_local(a)?;
        let t = self.sub(local.ty);
        let TyKind::Option(inner, n) = self.cx.kind(t) else {
            let tag = self.static_typeof(t)?;
            return Some(self.str_lit(tag));
        };
        if n == Nothing::Both {
            return None;
        }
        let nothing = if n.has_null() { "object" } else { "undefined" };
        if matches!(self.cx.kind(inner), TyKind::Never) {
            return Some(self.str_lit(nothing));
        }
        let some_tag = self.static_typeof(inner)?;
        let v = self.expr(local);
        let p = self.place_of(v, t);
        let some = self.option_is_some(&p, t);
        let out = Place::local(self.temp(Ty::Agg(STR_AGG)));
        let (yes, no, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(some, yes, no);
        for (b, tag) in [(yes, some_tag), (no, nothing)] {
            self.switch_to(b);
            let s = self.str_lit(tag);
            self.assign(out.clone(), Rvalue::Use(s));
            self.goto(done);
        }
        self.switch_to(done);
        Some(Operand::Copy(out))
    }

    /// Whether a variable whose type is a type parameter, boxed only to ask it (`x instanceof
    /// Promise`, sema's `open_instance_test`), holds a promise, when the instantiation's type
    /// says so. `None` when the box must be asked. `args`: the box, and a literal `true` when the
    /// promise is to settle with a value of the same type ([`Self::settles_within`]).
    pub(super) fn promise_folded(&mut self, args: &[hir::Expr]) -> Option<bool> {
        let t = self.sub(boxed_local(args.first()?)?.ty);
        if args.len() == 2 && !self.settles_within(t) {
            return Some(false);
        }
        self.folded_over(t, &mut |lw, t| {
            Some(matches!(lw.cx.kind(t), TyKind::Promise(..)))
        })
    }

    /// Is what a promise held in a `t` settles with a `t` again: where it is `any`, `unknown` or
    /// `object`, or a union with what each of its promises gives (`number | Promise<number>`)? Not a
    /// promise type, or one that may be missing.
    fn settles_within(&mut self, t: TyId) -> bool {
        if let TyKind::Option(inner, _) = self.cx.kind(t) {
            return self.settles_within(inner);
        }
        if !self.cx.is_union(t) {
            return self.cx.is_dynamic(t);
        }
        let members = self.union_members(t);
        let mut found = false;
        for &m in &members {
            if let TyKind::Promise(v, _) = self.cx.kind(m) {
                if !members.contains(&v) {
                    return false;
                }
                found = true;
            }
        }
        found
    }

    /// The answer of `each`, a test of an object, for every value of the concrete type `t`: of all
    /// members of a union, and of an option's payload (nothing is no object, so only `false` holds
    /// for that too). `None` where a value decides it, as one held in an `any` or an interface.
    fn folded_over(
        &mut self,
        t: TyId,
        each: &mut dyn FnMut(&mut Self, TyId) -> Option<bool>,
    ) -> Option<bool> {
        if let TyKind::Option(inner, _) = self.cx.kind(t) {
            let payload = self.folded_over(inner, each)?;
            return (!payload).then_some(false);
        }
        if self.cx.is_union(t) {
            let members = self.union_members(t);
            // A literal member has no payload (`B | "none"`): it is no object.
            let literals = match self.cx.kind(t) {
                TyKind::Adt(d, _) => self.cx.enum_def(d).variants.len() > members.len(),
                _ => return None,
            };
            let mut answer = literals.then_some(false);
            for m in members {
                let of = self.folded_over(m, each)?;
                if answer.is_some_and(|a| a != of) {
                    return None;
                }
                answer = Some(of);
            }
            return answer;
        }
        if matches!(self.cx.kind(t), TyKind::Never) {
            return Some(false);
        }
        self.static_typeof(t)?;
        each(self, t)
    }

    /// [`promise_folded`](Self::promise_folded) of `x instanceof C` (`match (x) { InstanceOf(C)
    /// => true, _ => false }`, or one of several classes): decided for a type that is no class,
    /// and for a class that is `C` or one of its subclasses, or unrelated to it.
    pub(super) fn instance_folded(
        &mut self,
        scrutinee: &hir::Expr,
        arms: &[hir::Arm],
    ) -> Option<bool> {
        let local = boxed_local(scrutinee)?;
        let [yes, no] = arms else {
            return None;
        };
        let answer = |a: &hir::Arm, is: bool| {
            a.guard.is_none()
                && matches!(a.body.kind, hir::ExprKind::Lit(hir::Lit::Bool(b)) if b == is)
        };
        if !answer(yes, true) || !answer(no, false) || !matches!(no.pat.kind, PatKind::Wildcard) {
            return None;
        }
        let class = |p: &hir::Pat| match p.kind {
            PatKind::InstanceOf(d) => Some(d),
            _ => None,
        };
        let classes: Vec<DefId> = match &yes.pat.kind {
            PatKind::Or(alts) => alts.iter().map(class).collect::<Option<_>>()?,
            _ => vec![class(&yes.pat)?],
        };
        let t = self.sub(local.ty);
        self.folded_over(t, &mut |lw, t| {
            let TyKind::Adt(own, _) = lw.cx.kind(t) else {
                return Some(false);
            };
            if !lw.cx.is_class(t) {
                return Some(false);
            }
            if (classes.iter()).any(|&c| c == own || lw.cx.extends(own, c)) {
                return Some(true);
            }
            let maybe = classes.iter().any(|&c| lw.cx.extends(c, own));
            (!maybe).then_some(false)
        })
    }

    /// The `typeof` of every value of the concrete type `t`, if the type fixes it.
    fn static_typeof(&self, t: TyId) -> Option<&'static str> {
        match self.cx.kind(t) {
            TyKind::Option(..) | TyKind::Dyn(..) | TyKind::Op(..) | TyKind::Param(_) => None,
            _ if self.cx.is_union(t) || self.cx.is_json_value(t) => None,
            _ if self.is_bigint(t) => Some("bigint"),
            _ if self.is_enum(t) => Some(match self.enum_strings(t) {
                Some(_) => "string",
                None => "number",
            }),
            _ => Some(TYPEOF[self.cx.any_tag(t) as usize]),
        }
    }
}

/// The variable `a` boxes, when `a` is an `any` made of a variable or a share of one.
fn boxed_local(a: &hir::Expr) -> Option<&hir::Expr> {
    let hir::ExprKind::ToDyn { expr, .. } = &a.kind else {
        return None;
    };
    let local = match &expr.kind {
        hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::Share),
            args,
        } if args.len() == 1 => &args[0],
        _ => expr.as_ref(),
    };
    matches!(local.kind, hir::ExprKind::Local(..)).then_some(local)
}
