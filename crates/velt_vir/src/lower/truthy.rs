//! `Intrinsic::Truthy`: JavaScript truthiness of a value whose type is a type parameter
//! (`!x`, `if (x)` on a `T`), lowered per instantiation to the test sema writes for a value of
//! that type (sema's truthiness.rs): `false`, `null`, `0` and `-0` of every number type, `NaN`
//! and `""` are falsy; a nullable by its payload, a union by the member it holds, an enum by its
//! member's value; objects, arrays and functions are always truthy.
//!
//! `Intrinsic::IsNull` / `IsNullish`: `x === null` / `x == null` on an option of a type
//! parameter (`x?: T`), lowered per instantiation: a `T = X | null` makes `x` a
//! `X | null | undefined`, whose `null` is the inner nothing.
//!
//! An `any` / `unknown` (also the member of a generic union at such an instantiation,
//! `T | Mod<T>` at `T = unknown`) is tested by the value it holds: its descriptor's truthiness
//! entry and `typeof` tag.

mod holds_object;

use velt_sema::hir::{self, LitValue, TyId, TyKind};

use super::any::{SLOT_TRUTHY, TAG_NULL};
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{self, BinOp, Const, Operand, Place, Proj, Rvalue, Terminator, Ty};

impl FnLower<'_, '_> {
    /// `Truthy(a)`: a `Bool` operand.
    pub(super) fn truthy_intrinsic(&mut self, a: &hir::Expr) -> Operand {
        let t = self.sub(a.ty);
        self.unless_undefined(a, false, |lw, p, out| lw.truthy_into(out, p, t))
    }

    /// `IsNull(a)` / `IsNullish(a)` (`loose`): a `Bool` operand.
    pub(super) fn null_intrinsic(&mut self, a: &hir::Expr, loose: bool) -> Operand {
        let t = self.sub(a.ty);
        self.unless_undefined(a, loose, |lw, p, out| lw.null_into(out, p, t, loose))
    }

    /// The `Bool` that `test` writes for the value of `a`, or `answer` where `a` is a member read of
    /// a union that is `undefined` (undefined_union.rs).
    fn unless_undefined(
        &mut self,
        a: &hir::Expr,
        answer: bool,
        test: impl FnOnce(&mut Self, &Place, &Place),
    ) -> Operand {
        let t = self.sub(a.ty);
        if self.undefined_union_of(a).is_none() {
            let v = self.expr(a);
            let p = self.place_of(v, t);
            let out = Place::local(self.temp(Ty::Bool));
            test(self, &p, &out);
            return Operand::Copy(out);
        }
        let out = Place::local(self.temp(Ty::Bool));
        let after = self.when_union_undefined(a, |lw| {
            lw.assign(out.clone(), Rvalue::Use(bool_const(answer)));
        });
        self.push_scope(super::ScopeKind::Temps);
        let v = self.expr(a);
        let p = self.place_of(v, t);
        test(self, &p, &out);
        self.pop_scope();
        self.unset_join(after);
        Operand::Copy(out)
    }

