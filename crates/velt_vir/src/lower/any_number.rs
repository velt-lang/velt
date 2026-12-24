//! Operators on `any` (#924; hir_encodings.md "any and unknown"): `Intrinsic::AnyTag`, the
//! `typeof` tag of the value held (a load from its descriptor, no call), and
//! `Intrinsic::AnyToNumber`, JavaScript's `ToNumber` of a primitive held: one indirect call
//! through descriptor slot 3. That slot is filled for booleans, numbers and strings in every
//! program (`==` uses it); in a program that converts an `any` to a number
//! (`Boxing::any_number`) every table has it: `null` is 0, `undefined` NaN, a symbol stops
//! with Node's `TypeError`, and an object or a function gives NaN (sema converts those with
//! `ToPrimitive` before, through the hook `anyObjectNumber`).
//!
//! An `any` holding a number of another numeric type than the one it is converted to (an `i64`
//! read back as a `number`, a `number` as an `i64`, a generic `P = i64` boxed and converted to
//! `i64` where sema gave the box the `number` it is): JavaScript has one number, so the value
//! converts, not a `TypeError`. To an integer type it converts as JavaScript's ToIntN and
//! ToUintN do, the way a typed array stores a number: a float truncates and wraps modulo 2^N
//! (`256` to a `u8` is 0, `-1` is 255, `300.7` is 44; `NaN` and the infinities are 0), an
//! integer wraps (`300 as u8` is 44), and a 64-bit integer is read as itself, exact past 2^53.
//! (`number as u8`, the language's cast, saturates; this is the conversion of a value whose
//! type is not known.)
//!
//! A write through `any` to an integer type keeps the value it was given or stops: `x.a = 1.5`
//! on an `i32` field, `x.b = 300` on a `u8` one (`Glue::AnyNumericExact`). A float narrowed
//! rounds, as a typed write does: `0.1` on an `f32` field. A value of the field's own type never
//! gets here. An argument of the program's own function passed through `any` converts the same
//! way (`Glue::AnyNumericArg`, #2533), except that `-0` is `0`: a `Math.round(-0.2)` passed on
//! loses nothing an integer could keep. So does an argument for a parameter whose type is a type
//! parameter of a std class (`set(key: K, …)`, `add(value: T)` of a `Map<i32, …>`, `Set<u8>`,
//! #5563). The key of a lookup in one (`has`, `get`, `delete`) that the type can't hold is not
//! there, as in JavaScript (`Glue::AnyNumericFits`; any_ready.rs `any_lookup`). All of these
//! hold for the integer member of a union with no float member too (`i32 | string`;
//! any_unbox_slow/union_number.rs `union_number_exact`).

use velt_sema::hir::{self, IntTy, TyId, TyKind};

use super::any::{SLOT_NUMBER, TAG_NUMBER, TAG_STRING};
use super::glue::{Glue, VtableKey, SLOT_DROP};
use super::{cint, FnLower};
use crate::vir::{
    BinOp, BlockId, Callee, Const, Local, Operand, Place, Proj, Rvalue, Terminator, Ty, UnOp,
};

/// What `Glue::AnyNumeric` and its variants do with what isn't converted as it is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Numeric {
    /// A value that isn't a number gives `false`.
    Asks,
    /// A value that isn't a number stops with the `TypeError`.
    Stops,
    /// So does a number the integer type can't hold (module docs).
    Exact,
    /// As `Exact`, for an argument: `-0` converts to `0` (module docs).
    ExactArg,
    /// As `ExactArg`, giving `false` where that stops: a lookup's key (module docs).
    Fits,
}

impl FnLower<'_, '_> {
    /// `AnyTag(a)`: the `typeof` tag of the value's descriptor (its tag word without the flag
    /// bits, `any_tag_of`), as an `i64`.
    pub(super) fn any_tag_value(&mut self, a: &hir::Expr) -> Operand {
        let t = self.sub(a.ty);
        let v = self.expr(a);
        let (_, desc) = self.any_parts(v, t);
        let tag = self.any_tag_of(desc);
        self.rvalue_temp(Ty::I64, Rvalue::Cast(tag, Ty::I64))
    }

