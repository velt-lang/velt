//! A write through a record view (record_view.rs) of a value its source can't hold: the view is a
//! `Record<string, unknown>`, or one of other values, of a `Record<string, number>` (#5343).
//! Node stores the value; Velt's record has no place for one of another type, so the write stops
//! with a `TypeError` that names the key and the record's type, thrown to a `catch` of the function
//! that writes (record_view_caught.rs). Only a value that no conversion takes is one: a string for
//! a number, a number for an array.

use velt_sema::hir::{DefId, FloatTy, LitValue, TyId, TyKind};

use super::any::{FOUND, TAG_BOOLEAN, TAG_NUMBER, TAG_STRING};
use super::any_errors::article_of;
use super::any_try_set::ST_MISFIT;
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Terminator, Ty, STR_AGG};

/// Deeper than this, a value type is not looked into (recursive types).
const MAX_DEPTH: u32 = 8;

impl FnLower<'_, '_> {
    /// In `Glue::AnyTrySet` of the record `ty` of `val` values: where the `any` at `*v` is a value
    /// no conversion makes a `val` of, it is replaced by the error's message for the key at `key`,
    /// and `ST_MISFIT` returned. Goes on for any other value.
    pub(super) fn record_misfit(
        &mut self,
        (key, v): (vir::Local, vir::Local),
        ty: TyId,
        val: TyId,
    ) {
        let (primitives, objects) = (self.primitives(val, 0), self.holds_objects(val));
        if !primitives && !objects {
            return;
        }
        let vpl = self.any_out(v);
        let tag = self.any_tag_of(Operand::Copy(proj(&vpl, Proj::Field(1))));
        let tag = self.rvalue_temp(Ty::U64, Rvalue::Use(tag));
        let accepts = self.value_accepts(&vpl, val);
        let mut bad = self.rvalue_temp(Ty::Bool, Rvalue::Unary(vir::UnOp::Not, accepts));
        if !primitives {
            // An object may be viewed or converted; a primitive is never one.
            let mut plain = Operand::Const(vir::Const::Bool(false), Ty::Bool);
            for t in [TAG_NUMBER, TAG_STRING, TAG_BOOLEAN] {
                let is = Rvalue::Binary(BinOp::Eq, tag.clone(), cint(t as i128, Ty::U64));
                let is = self.rvalue_temp(Ty::Bool, is);
                plain = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitOr, plain, is));
            }
            bad = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::BitAnd, bad, plain));
        }
        let (misfit, on) = (self.new_block(), self.new_block());
        self.branch(bad, misfit, on);
        self.switch_to(misfit);
        let msg = self.misfit_message(key, tag, ty, val);
        let any = self.cx.any_ty();
        self.drop_glue(vpl.clone(), any);
        let str_ty = self.cx.str_ty();
        self.any_box_into(msg, str_ty, &vpl);
        self.ret_status(ST_MISFIT);
        self.switch_to(on);
    }

    /// `the value of 'b' is not a number (it is a string): the object is a Record<string,
    /// number>`, for the value of tag `tag` under the key at `key`: an owned string.
    fn misfit_message(&mut self, key: vir::Local, tag: Operand, ty: TyId, val: TyId) -> Operand {
        let (want, name) = (self.any_target_name(val), self.any_target_name(ty));
        let (buf, bp) = self.new_strbuf(64);
        self.push_text(&bp, "the value of '");
        self.push_str(&bp, Operand::Copy(Place::local(key)));
        let an = article_of(&want);
        self.push_text(&bp, &format!("' is not {an} {want} (it is "));
        let blocks: Vec<_> = FOUND.iter().map(|_| self.new_block()).collect();
        let done = self.new_block();
        self.terminate(Terminator::Switch {
            value: tag,
            cases: (blocks.iter().enumerate())
                .map(|(k, b)| (k as i128, *b))
                .collect(),
            default: done,
        });
        for (found, b) in FOUND.iter().zip(blocks) {
            self.switch_to(b);
            self.push_text(&bp, found);
            self.goto(done);
        }
        self.switch_to(done);
        self.push_text(&bp, &format!("): the object is a {name}"));
        Operand::Copy(Place::local(buf))
    }

    /// Is `t` a primitive type, whose values no object converts to: a number, a string, a boolean,
    /// a symbol, a string literal type (not an `f32`, which takes a `number` held as `any`), or
    /// one of those or nothing, or a union of them?
    fn primitives(&mut self, t: TyId, depth: u32) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        match self.cx.kind(t) {
            TyKind::Bool
            | TyKind::Int(_)
            | TyKind::Float(FloatTy::F64)
            | TyKind::Str
            | TyKind::Symbol
            | TyKind::Literal(LitValue::Str(_)) => true,
            TyKind::Option(inner, _) => self.primitives(inner, depth + 1),
            _ if self.cx.is_union(t) => {
                let members = self.union_members(t);
                !members.is_empty() && members.into_iter().all(|m| self.primitives(m, depth + 1))
            }
            _ => false,
        }
    }

    /// Is `t` an array, or a class or object type with fields, which no primitive converts to?
    fn holds_objects(&mut self, t: TyId) -> bool {
        let fields = |lw: &Self, d: DefId| match lw.cx.hir.def(d) {
            velt_sema::hir::Def::Adt(a) => !a.fields.is_empty(),
            _ => false,
        };
        match self.cx.kind(t) {
            TyKind::Array(_) => true,
            TyKind::Adt(d, _) => fields(self, d) && !self.is_bigint(t),
            _ => false,
        }
    }

    /// After a view's write answered `st` (`Glue::AnyTrySet`) for the `any` at address `v`:
    /// `ST_MISFIT` stops with the `TypeError` whose message `*v` holds, thrown to a `catch` of
    /// this function that takes it (`owned` dropped first). Goes on in the block of any other
    /// status.
    pub(super) fn view_misfit(
        &mut self,
        st: &Operand,
        v: &Operand,
        before: impl FnOnce(&mut Self),
    ) {
        let is = Rvalue::Binary(BinOp::Eq, st.clone(), cint(ST_MISFIT, Ty::U8));
        let is = self.rvalue_temp(Ty::Bool, is);
        let (yes, rest) = (self.new_block(), self.new_block());
        self.branch(is, yes, rest);
        self.switch_to(yes);
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let msg = proj(&self.operand_place(v.clone(), Ty::Ptr), Proj::Deref(avt));
        before(self);
        let boxed = Place::local(self.copy_to_temp(Operand::Copy(msg), avt));
        let text = super::any_not_fn::TypeErrorText::Boxed(boxed.clone());
        if !self.throw_type_error_text(text) {
            let str_ty = self.cx.str_ty();
            let msg = self.any_unbox(&boxed, any, str_ty);
            let m = Place::local(self.copy_to_temp(msg, Ty::Agg(STR_AGG)));
            let ma = self.addr(m);
            self.panic_with_key("TypeError: ", &ma, "");
            self.terminate(Terminator::Unreachable);
        }
        self.switch_to(rest);
    }
}