    /// `LooseEq(a, b)` (`a == b` on a type with a type parameter in it): `a === b` as
    /// `Intrinsic::Same` lowers it where the instantiated type holds no nothing; else that or
    /// both nothings (`null == undefined`); at an `any` / `unknown`, `==` of the values held.
    pub(super) fn loose_eq_intrinsic(&mut self, a: &hir::Expr, b: &hir::Expr) -> Operand {
        let t = self.sub(a.ty);
        if self.cx.is_dynamic(t) {
            // `T = unknown` / `any`: `==` of the values they hold, with JavaScript's coercions.
            return self.any_eq(a, b, true);
        }
        let (pa, pb) = self.two_places(a, b);
        if let TyKind::Option(e, _) = self.cx.kind(t) {
            if self.dynamic_core(e) {
                return self.loose_eq_opt_any(&pa, &pb, t);
            }
        }
        let same = self.same_values(&pa, &pb, t);
        if !self.may_be_null(t, true) {
            return same;
        }
        let (na, nb) = (self.temp(Ty::Bool), self.temp(Ty::Bool));
        let (na, nb) = (Place::local(na), Place::local(nb));
        self.null_into(&na, &pa, t, true);
        self.null_into(&nb, &pb, t, true);
        let both = Rvalue::Binary(BinOp::BitAnd, Operand::Copy(na), Operand::Copy(nb));
        let both = self.rvalue_temp(Ty::Bool, both);
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitOr, same, both))
    }

    /// Is `t` an `any` / `unknown`, or an option of one (the `X | null` inside a
    /// `X | null | undefined`, `Cx::kind`)?
    fn dynamic_core(&self, t: TyId) -> bool {
        match self.cx.kind(t) {
            TyKind::Option(e, _) => self.dynamic_core(e),
            _ => self.cx.is_dynamic(t),
        }
    }

    /// `==` of two options `t` of an `any` / `unknown` (`T | undefined` at `T = unknown`, and
    /// the options nested in a `T | null | undefined`): of the values held when both are
    /// present, else whether both are nothings.
    fn loose_eq_opt_any(&mut self, pa: &Place, pb: &Place, t: TyId) -> Operand {
        let out = Place::local(self.temp(Ty::Bool));
        let (sa, sb) = (self.option_is_some(pa, t), self.option_is_some(pb, t));
        let both = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, sa, sb));
        let (both_bb, other_bb, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(both, both_bb, other_bb);
        self.switch_to(both_bb);
        let (va, vb) = (self.some_payload(pa, t), self.some_payload(pb, t));
        let eq = match self.cx.kind(t) {
            TyKind::Option(e, _) if !self.cx.is_dynamic(e) => self.loose_eq_opt_any(&va, &vb, e),
            _ => self.any_loose_places(&va, &vb),
        };
        self.assign(out.clone(), Rvalue::Use(eq));
        self.goto(done);
        self.switch_to(other_bb);
        let (na, nb) = (self.temp(Ty::Bool), self.temp(Ty::Bool));
        let (na, nb) = (Place::local(na), Place::local(nb));
        self.null_into(&na, pa, t, true);
        self.null_into(&nb, pb, t, true);
        let nothings = Rvalue::Binary(BinOp::BitAnd, Operand::Copy(na), Operand::Copy(nb));
        self.assign(out.clone(), nothings);
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(out)
    }

    /// Assign whether the value at `p` (of the concrete type `t`) is `null` (`loose`: `null`
    /// or `undefined`) to `out`. A `X | null | undefined` is an option of a `X | null` here
    /// (`Cx::kind`), whose own nothing is `undefined`. A union holds a nothing through the
    /// member it holds: `T | string | undefined` at `T = number | null` is `null` when its `T`
    /// member is (#1268).
    pub(super) fn null_into(&mut self, out: &Place, p: &Place, t: TyId, loose: bool) {
        if !self.may_be_null(t, loose) {
            self.assign(out.clone(), Rvalue::Use(bool_const(false)));
            return;
        }
        // `void` at a type parameter: `undefined`, the one value it has.
        if matches!(self.cx.kind(t), TyKind::Unit) {
            self.assign(out.clone(), Rvalue::Use(bool_const(loose)));
            return;
        }
        if self.cx.is_dynamic(t) {
            let v = self.any_null(p, loose);
            self.assign(out.clone(), Rvalue::Use(v));
            return;
        }
        if let Some(v) = self.view_ptr(p, t) {
            let v = self.view_nothing(v, loose);
            self.assign(out.clone(), Rvalue::Use(v));
            return;
        }
        let TyKind::Option(e, n) = self.cx.kind(t) else {
            // A union with a member that may be a nothing.
            let after = self.when_undefined(p, t, |lw| {
                lw.assign(out.clone(), Rvalue::Use(bool_const(loose)));
            });
            self.assign(out.clone(), Rvalue::Use(bool_const(false)));
            self.for_each_variant(p, t, |lw, _, parts| {
                if let [(pp, pt)] = parts.as_slice() {
                    if lw.may_be_null(*pt, loose) {
                        lw.null_into(out, pp, *pt, loose);
                    }
                }
            });
            return self.unset_join(after);
        };
        let counts = loose || n.has_null();
        let nested = self.may_be_null(e, loose);
        let (some_bb, none_bb, done) = (self.new_block(), self.new_block(), self.new_block());
        let some = self.option_is_some(p, t);
        self.branch(some, some_bb, none_bb);
        self.switch_to(none_bb);
        self.assign(out.clone(), Rvalue::Use(bool_const(counts)));
        self.goto(done);
        self.switch_to(some_bb);
        match nested {
            true => {
                let payload = self.some_payload(p, t);
                self.null_into(out, &payload, e, loose);
            }
            false => self.assign(out.clone(), Rvalue::Use(bool_const(false))),
        }
        self.goto(done);
        self.switch_to(done);
    }

    /// Does the `any` at `p` hold `null` (`loose`: or `undefined`)?
    fn any_null(&mut self, p: &Place, loose: bool) -> Operand {
        let desc = Operand::Copy(proj(p, Proj::Field(1)));
        let tag = self.any_tag_of(desc);
        let null = cint(TAG_NULL as i128, Ty::U64);
        if !loose {
            return self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, null));
        }
        // `undefined` (0) or `null` (1).
        let two = cint(2, Ty::U64);
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, tag, two))
    }

    /// Can a value of the concrete type `t` be `null` (`loose`: or `undefined`), itself or
    /// through a nested option or the member of a union it holds?
    fn may_be_null(&mut self, t: TyId, loose: bool) -> bool {
        if self.cx.is_dynamic(t) {
            // An `any` / `unknown` (the member of `T | Mod<T>` at `T = unknown`): its value's.
            return !self.cx.is_narrow_dynamic(t);
        }
        match self.cx.kind(t) {
            TyKind::Option(e, n) => loose || n.has_null() || self.may_be_null(e, loose),
            TyKind::Unit => loose,
            TyKind::Adt(d, _) if self.cx.is_union(t) => {
                let n = self.cx.enum_def(d).variants.len() as u32;
                (loose && self.may_be_undefined(t))
                    || (0..n).any(|v| {
                        let tys = self.cx.variant_tys(t, v);
                        tys.into_iter().any(|m| self.may_be_null(m, loose))
                    })
            }
            _ => self.holds_view(t) || self.iface_holds_view(t),
        }
    }

    /// The pointer to test for a view of a nothing in the value at `p` (of the concrete type
    /// `t`), where `t` may be one: the value itself, or the object an interface value holds (its
    /// data is an aligned pointer, tagged for a view only, as `make_dyn_any` reads it).
    pub(super) fn view_ptr(&mut self, p: &Place, t: TyId) -> Option<Operand> {
        if self.holds_view(t) {
            return Some(Operand::Copy(p.clone()));
        }
        let data = || Operand::Copy(proj(p, Proj::Field(0)));
        self.iface_holds_view(t).then(data)
    }

    /// Is `t` an interface whose value may hold a view of a nothing (a class's `null!` given as
    /// an interface the class implements)?
    pub(super) fn iface_holds_view(&mut self, t: TyId) -> bool {
        matches!(self.cx.kind(t), TyKind::Dyn(..))
            && !self.cx.is_dynamic(t)
            && self.cx.has_proxies()
            && self.cx.view_fn().is_some()
    }

    /// Is `t` a pointer that may be a view of a nothing (any_view.rs)?
    pub(super) fn holds_view(&mut self, t: TyId) -> bool {
        !matches!(self.cx.kind(t), TyKind::Option(..))
            && self.cx.proxiable(t)
            && self.cx.ty(t) == Ty::Ptr
            && self.cx.view_fn().is_some()
    }

    /// Assign whether the value at `p` (of the concrete type `t`) is truthy to `out`.
    pub(super) fn truthy_into(&mut self, out: &Place, p: &Place, t: TyId) {
        if self.cx.is_dynamic(t) {
            // The test of the type the `any` / `unknown` holds (its descriptor's).
            let (data, desc) = self.any_parts(Operand::Copy(p.clone()), t);
            let v = self.any_slot_call(desc, SLOT_TRUTHY, vec![data], Ty::Bool);
            self.assign(out.clone(), Rvalue::Use(v));
            return;
        }
        if let Some(v) = self.view_ptr(p, t) {
            let nil = self.view_nothing(v, true);
            self.assign(out.clone(), Rvalue::Unary(crate::vir::UnOp::Not, nil));
            return;
        }
        let v = match self.cx.kind(t) {
            TyKind::Bool => Operand::Copy(p.clone()),
            TyKind::Int(_) => {
                let vt = self.cx.ty(t);
                self.rvalue_temp(
                    Ty::Bool,
                    Rvalue::Binary(BinOp::Ne, Operand::Copy(p.clone()), cint(0, vt)),
                )
            }
            TyKind::Float(_) => return self.float_truthy_into(out, p, t),
            TyKind::Str => {
                let n = self.str_len(Operand::Copy(p.clone()));
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, n, cint(0, Ty::U64)))
            }
            TyKind::Literal(l) => bool_const(lit_truthy(&l)),
            TyKind::Option(e, _) => return self.option_truthy_into(out, p, t, e),
            TyKind::Adt(..) if self.cx.is_union(t) => return self.union_truthy_into(out, p, t),
            // A `JsonValue` is what it holds (any_json_value.rs).
            _ if self.cx.is_json_value(t) => self.json_value_truthy(p),
            // A bigint is falsy when it is `0n` (bigint_eq.rs).
            TyKind::Adt(..) if self.is_bigint(t) => self.bigint_truthy(p, t),
            TyKind::Adt(d, _) if self.is_enum(t) && self.cx.is_c_like_enum(d) => {
                return self.enum_truthy_into(out, p, d)
            }
            TyKind::Unit | TyKind::Never => bool_const(false),
            _ => bool_const(true),
        };
        self.assign(out.clone(), Rvalue::Use(v));
    }

    /// `x != 0 && x == x`: neither `0`, `-0` nor `NaN`.
    fn float_truthy_into(&mut self, out: &Place, p: &Place, t: TyId) {
        // An `f16`/`bf16`: its value, widened from its bits (#2049).
        let (vt, x) = match self.half_of(t) {
            Some(h) => (Ty::F32, self.widen_half(Operand::Copy(p.clone()), h)),
            None => (self.cx.ty(t), Operand::Copy(p.clone())),
        };
        let zero = Operand::Const(Const::Float(0.0), vt);
        let nonzero = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, x.clone(), zero));
        let (test, falsy, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(nonzero, test, falsy);
        self.switch_to(test);
        self.assign(out.clone(), Rvalue::Binary(BinOp::Eq, x.clone(), x));
        self.goto(done);
        self.switch_to(falsy);
        self.assign(out.clone(), Rvalue::Use(bool_const(false)));
        self.goto(done);
        self.switch_to(done);
    }

    /// Not `null`, and the payload is truthy.
    fn option_truthy_into(&mut self, out: &Place, p: &Place, t: TyId, e: TyId) {
        let (some_bb, none_bb, done) = (self.new_block(), self.new_block(), self.new_block());
        let some = self.option_is_some(p, t);
        self.branch(some, some_bb, none_bb);
        self.switch_to(none_bb);
        self.assign(out.clone(), Rvalue::Use(bool_const(false)));
        self.goto(done);
        self.switch_to(some_bb);
        let payload = self.some_payload(p, t);
        self.truthy_into(out, &payload, e);
        self.goto(done);
        self.switch_to(done);
    }

    /// The member the union holds: a literal member by its value, a value member by its test.
    fn union_truthy_into(&mut self, out: &Place, p: &Place, t: TyId) {
        // `undefined` (undefined_union.rs) is falsy and has no member below.
        let object = !self.may_be_undefined(t);
        self.assign(out.clone(), Rvalue::Use(bool_const(object)));
        self.for_each_variant(p, t, |lw, v, parts| match lw.variant_literal(t, v) {
            Some(l) => lw.assign(out.clone(), Rvalue::Use(bool_const(lit_truthy(&l)))),
            None => match parts.as_slice() {
                [(pp, pt)] => lw.truthy_into(out, pp, *pt),
                [] => lw.assign(out.clone(), Rvalue::Use(bool_const(false))),
                _ => {}
            },
        });
    }

    /// Falsy for a member whose value is `0` or `""` (a string enum holds its member's index,
    /// a numeric one its value).
    fn enum_truthy_into(&mut self, out: &Place, p: &Place, d: hir::DefId) {
        let variants = &self.cx.enum_def(d).variants;
        let mut falsy: Vec<i128> = variants
            .iter()
            .enumerate()
            .filter_map(|(i, v)| match &v.str_value {
                Some(s) => s.is_empty().then_some(i as i128),
                None => (v.discriminant == 0).then_some(0),
            })
            .collect();
        falsy.sort_unstable();
        falsy.dedup();
        self.assign(out.clone(), Rvalue::Use(bool_const(true)));
        if falsy.is_empty() {
            return;
        }
        let (falsy_bb, done) = (self.new_block(), self.new_block());
        let cases: Vec<(i128, vir::BlockId)> = falsy.into_iter().map(|c| (c, falsy_bb)).collect();
        self.terminate(Terminator::Switch {
            value: Operand::Copy(p.clone()),
            cases,
            default: done,
        });
        self.switch_to(falsy_bb);
        self.assign(out.clone(), Rvalue::Use(bool_const(false)));
        self.goto(done);
        self.switch_to(done);
    }
}

fn bool_const(b: bool) -> Operand {
    Operand::Const(Const::Bool(b), Ty::Bool)
}

/// Is the one value of a literal type truthy?
fn lit_truthy(v: &LitValue) -> bool {
    match v {
        LitValue::Str(s) => !s.is_empty(),
        LitValue::Int(_, n) => *n != 0,
        LitValue::Float(_, bits) => {
            let f = f64::from_bits(*bits);
            f != 0.0 && !f.is_nan()
        }
        LitValue::Bool(b) => *b,
    }
}
