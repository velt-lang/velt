//! A record operation whose proxy trap's error the body routes (#5424): in a user body, a call
//! of `Record`'s `[RECORD_GET]` and the others on a record of a view type (record_view.rs) first
//! tests whether the record is a view of a proxy, and then calls the `Proxy` method behind the
//! operation itself, as a typed proxy's field read does (proxy_routed.rs). The trap's error goes
//! to the innermost `catch` or leaves the function, whose type velt_sema grew with it
//! (`record_trap_src`). Any other record takes std's method as before, and so does every
//! operation where no trap throws or no `catch` takes the error.

use velt_sema::hir::{self, DefId, PassMode, TyId, TyKind};
use velt_sema::record_traps::{record_method, record_trap_method};

use super::any_proxy::ProxyKey;
use super::operand::proj;
use super::{FnLower, ScopeKind};
use crate::vir::{BinOp, BlockId, Const, FuncId, Operand, Place, Proj, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// Before the call of std's method `def` with `argv` (module docs): the proxy's arm, its
    /// result at the place returned, on to the block returned; the current block goes on with
    /// std's call. `None`: no such operation, nothing emitted.
    pub(super) fn record_routed(
        &mut self,
        def: DefId,
        modes: &[PassMode],
        args: &[hir::Expr],
        argv: &[Operand],
        ret: TyId,
    ) -> Option<(BlockId, Option<Place>)> {
        if !self.user_body || self.dead() || !self.cx.trap_errors() {
            return None;
        }
        let name = match self.cx.hir.def(def) {
            hir::Def::Fn(f) => record_method(&f.name)?.to_string(),
            _ => return None,
        };
        let trap = record_trap_method(&name)?;
        if name == velt_common::std_key!(record_get) && self.cx.hir.types().one_error.is_some() {
            // A read is one in std's method ([`Self::view_get_proxy`]). The others keep their test here:
            // what a proxy refuses of a write is told where the program writes, and each does more
            // after the test than a read.
            return None;
        }
        let rty = self.sub(args.first()?.ty);
        if !self.cx.record_view(rty) || self.cx.boxing.proxy_class.get().is_none() {
            return None;
        }
        let (pty, r) = self.proxy_route(trap)?;
        // A `set` trap that throws nothing is routed for the `TypeError` of its answering `false`.
        if (r.throws.is_some() || trap != velt_common::std_key!(proxy_set))
            && !self.trap_error_goes(r.throws)
            && !(trap == velt_common::std_key!(proxy_set) && self.refusal_goes())
        {
            return None;
        }
        let sty = self.cx.view_source_ty()?;
        let (view, yes, no, join) = (
            self.new_block(),
            self.new_block(),
            self.new_block(),
            self.new_block(),
        );
        let rec = self.record_place(argv[0].clone());
        let word = self.view_word(&rec, rty);
        let zero = super::cint(0, Ty::U64);
        let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, word, zero));
        self.branch(is, view, no);
        self.switch_to(view);
        let target = self.view_target(&rec, rty, sty);
        let table = self.proxy_table();
        let desc = Operand::Copy(proj(&target, Proj::Field(1)));
        let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, table));
        self.branch(is, yes, no);
        self.switch_to(yes);
        // What the arm makes is dropped in the arm: the scope around it ends on the path of
        // std's call too, which makes none of it.
        self.push_scope(ScopeKind::Block);
        let obj = self.copy_to_temp(Operand::Copy(proj(&target, Proj::Field(0))), Ty::Ptr);
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let key = argv.get(1).map(|k| self.copy_to_temp(k.clone(), Ty::Ptr));
        let vt = self.cx.ty(ret);
        let out = (vt != Ty::Unit).then(|| Place::local(self.temp(vt)));
        let got = match (name.as_str(), key) {
            (velt_common::std_key!(record_get), Some(k)) => {
                let res = Place::local(self.temp(avt));
                let at = self.addr(res.clone());
                let of = Operand::Copy(Place::local(obj));
                let args = [of, Operand::Copy(Place::local(k)), at.clone()];
                if !r.throws.is_some_and(|e| self.proxy_get_try(e, args, any)) {
                    self.proxy_get_direct((obj, pty, &r), ProxyKey::Str(k), at);
                }
                match self.cx.kind(ret) {
                    TyKind::Option(v, _) if v == any => {
                        let some = Operand::Const(Const::Bool(true), Ty::Bool);
                        self.build_agg(ret, vec![some, Operand::Copy(res)])
                    }
                    _ => self.any_unbox(&res, any, ret),
                }
            }
            (velt_common::std_key!(record_set), Some(k)) => {
                let vty = self.sub(args[2].ty);
                let vt = self.cx.ty(vty);
                let v = match vt {
                    Ty::Agg(_) => {
                        let p = self.operand_place(argv[2].clone(), Ty::Ptr);
                        Operand::Copy(proj(&p, Proj::Deref(vt)))
                    }
                    _ => argv[2].clone(),
                };
                let v = match modes[2] {
                    PassMode::Owned | PassMode::Copy => v,
                    _ => self.share_value(v, vty),
                };
                let boxed = Place::local(self.temp(avt));
                match vty == any {
                    true => self.assign(boxed.clone(), Rvalue::Use(v)),
                    false => self.any_box_into(v, vty, &boxed),
                }
                let at = self.addr(boxed);
                self.proxy_set_direct((obj, pty, &r), ProxyKey::Str(k), at);
                super::unit()
            }
            (_, key) => {
                let args = match key {
                    Some(k) => vec![(self.proxy_key(ProxyKey::Str(k)), any)],
                    None => vec![],
                };
                self.proxy_direct_call(&r, obj, pty, args)
            }
        };
        // What std's method would have taken of an owned key.
        if let (Some(k), Some(PassMode::Owned)) = (key, modes.get(1)) {
            let str_ty = self.cx.intern(TyKind::Str);
            let kp = self.deref_param(k, str_ty);
            self.drop_glue(kp, str_ty);
        }
        if let Operand::Copy(p) = &got {
            self.take_temp(&p.clone());
        }
        if let Some(out) = &out {
            self.assign(out.clone(), Rvalue::Use(got));
        }
        self.pop_scope();
        self.goto(join);
        self.switch_to(no);
        Some((join, out))
    }

    /// In `recordViewGet` of the string at `kp`, of the view of type `rty` at `r`, and in the read of one
    /// whose value is converted where it is read (record_view_caught.rs): a proxy's `get` trap, its answer
    /// into `got` and on to `done`, where what it throws can leave; the current block goes on with any
    /// other source.
    ///
    /// With one error type for all, std's methods hand a trap's error to their caller. So a read
    /// tests for a view once, in the method: a test where the program reads (`record_routed`) was one more
    /// before each, of every function, as any may throw then.
    pub(super) fn view_get_proxy(
        &mut self,
        (r, rty): (&Place, TyId),
        kp: &Place,
        got: &Place,
        done: BlockId,
    ) {
        let one = self.cx.hir.types().one_error.is_some();
        if !one || !self.cx.trap_errors() || self.cx.boxing.proxy_class.get().is_none() {
            return;
        }
        let route = self.proxy_route(velt_common::std_key!(proxy_get));
        let err = route.and_then(|(_, r)| r.throws);
        let (Some(e), Some(sty)) = (err, self.cx.view_source_ty()) else {
            return;
        };
        if !self.trap_error_goes(err) {
            return;
        }
        let target = self.view_target(r, rty, sty);
        let table = self.proxy_table();
        let desc = Operand::Copy(proj(&target, Proj::Field(1)));
        let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, table));
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is, yes, no);
        self.switch_to(yes);
        let obj = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Use(Operand::Copy(proj(&target, Proj::Field(0)))),
        );
        let (key, out) = (self.addr(kp.clone()), self.addr(got.clone()));
        let any = self.cx.any_ty();
        let next = match self.proxy_get_try(e, [obj, key, out], any) {
            true => done,
            false => no,
        };
        self.goto(next);
        self.switch_to(no);
    }

    /// The write `r[k] = v` that std's method `def` makes with `argv`, by std's
    /// `recordSetRefusable` instead: its code, its arguments and what it throws. Where a `set` trap
    /// may refuse the write and what that throws goes from here; `None` elsewhere.
    pub(super) fn refusable_set(
        &mut self,
        def: DefId,
        modes: &[PassMode],
        args: &[hir::Expr],
        argv: &[Operand],
    ) -> Option<(FuncId, Vec<Operand>, Option<TyId>)> {
        if !self.user_body || self.dead() || !self.cx.trap_errors() {
            return None;
        }
        let hir::Def::Fn(f) = self.cx.hir.def(def) else {
            return None;
        };
        let set = velt_common::std_key!(record_set);
        if record_method(&f.name) != Some(set) {
            return None;
        }
        let [rec, key, value] = args else {
            return None;
        };
        let (rty, kty, vty) = (self.sub(rec.ty), self.sub(key.ty), self.sub(value.ty));
        let views = self.cx.record_view(rty) && self.cx.boxing.proxy_class.get().is_some();
        if !views || !matches!(self.cx.kind(kty), TyKind::Str) || !self.routes_refusal() {
            return None;
        }
        let hook = velt_common::std_hook!(record_set_refusable);
        let h = self.cx.std_hook_if_loaded(hook)?;
        let own: Vec<PassMode> = self.cx.fn_def(h).params.iter().map(|p| p.mode).collect();
        let throws = self.cx.call_sig(h, &[vty]).1;
        if own.len() != modes.len() || own[..2] != modes[..2] || !self.trap_error_goes(throws) {
            return None;
        }
        let fid = self.cx.func_for(h, vec![vty]);
        // (Without where the caller is, which std's method takes last.)
        Some((fid, argv.get(..3)?.to_vec(), throws))
    }

    /// The `delete` or the `Object.assign` that std's method `def` makes with `argv` on a record that
    /// may be a view (a write has an arm for a view: record_view_caught.rs), or a write of one that
    /// may be frozen, by the function of std/lang/hooks/any_record.velt that throws the
    /// `TypeError` of one the view's source refuses (#379), as
    /// [`refusable_set`](Self::refusable_set) gives it. Where that error reaches a `catch`; `None`
    /// elsewhere, where the refusal stops the program.
    pub(super) fn caught_write(
        &mut self,
        def: DefId,
        modes: &[PassMode],
        args: &[hir::Expr],
        argv: &[Operand],
    ) -> Option<(FuncId, Vec<Operand>, Option<TyId>)> {
        let hir::Def::Fn(f) = self.cx.hir.def(def) else {
            return None;
        };
        let hook = match record_method(&f.name)? {
            velt_common::std_key!(record_delete) => velt_common::std_hook!(record_delete_caught),
            velt_common::std_key!(record_extend) => velt_common::std_hook!(record_extend_caught),
            // (The record itself refuses where it was frozen through a view of it.)
            velt_common::std_key!(record_set) if self.frozen_record().is_some() => {
                velt_common::std_hook!(record_set_caught)
            }
            _ => return None,
        };
        let rty = self.sub(args.first()?.ty);
        let (k, value) = self.prelude_record(rty)?;
        if !self.cx.record_view(rty)
            || !matches!(self.cx.kind(k), TyKind::Str)
            || !self.routes_view_refusal()
        {
            return None;
        }
        let h = self.cx.std_hook_if_loaded(hook)?;
        let own: Vec<PassMode> = self.cx.fn_def(h).params.iter().map(|p| p.mode).collect();
        if own != modes {
            return None;
        }
        let throws = self.cx.call_sig(h, &[value]).1;
        let fid = self.cx.func_for(h, vec![value]);
        // (Without where the caller is, which std's method takes last.)
        Some((fid, argv.get(..own.len())?.to_vec(), throws))
    }

    /// After std's call gave `v`: joined with the proxy's arm, the result of either, owned.
    pub(super) fn record_routed_join(
        &mut self,
        arm: Option<(BlockId, Option<Place>)>,
        v: Operand,
        ret: TyId,
    ) -> Operand {
        let Some((join, out)) = arm else {
            return v;
        };
        if let Operand::Copy(p) = &v {
            self.take_temp(&p.clone());
        }
        if let Some(out) = &out {
            self.assign(out.clone(), Rvalue::Use(v));
        }
        self.goto(join);
        self.switch_to(join);
        match out {
            Some(out) => {
                self.own_place(out.clone(), ret);
                Operand::Copy(out)
            }
            None => super::unit(),
        }
    }
}
