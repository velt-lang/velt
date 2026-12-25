//! A read or write of a record that may be a view (record_view.rs), in a function whose `catch`
//! takes a `TypeError`: the view's own part of `Record`'s `[RECORD_GET]` and `[RECORD_SET]`, lowered
//! at the operation. In std's method an error reaches no `catch` of the program: a conversion's
//! `TypeError`, a value the source's record can't hold (any_record_misfit.rs) and a frozen
//! source's write stop the program there. Here each is thrown to the `catch`, as a read of an
//! array view throws its element's (`view_check_at`, #5314). So is what a getter of the source
//! throws, whatever the record's values. A plain record, and whatever the
//! source's own write leaves to std, takes std's method as before.

use velt_sema::hir::{self, DefId, PassMode, TyId};

use super::hook_calls::{self as hooks, ty, HookTy};
use super::operand::proj;
use super::{cint, FnLower, ScopeKind};
use crate::vir::{BinOp, BlockId, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// Before the call of std's method `def` with `argv` (module docs): the view's arm, its
    /// result at the place returned, on to the block returned (those of `arm`, a proxy's from
    /// record_routed.rs, where there is one); the current block goes on with std's call.
    pub(super) fn record_view_caught(
        &mut self,
        arm: Option<(BlockId, Option<Place>)>,
        def: DefId,
        modes: &[PassMode],
        args: &[hir::Expr],
        argv: &[Operand],
        ret: TyId,
    ) -> Option<(BlockId, Option<Place>)> {
        if !self.user_body || self.dead() || self.cx.boxing.record_views.is_empty() {
            return arm;
        }
        let (get, set) = match self.cx.hir.def(def) {
            hir::Def::Fn(f) => match f.name.rsplit_once("Record.") {
                Some((_, velt_common::std_key!(record_get))) => (true, false),
                Some((_, velt_common::std_key!(record_set))) => (false, true),
                _ => return arm,
            },
            _ => return arm,
        };
        let Some(recv) = args.first() else {
            return arm;
        };
        let rty = self.sub(recv.ty);
        // What a getter of the source throws (any_threw.rs; #3926).
        let threw = get && self.cx.hir.any_calls_throw() && self.routes_any_error();
        let caught = threw || self.cast_error_caught() || (set && self.routes_view_refusal());
        if !self.cx.record_view(rty) || !caught {
            return arm;
        }
        let any = self.cx.any_ty();
        // A read of `any` values converts nothing.
        if get && !threw && self.cx.view_record_value(rty).is_none_or(|v| v == any) {
            return arm;
        }
        let (view, no) = (self.new_block(), self.new_block());
        let (join, out) = arm.unwrap_or_else(|| {
            let vt = self.cx.ty(ret);
            let out = (vt != Ty::Unit).then(|| Place::local(self.temp(vt)));
            (self.new_block(), out)
        });
        let rec = self.record_place(argv[0].clone());
        let word = self.view_word(&rec, rty);
        let word = self.rvalue_temp(Ty::U64, Rvalue::Use(word));
        let is = Rvalue::Binary(BinOp::Ne, word.clone(), cint(0, Ty::U64));
        let is = self.rvalue_temp(Ty::Bool, is);
        self.branch(is, view, no);
        self.switch_to(view);
        // What the arm makes is dropped in the arm: the scope around it ends on the path of std's
        // call too, which makes none of it.
        self.push_scope(ScopeKind::Block);
        let src = self.rvalue_temp(Ty::Ptr, Rvalue::Cast(word, Ty::Ptr));
        let str_ty = self.cx.str_ty();
        let key = self.copy_to_temp(argv[1].clone(), Ty::Ptr);
        let kp = self.deref_param(key, str_ty);
        // What std's method takes of an owned key.
        let owned_key = matches!(modes.get(1), Some(PassMode::Owned));
        let at = self.cx.ty(any);
        if get {
            if owned_key {
                self.own_place(kp.clone(), str_ty);
            }
            let got = Place::local(self.temp(at));
            let have = self.new_block();
            let slow = self.view_get_own(&src, &kp, &got, have);
            self.switch_to(slow);
            let (s, k) = (
                ty::RecordViewSource::arg(src.clone()),
                ty::Str::arg(self.addr(kp.clone())),
            );
            hooks::record_view_get_one(self, s, k).emit_end_to(self, got.clone());
            self.goto(have);
            self.switch_to(have);
            let v = self.view_value(got, ret, src);
            if let Operand::Copy(p) = &v {
                self.take_temp(&p.clone());
            }
            if let Some(out) = &out {
                self.assign(out.clone(), Rvalue::Use(v));
            }
            self.pop_scope();
            self.goto(join);
        } else if set {
            let vty = self.sub(args[2].ty);
            let vt = self.cx.ty(vty);
            let given = match vt {
                Ty::Agg(_) => {
                    let p = self.operand_place(argv[2].clone(), Ty::Ptr);
                    proj(&p, Proj::Deref(vt))
                }
                _ => Place::local(self.copy_to_temp(argv[2].clone(), vt)),
            };
            let owned_value = matches!(modes.get(2), Some(PassMode::Owned));
            // The source's own write takes a share; std's method, where it isn't taken, the value.
            // An `any` handed over needs no share: it stays the caller's where it isn't taken.
            let whole = owned_value && vty == any;
            let boxed = Place::local(self.temp(at));
            if whole {
                // (A copy: the caller's own slot isn't let out, which would cost every write.)
                self.assign(boxed.clone(), Rvalue::Use(Operand::Copy(given.clone())));
            } else {
                let share = self.share_value(Operand::Copy(given.clone()), vty);
                match vty == any {
                    true => self.assign(boxed.clone(), Rvalue::Use(share)),
                    false => self.any_box_into(share, vty, &boxed),
                }
            }
            let owned_value = owned_value && !whole;
            let taken = |lw: &mut Self| {
                if owned_key {
                    lw.drop_glue(kp.clone(), str_ty);
                }
                if owned_value {
                    lw.drop_glue(given.clone(), vty);
                }
            };
            let ok = self.new_block();
            let addr = self.addr(boxed.clone());
            let (rest, st) = self.view_try_own(&src, &kp, addr.clone(), ok);
            self.switch_to(rest);
            if let (Some(st), true) = (&st, self.routes_view_refusal()) {
                // A proxy's write is its trap's, which std's method calls.
                if let (true, Some(sty)) = (
                    self.cx.boxing.proxy_class.get().is_some(),
                    self.cx.view_source_ty(),
                ) {
                    let target = self.view_target(&rec, rty, sty);
                    let table = self.proxy_table();
                    let desc = Operand::Copy(proj(&target, Proj::Field(1)));
                    let is = Rvalue::Binary(BinOp::Eq, desc, table);
                    let is = self.rvalue_temp(Ty::Bool, is);
                    let (proxy, other) = (self.new_block(), self.new_block());
                    self.branch(is, proxy, other);
                    self.switch_to(proxy);
                    if !whole {
                        self.drop_glue(boxed.clone(), any);
                    }
                    self.goto(no);
                    self.switch_to(other);
                }
                // What the source refuses, std throws; the rest it writes.
                if owned_value {
                    self.drop_glue(given.clone(), vty);
                }
                let st = self.rvalue_temp(Ty::I32, Rvalue::Cast(st.clone(), Ty::I32));
                let s = ty::RecordViewSource::arg(src.clone());
                let k = ty::Str::arg(self.addr(kp.clone()));
                hooks::record_view_set_rest_or_throw(
                    self,
                    s,
                    k,
                    ty::Any::moved(addr),
                    ty::I32::arg(st),
                )
                .emit_thrown(self);
                if owned_key {
                    self.drop_glue(kp.clone(), str_ty);
                }
                self.pop_scope();
                self.goto(join);
                self.switch_to(ok);
                taken(self);
                self.goto(join);
                self.switch_to(no);
                return Some((join, out));
            }
            if let Some(st) = &st {
                // (The message reads the key, which std's method only borrows.)
                self.view_frozen_field(st, &kp, &addr, |lw| {
                    if owned_value {
                        lw.drop_glue(given.clone(), vty);
                    }
                });
                self.view_misfit(st, &addr, |lw| taken(lw));
            }
            if !whole {
                self.drop_glue(boxed, any);
            }
            self.goto(no);
            self.switch_to(ok);
            taken(self);
            self.pop_scope();
            self.goto(join);
        }
        self.switch_to(no);
        Some((join, out))
    }
}
