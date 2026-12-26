//! A write of a frozen array (`Object.freeze`, frozen_mark.rs) through `any`: its slots test the mark
//! first, and std's `frozenArrayRefusal` (std/lang/hooks/frozen.velt) has the message of Node's
//! `TypeError` for the write, or none where Node's algorithm writes nothing. A refused write leaves
//! its slot as `ST_REFUSED`, for the site to throw.

use velt_sema::hir::{self, TyId, TyKind};

use super::any_set::ST_REFUSED;
use super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::operand::proj;
use super::{cint, FnLower};
use crate::vir::{self, BinOp, Const, Operand, Place, Proj, Rvalue, Ty, STR_AGG};

/// The array methods that write their array, each with the arguments its error depends on.
const MUTATORS: [(&str, &[u64]); 9] = [
    ("push", &[]),
    ("pop", &[]),
    ("shift", &[]),
    ("unshift", &[]),
    ("splice", &[0, 1]),
    ("fill", &[1, 2]),
    ("copyWithin", &[0, 1, 2]),
    ("sort", &[]),
    ("reverse", &[]),
];

impl FnLower<'_, '_> {
    /// Before a call of the array method `name` through `any` on the array of type `ty` at `data`,
    /// with the arguments `argv`: one that writes a frozen array is refused, its message in the
    /// `any` at `out`, the arguments dropped.
    pub(super) fn refuse_frozen_call(
        &mut self,
        data: vir::Local,
        ty: TyId,
        name: &str,
        (argv, argc): (vir::Local, vir::Local),
        out: vir::Local,
    ) {
        let Some(&(op, nums)) = MUTATORS.iter().find(|m| m.0 == name) else {
            return;
        };
        self.when_frozen_array(data, ty, |lw| {
            let mut given = [0, 1, 2].map(|_| nan());
            for (slot, &at) in given.iter_mut().zip(nums) {
                *slot = lw.number_arg((argv, argc), at);
            }
            let n = Rvalue::Cast(Operand::Copy(Place::local(argc)), Ty::F64);
            let n = lw.rvalue_temp(Ty::F64, n);
            let outp = lw.any_out(out);
            lw.refuse_with((data, ty), (op, given, n), &outp, |lw| {
                lw.any_drop_args(argv, 0, argc);
            });
        });
    }

    /// Before the element `index` (`length` without one) of the array of type `ty` at `data` is
    /// written the `any` at `*v`: refused, `*v` the message, where the array is frozen.
    pub(super) fn refuse_frozen_store(
        &mut self,
        data: vir::Local,
        ty: TyId,
        index: Option<Operand>,
        v: vir::Local,
    ) {
        self.when_frozen_array(data, ty, |lw| {
            let op = if index.is_some() { "set" } else { "length" };
            let given = [index.unwrap_or_else(nan), nan(), nan()];
            let vp = lw.any_out(v);
            let one = Operand::Const(Const::Float(1.0), Ty::F64);
            lw.refuse_with((data, ty), (op, given, one), &vp, |lw| {
                let any = lw.cx.any_ty();
                let vp = lw.any_out(v);
                lw.drop_glue(vp, any);
            });
        });
    }

    /// `f` where the array of type `ty` at `data` is frozen; on after it.
    fn when_frozen_array(&mut self, data: vir::Local, ty: TyId, f: impl FnOnce(&mut Self)) {
        if !self.cx.frozen_array(ty) {
            return;
        }
        let vp = self.any_value_place(data, ty);
        let Some(frozen) = self.frozen_test(&vp, ty) else {
            return;
        };
        let (yes, on) = (self.new_block(), self.new_block());
        self.branch(frozen, yes, on);
        self.switch_to(yes);
        f(self);
        self.goto(on);
        self.switch_to(on);
    }

    /// The write `op` of the array of type `ty` at `data`, given `nums` and `argc` arguments in all:
    /// with a message, `drop` and the slot is refused, the message at `out`; on otherwise.
    fn refuse_with(
        &mut self,
        (data, ty): (vir::Local, TyId),
        (op, [a, b, c], argc): (&str, [Operand; 3], Operand),
        out: &Place,
        drop: impl FnOnce(&mut Self),
    ) {
        let vp = self.any_value_place(data, ty);
        let arr = self.content(&vp, ty);
        let len = Rvalue::Cast(Operand::Copy(proj(&arr, Proj::Field(1))), Ty::F64);
        let len = self.rvalue_temp(Ty::F64, len);
        let op = self.str_lit(op);
        let op = self.copy_to_temp(op, Ty::Agg(STR_AGG));
        let op = ty::Str::arg(self.addr(Place::local(op)));
        let msg = Place::local(self.temp(Ty::Agg(STR_AGG)));
        let [len, a, b, c, argc] = [len, a, b, c, argc].map(ty::F64::arg);
        hooks::frozen_array_refusal(self, Construct::Refusals, op, len, a, b, c, argc)
            .emit_to(self, msg.clone());
        let said = self.str_len(Operand::Copy(msg.clone()));
        let said = Rvalue::Binary(BinOp::Ne, said, cint(0, Ty::U64));
        let said = self.rvalue_temp(Ty::Bool, said);
        let (refused, on) = (self.new_block(), self.new_block());
        self.branch(said, refused, on);
        self.switch_to(refused);
        drop(self);
        let str_ = self.cx.str_ty();
        self.any_box_into(Operand::Copy(msg), str_, out);
        self.ret_status(ST_REFUSED);
        // (An empty text holds nothing to give back.)
        self.switch_to(on);
    }

    /// Argument `i` of `argv` when it is a number, else `NaN`, as one left out.
    fn number_arg(&mut self, (argv, argc): (vir::Local, vir::Local), i: u64) -> Operand {
        let n = Place::local(self.temp(Ty::F64));
        self.assign(n.clone(), Rvalue::Use(nan()));
        let at = cint(i as i128, Ty::U64);
        let given = Operand::Copy(Place::local(argc));
        let given = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Lt, at.clone(), given));
        let (look, held, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(given, look, done);
        self.switch_to(look);
        let (any, f64_) = (
            self.cx.any_ty(),
            self.cx.intern(TyKind::Float(hir::FloatTy::F64)),
        );
        let ap = self.any_arg_place(argv, at);
        let is = self.any_holds_own(&ap, any, f64_);
        self.branch(is, held, done);
        self.switch_to(held);
        let at = self.copy_to_temp(Operand::Copy(proj(&ap, Proj::Field(0))), Ty::Ptr);
        let v = Operand::Copy(self.any_value_place(at, f64_));
        self.assign(n.clone(), Rvalue::Use(v));
        self.goto(done);
        self.switch_to(done);
        Operand::Copy(n)
    }
}

fn nan() -> Operand {
    Operand::Const(Const::Float(f64::NAN), Ty::F64)
}