    /// `AnyTag(a) == <a string's tag>` (sema `in_any_key.rs`): whether the descriptor is a
    /// string's, as `any_unbox` of a string tests it, so that one after this test has none left.
    /// `None` for any other operator or operands.
    pub(super) fn any_string_test(
        &mut self,
        op: hir::BinOp,
        lhs: &hir::Expr,
        rhs: &hir::Expr,
    ) -> Option<Operand> {
        let hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(hir::Intrinsic::AnyTag),
            args,
        } = &lhs.kind
        else {
            return None;
        };
        let string =
            matches!(rhs.kind, hir::ExprKind::Lit(hir::Lit::Int(k)) if k == TAG_STRING as u128);
        let ([a], true, hir::BinOp::Eq) = (args.as_slice(), string, op) else {
            return None;
        };
        let t = self.sub(a.ty);
        let v = self.expr(a);
        let (_, desc) = self.any_parts(v, t);
        let imp = self.cx.hir.any_impl().unwrap_or(0);
        let str_ty = self.cx.str_ty();
        let want = self.vtable_addr(VtableKey::Impl(imp, str_ty));
        Some(self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, want)))
    }

    /// `AnyToNumber(a)`: one call of the value's `ToNumber` slot.
    pub(super) fn any_to_number(&mut self, a: &hir::Expr) -> Operand {
        self.cx.note_any_number();
        let t = self.sub(a.ty);
        let v = self.expr(a);
        let (data, desc) = self.any_parts(v, t);
        self.any_slot_call(desc, SLOT_NUMBER, vec![data], Ty::F64)
    }

    /// The `ToNumber` slot of a type that is not a boolean, a number or a string (module docs).
    pub(super) fn any_number_other(&mut self, ty: TyId) {
        let nan = Operand::Const(Const::Float(f64::NAN), Ty::F64);
        let r = match self.cx.kind(ty) {
            // An option held is its nothing (a value is unpacked when boxed).
            TyKind::Option(_, n) if n.has_null() => Operand::Const(Const::Float(0.0), Ty::F64),
            TyKind::Symbol => {
                self.fault_type_error("Cannot convert a Symbol value to a number");
                return self.terminate(Terminator::Unreachable);
            }
            _ => nan,
        };
        self.terminate(Terminator::Return(r));
    }
}

impl FnLower<'_, '_> {
    /// Where `any_unbox` found no value of the numeric type `ty` in the `any` at `p`
    /// (descriptor `desc`): a number of another numeric type converts (module docs) into `out`,
    /// going on to `done`. Returns whether the `TypeError` of anything else is raised here too;
    /// otherwise the code goes on in the current block, to the caller's.
    ///
    /// Every `any` member read or argument converted to a number has this path, so it costs one
    /// call per site: a glue per numeric type that converts and drops the `any`
    /// (`Glue::AnyNumericOrError`), and whose `TypeError` is a call that never returns
    /// (`Glue::AnyNumberError`), so that the optimizer keeps it cold when it inlines the glue
    /// into a loop. (Inline at every site, the conversion made the `Ganycall` glue a fifth
    /// larger; with a branch per site and the error in the glue, compiling
    /// `tests/golden/lang/any_view_object.velt` took 16% more instructions.) A site that names
    /// what it converts (`any_context`) has its own message: it calls `Glue::AnyNumeric` and
    /// branches to it on `false`.
    pub(super) fn any_number_convert(
        &mut self,
        p: &Place,
        ty: TyId,
        desc: Operand,
        out: &Place,
        done: BlockId,
    ) -> bool {
        let vt = match self.cx.kind(ty) {
            TyKind::Int(_) | TyKind::Float(_) => self.cx.ty(ty),
            _ => return false,
        };
        // A `catch` of this function that takes the `TypeError` gets it thrown here (any_errors.rs
        // `cast_failed`, #4712), and so does the caller of a `Glue::AnyUnboxTry` this is a
        // member's conversion in: the glue asks instead of stopping.
        let lookup = self.cast_fail.miss.is_some();
        let stops = !lookup
            && (self.any_context.is_none() || self.any_write)
            && (self.any_write || !self.cast_error_caught());
        let g = match (self.any_write, stops) {
            (true, _) if lookup => Glue::AnyNumericFits,
            (true, _) if self.any_exact_args => Glue::AnyNumericArg,
            (true, _) => Glue::AnyNumericExact,
            (_, true) => Glue::AnyNumericOrError,
            _ => Glue::AnyNumeric,
        };
        let f = self.cx.late_glue(g, ty);
        let slot = Place::local(self.temp(vt));
        let args = vec![
            Operand::Copy(super::operand::proj(p, Proj::Field(0))),
            desc,
            self.rvalue_temp(Ty::Ptr, Rvalue::AddrOf(slot.clone())),
        ];
        let no = match stops {
            true => {
                self.call(Callee::Func(f), args, None, false);
                None
            }
            false => {
                let ok = Place::local(self.temp(Ty::Bool));
                self.call(Callee::Func(f), args, Some(ok.clone()), false);
                let (yes, no) = (self.new_block(), self.new_block());
                self.branch(Operand::Copy(ok), yes, no);
                self.switch_to(yes);
                Some(no)
            }
        };
        self.assign(out.clone(), Rvalue::Use(Operand::Copy(slot)));
        self.goto(done);
        if let Some(no) = no {
            self.switch_to(no);
        }
        stops
    }

    /// Goes to `yes` when the `any` at `vp` holds a number the integer type `ty` holds exactly
    /// (`Numeric::Fits`); on in the current block when not. The `any` is only read.
    pub(super) fn when_integer_holds(&mut self, vp: &Place, ty: TyId, yes: BlockId) {
        let any = self.cx.any_ty();
        let (avt, vt) = (self.cx.ty(any), self.cx.ty(ty));
        let own = self.any_holds_own(vp, any, ty);
        let (other, no) = (self.new_block(), self.new_block());
        self.branch(own, yes, other);
        self.switch_to(other);
        // The glue takes the `any` it converts and leaves the one it doesn't.
        let share = self.share_value(Operand::Copy(vp.clone()), any);
        let held = Place::local(self.copy_to_temp(share, avt));
        let out = Place::local(self.temp(vt));
        let args = vec![
            Operand::Copy(super::operand::proj(&held, Proj::Field(0))),
            Operand::Copy(super::operand::proj(&held, Proj::Field(1))),
            self.rvalue_temp(Ty::Ptr, Rvalue::AddrOf(out)),
        ];
        let f = self.cx.late_glue(Glue::AnyNumericFits, ty);
        let ok = Place::local(self.temp(Ty::Bool));
        self.call(Callee::Func(f), args, Some(ok.clone()), false);
        self.branch(Operand::Copy(ok), yes, no);
        self.switch_to(no);
        self.drop_glue(held, any);
    }

    /// `AnyTo(a, kept)`, where `kept` is true: a number converted to an integer type is kept or
    /// stops, as an argument passed through `any` (#5420), and so is one inside an array, a tuple
    /// or a record once a read reaches it (any_kept.rs). A `kept` that isn't the literal is tested
    /// only for a type that may hold an integer.
    pub(super) fn any_to_kept(&mut self, a: &hir::Expr, kept: &hir::Expr, ty: TyId) -> Operand {
        if matches!(kept.kind, hir::ExprKind::Lit(hir::Lit::Bool(true))) {
            return self.any_to_exact_number(a, ty);
        }
        let t = self.sub(ty);
        if !self.cx.mentions_ph(t) && !self.holds_integers(t) {
            return self.any_to(a, ty);
        }
        let kept = self.expr(kept);
        let vt = self.cx.ty(t);
        let out = Place::local(self.temp(vt));
        let (yes, no, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(kept, yes, no);
        for (at, exact) in [(yes, true), (no, false)] {
            self.switch_to(at);
            self.push_scope(super::ScopeKind::Temps);
            let v = match exact {
                true => self.any_to_exact_number(a, ty),
                false => self.any_to(a, ty),
            };
            if !self.dead() {
                // `out` takes the value over from the scope of this branch.
                self.move_into(v, &out);
            }
            self.pop_scope();
            self.goto(done);
        }
        self.switch_to(done);
        self.own_value(Operand::Copy(out), t)
    }

    fn any_to_exact_number(&mut self, a: &hir::Expr, ty: TyId) -> Operand {
        let outer = (self.any_write, self.any_exact_args, self.keeps_members);
        let t = self.sub(ty);
        // A shared instance's type is asked by its glue (shape/glue.rs).
        self.any_write = !self.cx.mentions_ph(t) && self.integer_number(t);
        self.any_exact_args = true;
        self.keeps_members = true;
        let v = self.any_to(a, ty);
        (self.any_write, self.any_exact_args, self.keeps_members) = outer;
        v
    }

    /// `Glue::AnyNumeric` of the numeric type `ty`: the number of another numeric type held by
    /// the `any` of data `data` and descriptor `desc`, converted to `ty` (module docs) and
    /// written to `out`, and `true`, the `any` dropped; `false` for a value that is not a
    /// number, the `any` kept. Otherwise (`Numeric`) nothing is returned and a value that is
    /// not a number stops with the `TypeError`.
    pub(super) fn any_numeric_body(
        &mut self,
        data: Local,
        desc: Local,
        out: Local,
        ty: TyId,
        how: Numeric,
    ) {
        let stops = !matches!(how, Numeric::Asks | Numeric::Fits);
        let exact = matches!(how, Numeric::Exact | Numeric::ExactArg | Numeric::Fits);
        let vt = self.cx.ty(ty);
        let dest = self.deref_param(out, ty);
        let (data, desc) = (
            Operand::Copy(Place::local(data)),
            Operand::Copy(Place::local(desc)),
        );
        // Every conversion ends here: the box is dropped (through its descriptor) and `true`.
        let yes = self.new_block();
        let tag = self.any_tag_of(desc.clone());
        let num = cint(TAG_NUMBER as i128, Ty::U64);
        let is_num = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, num));
        let (conv, other) = (self.new_block(), self.new_block());
        self.branch(is_num, conv, other);
        self.switch_to(other);
        match stops {
            true => {
                // Out of line, where it never returns: the optimizer keeps such calls cold
                // and does not inline them with this glue into a loop.
                // The `any` is this glue's: dropped first, so a program that catches the
                // `TypeError` keeps nothing of it (#5093). The message reads only the
                // descriptor, a table that lives as long as the program.
                let any = self.cx.any_ty();
                let Ty::Agg(a) = self.cx.ty(any) else {
                    super::ice("`any` is not an aggregate")
                };
                let held = Place::local(self.temp(Ty::Agg(a)));
                self.assign(
                    held.clone(),
                    Rvalue::Aggregate(a, vec![data.clone(), desc.clone()]),
                );
                self.drop_glue(held, any);
                let f = self.cx.func(super::Work::Glue(Glue::AnyNumberError, ty));
                self.call(Callee::Func(f), vec![desc.clone()], None, true);
            }
            false => self.terminate(Terminator::Return(Operand::Const(
                Const::Bool(false),
                Ty::Bool,
            ))),
        }
        self.switch_to(conv);
        let imp = self.cx.hir.any_impl().unwrap_or(0);
        // Only the numeric types `any` values hold have a descriptor to compare with (naming
        // another's would make its table and glue): the glue is built last, and again when
        // more appear (`Cx::late_glue`).
        let held = |lw: &Self, k: TyKind| {
            (lw.cx.types.get(&k)).filter(|t| *t != ty && lw.cx.held_as_any(*t))
        };
        // A 64-bit integer: its value, exact past 2^53, wrapping as `as` wraps.
        for k in [IntTy::I64, IntTy::U64, IntTy::ISize, IntTy::USize] {
            let Some(t) = held(self, TyKind::Int(k)) else {
                continue;
            };
            let want = self.vtable_addr(VtableKey::Impl(imp, t));
            let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc.clone(), want));
            let (hit, miss) = (self.new_block(), self.new_block());
            self.branch(is, hit, miss);
            self.switch_to(hit);
            let it = self.cx.ty(t);
            let dp = self.operand_place(data.clone(), Ty::Ptr);
            let i = Operand::Copy(super::operand::proj(&dp, Proj::Deref(it)));
            let i = self.copy_to_temp(i, it);
            let i = Operand::Copy(Place::local(i));
            let v = match self.half_of(ty) {
                Some(h) => self.narrow_half(i.clone(), it, h),
                None if vt == it => i.clone(),
                None => self.rvalue_temp(vt, Rvalue::Cast(i.clone(), vt)),
            };
            if exact {
                self.any_write_keeps_int(&i, &v, it, (ty, how));
            }
            self.assign(dest.clone(), Rvalue::Use(v));
            self.goto(yes);
            self.switch_to(miss);
        }
        let f = self.any_slot_call(desc.clone(), SLOT_NUMBER, vec![data.clone()], Ty::F64);
        let v = match (self.half_of(ty), vt) {
            (Some(h), _) => self.narrow_half(f.clone(), Ty::F64, h),
            (_, Ty::F64) => f.clone(),
            (_, Ty::F32) => self.rvalue_temp(vt, Rvalue::Cast(f.clone(), vt)),
            (None, _) if exact => {
                // The checks below stop for any number this changes (`NaN`, which gives 0, and
                // the ones past the ends, which saturate, too).
                match vt {
                    Ty::I64 | Ty::U64 => self.rvalue_temp(vt, Rvalue::Cast(f.clone(), vt)),
                    _ => {
                        let i = self.rvalue_temp(Ty::I64, Rvalue::Cast(f.clone(), Ty::I64));
                        self.rvalue_temp(vt, Rvalue::Cast(i, vt))
                    }
                }
            }
            (None, _) => {
                // JavaScript's ToIntN (module docs). A number between the ends of an `i64`
                // truncates to one, exactly, and that wraps to the type as `300 as u8` does.
                let top = Operand::Const(Const::Float(9_223_372_036_854_775_808.0), Ty::F64);
                let bottom = Operand::Const(Const::Float(-9_223_372_036_854_775_808.0), Ty::F64);
                let under = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, f.clone(), top));
                let over = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Gt, f.clone(), bottom));
                let fits = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, under, over));
                let (near, far) = (self.new_block(), self.new_block());
                self.branch(fits, near, far);
                self.switch_to(near);
                let i = self.rvalue_temp(Ty::I64, Rvalue::Cast(f.clone(), Ty::I64));
                let c = match vt {
                    Ty::I64 => i,
                    _ => self.rvalue_temp(vt, Rvalue::Cast(i, vt)),
                };
                self.assign(dest.clone(), Rvalue::Use(c));
                self.goto(yes);
                // Past them, `NaN` and the infinities: the remainder of 2^64 (exact; `NaN` for
                // those three, which casts to 0), whose size fits a `u64`, taken from 0 when
                // it is negative. One of the two casts saturates to 0.
                self.switch_to(far);
                let modulus = Operand::Const(Const::Float(18_446_744_073_709_551_616.0), Ty::F64);
                let t = self.rvalue_temp(Ty::F64, Rvalue::Binary(BinOp::Rem, f.clone(), modulus));
                let up = self.rvalue_temp(Ty::U64, Rvalue::Cast(t.clone(), Ty::U64));
                let minus = self.rvalue_temp(Ty::F64, Rvalue::Unary(UnOp::Neg, t));
                let down = self.rvalue_temp(Ty::U64, Rvalue::Cast(minus, Ty::U64));
                let r = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Sub, up, down));
                match vt {
                    Ty::U64 => r,
                    _ => self.rvalue_temp(vt, Rvalue::Cast(r, vt)),
                }
            }
        };
        if exact {
            self.any_write_keeps_float(&f, &v, (ty, how));
        }
        self.assign(dest, Rvalue::Use(v));
        self.goto(yes);
        self.switch_to(yes);
        let drop = self.dispatch(desc, SLOT_DROP);
        self.call_entry(drop, vec![data], vec![Ty::Ptr], Ty::Unit);
        let r = match stops {
            true => Operand::Const(Const::Unit, Ty::Unit),
            false => Operand::Const(Const::Bool(true), Ty::Bool),
        };
        self.terminate(Terminator::Return(r));
    }

    /// Is `kept`, the `f64` number `f` as the integer type `ty`, `f`? (`-0` is `0`.) Past the top a
    /// 64-bit integer saturates to a value that reads back as `f`.
    fn float_kept(&mut self, f: &Operand, kept: &Operand, ty: TyId) -> Operand {
        let back = self.rvalue_temp(Ty::F64, Rvalue::Cast(kept.clone(), Ty::F64));
        let same = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, back, f.clone()));
        let top = match self.cx.ty(ty) {
            Ty::I64 => 9_223_372_036_854_775_808.0,
            Ty::U64 => 18_446_744_073_709_551_616.0,
            _ => return same,
        };
        let top = Operand::Const(Const::Float(top), Ty::F64);
        let under = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, f.clone(), top));
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, same, under))
    }

    /// Stops unless `kept`, the `f64` number `f` as the integer type `ty`, is `f`. Past the top
    /// a 64-bit integer saturates to a value that reads back as `f`, and an integer has no `-0`
    /// (an argument's `-0` is `0`).
    fn any_write_keeps_float(&mut self, f: &Operand, kept: &Operand, (ty, how): (TyId, Numeric)) {
        let vt = self.cx.ty(ty);
        let ok = self.float_kept(f, kept, ty);
        if how != Numeric::Exact {
            return self.any_write_fits(ok, ty, how);
        }
        // Only a 0 can be `-0`, so only it is divided by.
        let fits = Place::local(self.temp(Ty::Bool));
        self.assign(fits.clone(), Rvalue::Use(ok.clone()));
        let is_zero = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, kept.clone(), cint(0, vt)),
        );
        let (zero, done) = (self.new_block(), self.new_block());
        self.branch(is_zero, zero, done);
        self.switch_to(zero);
        let one = Operand::Const(Const::Float(1.0), Ty::F64);
        let inv = self.rvalue_temp(Ty::F64, Rvalue::Binary(BinOp::Div, one, f.clone()));
        let down = Operand::Const(Const::Float(f64::NEG_INFINITY), Ty::F64);
        let signed = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, inv, down));
        self.assign(fits.clone(), Rvalue::Binary(BinOp::BitAnd, ok, signed));
        self.goto(done);
        self.switch_to(done);
        self.any_write_fits(Operand::Copy(fits), ty, how);
    }

    /// Stops unless `kept`, the integer `i` of the type `st` as the integer type `ty`, is `i`.
    fn any_write_keeps_int(
        &mut self,
        i: &Operand,
        kept: &Operand,
        st: Ty,
        (ty, how): (TyId, Numeric),
    ) {
        let vt = self.cx.ty(ty);
        let back = self.rvalue_temp(st, Rvalue::Cast(kept.clone(), st));
        let same = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, back, i.clone()));
        // `i64` and `u64` hold each other's top half as other values with the same bits.
        let ok = if matches!((st, vt), (Ty::I64, Ty::U64) | (Ty::U64, Ty::I64)) {
            let s = self.rvalue_temp(Ty::I64, Rvalue::Cast(i.clone(), Ty::I64));
            let zero = cint(0, Ty::I64);
            let up = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Le, zero, s));
            self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, same, up))
        } else {
            same
        };
        self.any_write_fits(ok, ty, how);
    }

    /// The `TypeError` of a number that doesn't fit `ty` (`false` for a lookup's), unless `ok`.
    fn any_write_fits(&mut self, ok: Operand, ty: TyId, how: Numeric) {
        let (good, bad) = (self.new_block(), self.new_block());
        self.branch(ok, good, bad);
        self.switch_to(bad);
        if how == Numeric::Fits {
            let no = Operand::Const(Const::Bool(false), Ty::Bool);
            self.terminate(Terminator::Return(no));
            return self.switch_to(good);
        }
        let name = match self.cx.kind(ty) {
            TyKind::Int(k) => format!("{k:?}"),
            _ => "integer".to_string(),
        };
        self.panic_msg(&format!(
            "TypeError: the number written through `any` doesn't fit the type {}",
            name.to_lowercase()
        ));
        self.terminate(Terminator::Unreachable);
        self.switch_to(good);
    }
}
