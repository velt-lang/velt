//! Record views (#379; std/lang/hooks/any_record.velt, std/prelude/record.velt): `x as
//! Record<string, any>` of an `any` holding an object or another record is a view of that one
//! object, as in Node, not the copy `anyToRecordAny` makes (any_to_record.rs).
//!
//! Only the *view types* can hold a view: the record types with `any` values an `any` is
//! converted to in the program's own code (`unknown` values are `any` ones by then). A view is a
//! record whose entries (field 0) are a mirror of the source's, and whose field 4 (`view`, 0 in
//! any other record) holds a counted pointer to the hook object `RecordViewSource`, which holds
//! the source as an `any`. std's `Record` methods call the `recordView*` intrinsics: in a view
//! type, `recordViewIs` tests field 4, and for a view a keyed read or write goes to the source
//! through `any` (`recordViewGetOne` and the other hooks), while a read of the whole record first
//! rebuilds the mirror (`recordViewSyncAll`). In any other record type `recordViewIs` is `false`
//! and the others are no code, so a program without views compiles as before.
//!
//! | operation on a view | done as |
//! |---|---|
//! | `r[k]`, `Object.hasOwn(r, k)` | the source's own entry `k`, through `any` |
//! | `k in r` | `k in` the source, through `any`: what it inherits too (a class's methods) |
//! | `Object.keys` | the source's |
//! | `Object.values` / `entries`, `size`, the glue that reads field 0 | the mirror rebuilt from the source, in its order, then the mirror's |
//! | `r[k] = v`, `delete r[k]` | written to the source, or deleted from it, through `any`; a key a fixed shape has no room for, or a field deleted, stops the program with Node's `TypeError` (#4472) |
//! | a spread or `Object.assign` into it | each key written to the source |
//! | deep copy, transfer | a plain record of the mirror (field 4 none) |
//!
//! **Typed values.** A record type with string keys and values of another type an `any` is
//! converted to in the program's own code is a view type too (#4809): a read converts the
//! source's value to the value type (a `TypeError` where it isn't one), a write converts the
//! value to `any` and writes it to the source. Before, only a proxy got a view there, and any
//! other object a copy that writes through the record never reached.
//!
//! **Proxies.** A proxy held as a record is a view whose source is the `Proxy`: each of these runs
//! its traps, a symbol key too. What one throws here ends the process: the program's own code runs
//! them at the operation (record_routed.rs, #5424). No view type is proxiable (proxy_typed.rs).
//!
//! **Identity.** An object has at most one live view per record type: std's table of views
//! (rt_abi.md "Views") keeps it with the array views, keyed by the object's address with bit 0
//! set (which no array's data pointer can be) and the view type's number (`view_key`). So two
//! conversions of one object to one type are one value (`===`); a conversion to another record
//! type is another view, laid out as its type, of the same source. A view's drop removes its
//! entry before it releases the source.

use velt_sema::hir::{self, DefId, Intrinsic, TyId, TyKind};

use super::any_member::{SLOT_GET, ST_OK};
use super::any_proxy::ProxyKey;
use super::any_try_set::{SLOT_TRY_SET, ST_FROZEN_FIELD};
use super::boxing::Boxing;
use super::glue::Glue;
use super::hook_calls::{self as hooks, ty, Construct, HookTy};
use super::operand::proj;
use super::record_view_own::literal_true;
use super::{cint, unit, Cx, FnLower, Work};
use crate::vir::{BinOp, BlockId, Callee, Const, Operand, Place, Proj, Rvalue, Ty};

/// Whether the program has record views at all (its calls: `hook_calls.rs`).
const VIEW_NEW: &str = velt_common::std_hook!(record_view_new);
/// The hook class a view's field 4 points at.
pub(super) const VIEW_SOURCE: &str = velt_common::std_hook!(record_view_source);
/// The record field that holds a view's source (std/prelude/record.velt).
pub(super) const VIEW_FIELD: u32 = 4;
impl Cx<'_> {
    /// May a value of the record type `t` be a view?
    pub(super) fn record_view(&self, t: TyId) -> bool {
        !self.boxing.record_views.is_empty() && self.boxing.record_views.contains(&self.ph_rep(t))
    }

    /// The value type of the prelude's `Record<string, V>` that `t` is, `None` for another type.
    pub(super) fn view_record_value(&self, t: TyId) -> Option<TyId> {
        let TyKind::Adt(d, args) = self.raw_kind(t) else {
            return None;
        };
        let hir::Def::Adt(a) = self.hir.def(*d) else {
            return None;
        };
        let named =
            a.name == "Record" || a.name.ends_with("::Record") || a.name.ends_with(".Record");
        if !named || a.fields.first().map(|f| f.name.as_str()) != Some("entries") {
            return None;
        }
        match args.as_slice() {
            [k, v] if matches!(self.raw_kind(*k), TyKind::Str) => Some(*v),
            _ => None,
        }
    }

    /// Record an `AnyTo` to the type `t` (not counted in the standard library): a record type
    /// with string keys may become a view type.
    pub(super) fn note_record_view(&mut self, t: TyId) {
        if !self.lowering_std() && self.view_record_value(t).is_some() {
            self.facts.record_view_targets.insert(t);
        }
    }

    /// Is the code being lowered the standard library's (a std body or its shared glue)?
    pub(super) fn lowering_std(&self) -> bool {
        self.shapes.std_glue
            || self.cur_def.is_some_and(|d| match self.hir.def(d) {
                hir::Def::Fn(f) => f
                    .name
                    .starts_with(velt_common::std_modules::CANONICAL_PREFIX),
                _ => false,
            })
    }

    /// The view types implied by this pass's facts.
    pub(super) fn close_record_views(&mut self, next: &mut Boxing) {
        if self.facts.record_view_targets.is_empty() || !self.views_demanded(VIEW_NEW) {
            return;
        }
        let targets = self.facts.record_view_targets.iter().copied();
        next.record_views.extend(targets);
    }

    /// The hook class `RecordViewSource`, as a type.
    pub(super) fn view_source_ty(&mut self) -> Option<TyId> {
        let d: DefId = self.std_hook_if_loaded(VIEW_SOURCE)?;
        Some(self.intern(TyKind::Adt(d, vec![])))
    }
}

impl FnLower<'_, '_> {
    /// `op` (a record object's pointer) at a place, for `field_place`.
    pub(super) fn record_place(&mut self, op: Operand) -> Place {
        match op {
            Operand::Copy(p) => p,
            op => {
                let t = self.temp(Ty::Ptr);
                self.assign(Place::local(t), Rvalue::Use(op));
                Place::local(t)
            }
        }
    }

    /// For the record of the view type `ty` at `r`: its source (field 4) when it is a view, then
    /// `body` with that source, on to the block after; nothing more for a plain record.
    pub(super) fn when_view(
        &mut self,
        r: &Place,
        ty: TyId,
        body: impl FnOnce(&mut Self, Operand, Place),
    ) {
        let word = self.view_word(r, ty);
        let is = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ne, word.clone(), cint(0, Ty::U64)),
        );
        let (yes, join) = (self.new_block(), self.new_block());
        self.branch(is, yes, join);
        self.switch_to(yes);
        let src = self.rvalue_temp(Ty::Ptr, Rvalue::Cast(word, Ty::Ptr));
        let mirror = self.field_place(r, ty, 0);
        body(self, src, mirror);
        self.goto(join);
        self.switch_to(join);
    }

    /// The `recordView*` intrinsics (module docs). In a record type that is no view type:
    /// `recordViewIs` is `false`, `recordViewGet` and `recordViewKeys` a zero value (behind that `false`) and the
    /// others no code.
    pub(super) fn record_view_intrinsic(
        &mut self,
        i: Intrinsic,
        args: &[hir::Expr],
        ty: TyId,
    ) -> Operand {
        let Some(r) = args.first() else {
            return unit();
        };
        let rty = self.sub(r.ty);
        // A shaped record becomes a plain one before a read of the whole record (record_shaped.rs).
        if i == Intrinsic::RecordViewSync && self.cx.record_shaped(rty) {
            let op = self.expr(r);
            let rp = self.record_place(op);
            self.record_unshape(&rp, rty);
            if self.cx.record_view(rty) {
                self.when_view(&rp, rty, |lw, s, mirror| lw.view_resync(s, mirror, rty));
            }
            return unit();
        }
        if !self.cx.record_view(rty) {
            return match i {
                Intrinsic::RecordViewIs
                | Intrinsic::RecordViewProxy
                | Intrinsic::RecordViewHas
                | Intrinsic::RecordViewIn => Operand::Const(Const::Bool(false), Ty::Bool),
                Intrinsic::RecordViewGet | Intrinsic::RecordViewKeys => {
                    let st = self.sub(ty);
                    let vt = self.cx.ty(st);
                    self.zero_value(vt)
                }
                _ => unit(),
            };
        }
        let r = self.expr(r);
        let r = self.record_place(r);
        let key = args.get(1).map(|k| self.sub(k.ty));
        let symbol = key.is_some_and(|k| matches!(self.cx.kind(k), TyKind::Symbol));
        match i {
            Intrinsic::RecordViewIs => {
                let word = self.view_word(&r, rty);
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, word, cint(0, Ty::U64)))
            }
            Intrinsic::RecordViewProxy => {
                let (Some(sty), Some(_)) = (self.cx.view_source_ty(), self.cx.boxing.proxy_class)
                else {
                    return Operand::Const(Const::Bool(false), Ty::Bool);
                };
                let target = self.view_target(&r, rty, sty);
                let table = self.proxy_table();
                let desc = Operand::Copy(proj(&target, Proj::Field(1)));
                self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, desc, table))
            }
            _ if symbol => self.record_view_symbol(i, &r, rty, args, ty),
            // The source of a record `recordViewIs` found to be a view.
            Intrinsic::RecordViewGet
            | Intrinsic::RecordViewHas
            | Intrinsic::RecordViewIn
            | Intrinsic::RecordViewSet
            | Intrinsic::RecordViewDelete => {
                let word = Operand::Copy(self.field_place(&r, rty, VIEW_FIELD));
                let srcop = self.rvalue_temp(Ty::Ptr, Rvalue::Cast(word, Ty::Ptr));
                let src = ty::RecordViewSource::arg(srcop.clone());
                let kp = self.view_key_place(&args[1]);
                match i {
                    Intrinsic::RecordViewGet => {
                        let any = self.cx.any_ty();
                        let at = self.cx.ty(any);
                        let got = Place::local(self.temp(at));
                        // The source's own read first (`AnyGet`: a field, a getter), else std's.
                        let join = self.new_block();
                        let slow = self.view_get_own(&srcop, &kp, &got, join);
                        self.switch_to(slow);
                        let key = ty::Str::arg(self.addr(kp));
                        hooks::record_view_get_one(self, src, key).emit_end_to(self, got.clone());
                        self.goto(join);
                        self.switch_to(join);
                        self.view_value(got, ty)
                    }
                    Intrinsic::RecordViewHas => {
                        let out = Place::local(self.temp(Ty::Bool));
                        // `enumerable`: a proxy source's descriptor (record_view_own.rs).
                        let join = self.new_block();
                        if literal_true(args.get(2)) {
                            let addr = self.addr(kp.clone());
                            let k = ProxyKey::Str(self.copy_to_temp(addr, Ty::Ptr));
                            self.view_enumerable(&r, rty, k, &out, join);
                        }
                        let key = ty::Str::arg(self.addr(kp));
                        hooks::record_view_has_one(self, src, key).emit_end_to(self, out.clone());
                        self.goto(join);
                        self.switch_to(join);
                        Operand::Copy(out)
                    }
                    Intrinsic::RecordViewIn => {
                        let out = Place::local(self.temp(Ty::Bool));
                        let key = ty::Str::arg(self.addr(kp));
                        hooks::record_view_in_one(self, src, key).emit_end_to(self, out.clone());
                        Operand::Copy(out)
                    }
                    Intrinsic::RecordViewSet => {
                        let v = self.view_boxed(&args[2]);
                        // The source's own write first: a field taking the value as it is.
                        let join = self.new_block();
                        let (slow, st) = self.view_try_own(&srcop, &kp, v.clone(), join);
                        // The rest, out of line (`view_set_slow_body`).
                        self.switch_to(slow);
                        if let Some(st) = &st {
                            self.view_frozen_field(st, &kp, &v);
                        }
                        let status = match st {
                            Some(st) => self.rvalue_temp(Ty::I32, Rvalue::Cast(st, Ty::I32)),
                            None => cint(-1, Ty::I32),
                        };
                        let f = self.cx.func(Work::Glue(Glue::ViewSetSlow, rty));
                        let key = self.addr(kp.clone());
                        let args = vec![Operand::Copy(r.clone()), srcop.clone(), key, v, status];
                        self.call(Callee::Func(f), args, None, false);
                        self.goto(join);
                        self.switch_to(join);
                        unit()
                    }
                    // The hook keeps the key: a new reference to it. A field of a fixed shape
                    // stops the program there (std's `TypeError`, #4472).
                    _ => {
                        let key = ty::Str::shared(kp);
                        hooks::record_view_delete_one(self, src, key).emit_std(self);
                        unit()
                    }
                }
            }
            Intrinsic::RecordViewKeys => {
                let st = self.sub(ty);
                let vt = self.cx.ty(st);
                let out = Place::local(self.temp(vt));
                // `own`: a proxy source's `ownKeys` trap, property keys (record_view_own.rs).
                let (join, own) = (self.new_block(), literal_true(args.get(1)));
                if own {
                    self.view_own_keys(&r, rty, &out, join);
                }
                let src = self.view_source_arg(&r, rty);
                match own {
                    true => hooks::record_view_key_list(self, src).emit_end_to(self, out.clone()),
                    false => hooks::record_view_keys(self, src).emit_end_to(self, out.clone()),
                }
                self.goto(join);
                self.switch_to(join);
                // An owned value, which its user takes or the scope drops.
                self.own_place(out.clone(), st);
                Operand::Copy(out)
            }
            _ => {
                self.when_view(&r, rty, |lw, s, mirror| lw.view_resync(s, mirror, rty));
                unit()
            }
        }
    }

    /// The source of the view of type `rty` at `r`, as a hook's argument.
    fn view_source_arg(&mut self, r: &Place, rty: TyId) -> hooks::Arg<ty::RecordViewSource> {
        let word = Operand::Copy(self.field_place(r, rty, VIEW_FIELD));
        ty::RecordViewSource::arg(self.rvalue_temp(Ty::Ptr, Rvalue::Cast(word, Ty::Ptr)))
    }

    /// The source of the view of type `rty` at `r`, as an `any`.
    pub(super) fn view_target(&mut self, r: &Place, rty: TyId, sty: TyId) -> Place {
        let word = Operand::Copy(self.field_place(r, rty, VIEW_FIELD));
        let src = self.rvalue_temp(Ty::Ptr, Rvalue::Cast(word, Ty::Ptr));
        let sp = self.record_place(src);
        self.field_place(&sp, sty, 0)
    }

    /// `recordViewGet`, `Has`, `Set` or `Delete` (`i`) under a symbol key, of the view of type
    /// `rty` at `r` whose source is a proxy (`recordViewProxy`): its traps'.
    fn record_view_symbol(
        &mut self,
        i: Intrinsic,
        r: &Place,
        rty: TyId,
        args: &[hir::Expr],
        ty: TyId,
    ) -> Operand {
        let (Some(sty), Some(_)) = (self.cx.view_source_ty(), self.cx.boxing.proxy_class) else {
            // Behind a `recordViewProxy` that is `false`.
            let st = self.sub(ty);
            let vt = self.cx.ty(st);
            return self.zero_value(vt);
        };
        let key = self.expr(&args[1]);
        let kt = self.sub(args[1].ty);
        let kt = self.cx.ty(kt);
        let key = ProxyKey::Sym(self.copy_to_temp(key, kt));
        if matches!(i, Intrinsic::RecordViewHas) && literal_true(args.get(2)) {
            // `enumerable`: the descriptor trap's answer (record_view_own.rs).
            let (out, join) = (Place::local(self.temp(Ty::Bool)), self.new_block());
            self.view_enumerable(r, rty, key, &out, join);
            let no = Operand::Const(Const::Bool(false), Ty::Bool);
            self.assign(out.clone(), Rvalue::Use(no));
            self.goto(join);
            self.switch_to(join);
            return Operand::Copy(out);
        }
        let key = self.proxy_key(key);
        let any = self.cx.any_ty();
        let target = self.view_target(r, rty, sty);
        let data = self.copy_to_temp(Operand::Copy(proj(&target, Proj::Field(0))), Ty::Ptr);
        let pty = self.cx.proxy_class_ty();
        let mut argv = vec![(key, any)];
        let name = match i {
            Intrinsic::RecordViewGet => velt_common::std_key!(proxy_get),
            Intrinsic::RecordViewSet => {
                let v = self.view_boxed(&args[2]);
                let vp = self.operand_place(v, Ty::Ptr);
                let at = self.cx.ty(any);
                argv.push((proj(&vp, Proj::Deref(at)), any));
                velt_common::std_key!(proxy_set)
            }
            Intrinsic::RecordViewDelete => velt_common::std_key!(proxy_delete_property),
            _ => velt_common::std_key!(proxy_has),
        };
        if matches!(i, Intrinsic::RecordViewGet | Intrinsic::RecordViewSet) {
            let receiver = self.proxy_receiver(data, pty);
            argv.push((receiver, any));
        }
        let at = self.cx.ty(any);
        let got = Place::local(self.temp(at));
        if !self.proxy_invoke(name, data, pty, argv, &got) {
            super::ice("the `Proxy` class without the method of a symbol key");
        }
        match i {
            Intrinsic::RecordViewGet => self.view_value(got, ty),
            Intrinsic::RecordViewHas => {
                let b = self.cx.intern(TyKind::Bool);
                self.any_unbox(&got, any, b)
            }
            _ => {
                let b = self.cx.intern(TyKind::Bool);
                let ok = self.any_unbox(&got, any, b);
                let (good, bad) = (self.new_block(), self.new_block());
                self.branch(ok, good, bad);
                self.switch_to(bad);
                let trap = match i {
                    Intrinsic::RecordViewSet => "set",
                    _ => "deleteProperty",
                };
                self.panic_msg(&format!(
                    "TypeError: '{trap}' on proxy: trap returned falsish for property 'Symbol()'"
                ));
                self.terminate(crate::vir::Terminator::Unreachable);
                self.switch_to(good);
                unit()
            }
        }
    }

    /// The `any` at `got` (owned) a view's source gave, as the `V | undefined` of type `ty`
    /// (unsubstituted) a read is, registered as a call's result is (else it leaked, #5303).
    fn view_value(&mut self, got: Place, ty: TyId) -> Operand {
        // At `V = any`, an option holding the `any` (one holding `undefined` reads as it too).
        let st = self.sub(ty);
        let any = self.cx.any_ty();
        if st == any {
            return self.own_value(Operand::Copy(got), any);
        }
        if !matches!(self.cx.kind(st), TyKind::Option(v, _) if v == any) {
            let v = self.any_unbox(&got, any, st);
            return self.own_value(v, st);
        }
        let some = Operand::Const(Const::Bool(true), Ty::Bool);
        self.build_agg(st, vec![some, Operand::Copy(got)])
    }

    /// The address of the value `v` (moved), as an `any`.
    fn view_boxed(&mut self, v: &hir::Expr) -> Operand {
        let vty = self.sub(v.ty);
        let vt = self.cx.ty(vty);
        let v = self.expr(v);
        let mut vp = self.record_place_agg(v, vt);
        let any = self.cx.any_ty();
        if vty != any {
            let at = self.cx.ty(any);
            let boxed = Place::local(self.temp(at));
            self.any_box_into(Operand::Copy(vp), vty, &boxed);
            vp = boxed;
        }
        self.addr(vp)
    }

    /// A view's write the source refused as a field of a frozen object (`ST_FROZEN_FIELD`,
    /// #2623): the `any` at `v` dropped, Node's `TypeError` thrown here (frozen_mark.rs
    /// `frozen_key_fault`). Goes on in the block of any other status.
    fn view_frozen_field(&mut self, st: &Operand, kp: &Place, v: &Operand) {
        if self.cx.hir.freezable.is_empty() {
            return;
        }
        let frozen = Rvalue::Binary(BinOp::Eq, st.clone(), cint(ST_FROZEN_FIELD, Ty::U8));
        let frozen = self.rvalue_temp(Ty::Bool, frozen);
        let (fz, rest) = (self.new_block(), self.new_block());
        self.branch(frozen, fz, rest);
        self.switch_to(fz);
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let vp = proj(&self.operand_place(v.clone(), Ty::Ptr), Proj::Deref(avt));
        self.drop_glue(vp, any);
        let key = self.addr(kp.clone());
        self.frozen_key_fault(&key);
        self.switch_to(rest);
    }

    /// The source's own write (`Glue::AnyTrySet`, any_try_set.rs) of the `any` at address `v`
    /// under the key at `kp`, through the view whose source is `src`: on to `done` where it took
    /// the value; else the block returned, where `*v` is still the caller's, with the status.
    fn view_try_own(
        &mut self,
        src: &Operand,
        kp: &Place,
        v: Operand,
        done: BlockId,
    ) -> (BlockId, Option<Operand>) {
        let slow = self.new_block();
        let Some(sty) = self.cx.view_source_ty() else {
            self.goto(slow);
            return (slow, None);
        };
        self.cx.note_any_try_set();
        let sp = self.record_place(src.clone());
        let target = self.field_place(&sp, sty, 0);
        let data = Operand::Copy(proj(&target, Proj::Field(0)));
        let desc = Operand::Copy(proj(&target, Proj::Field(1)));
        let key = self.addr(kp.clone());
        let args = vec![data, key, v];
        let st = self.any_slot(desc, SLOT_TRY_SET, args, vec![Ty::Ptr; 3]);
        let ok = Rvalue::Binary(BinOp::Eq, st.clone(), cint(ST_OK, Ty::U8));
        let ok = self.rvalue_temp(Ty::Bool, ok);
        self.branch(ok, done, slow);
        (slow, Some(st))
    }

    /// `Glue::ViewSetSlow` for the view type `ty`: std's write (`recordViewTrySetOne`) of the
    /// `any` at `v` under the key at `key` to the record `r` whose source is `src`, told what the
    /// source's own write answered (`status`); where std says the source's member can't take it, the
    /// view becomes the copy that took it (a key it has no room for stops the program in std).
    pub(super) fn view_set_slow_body(&mut self, args: &[crate::vir::Local], ty: TyId) {
        let &[r, src, key, v, status] = args else {
            super::ice("the slow path of a view write with the wrong parameters")
        };
        self.push_scope(super::ScopeKind::Block);
        let rp = Place::local(r);
        let str_ = self.cx.str_ty();
        let kp = self.deref_param(key, str_);
        let srcop = Operand::Copy(Place::local(src));
        let (vop, st) = (
            Operand::Copy(Place::local(v)),
            Operand::Copy(Place::local(status)),
        );
        let res = self.view_try_set(&rp, ty, &srcop, &kp, vop, st);
        let (copy, done) = (self.new_block(), self.new_block());
        let failed = self.view_result_is(&res, 0);
        self.branch(failed, copy, done);
        self.switch_to(copy);
        self.record_view_unview(&rp, ty, false);
        self.goto(done);
        self.switch_to(done);
        self.scopes.pop();
        self.terminate(crate::vir::Terminator::Return(unit()));
    }

    /// The source's own read (`AnyGet`, slot 5) of the key at `kp` through the view whose source
    /// is `src`, into the `any` at `got`: on to `done` where it answered; else the block returned.
    fn view_get_own(&mut self, src: &Operand, kp: &Place, got: &Place, done: BlockId) -> BlockId {
        let slow = self.new_block();
        let Some(sty) = self.cx.view_source_ty() else {
            self.goto(slow);
            return slow;
        };
        let sp = self.record_place(src.clone());
        let target = self.field_place(&sp, sty, 0);
        let data = Operand::Copy(proj(&target, Proj::Field(0)));
        let desc = Operand::Copy(proj(&target, Proj::Field(1)));
        let key = self.addr(kp.clone());
        let out = self.addr(got.clone());
        let st = self.any_slot(desc, SLOT_GET, vec![data, key, out], vec![Ty::Ptr; 3]);
        let ok = Rvalue::Binary(BinOp::Eq, st, cint(ST_OK, Ty::U8));
        let ok = self.rvalue_temp(Ty::Bool, ok);
        self.branch(ok, done, slow);
        slow
    }

    /// `recordViewTrySetOne` of the value at `v` under the key at `kp` through the view of type
    /// `rty` at `r` whose source is `src` (`status`: what the source's own write answered, or -1
    /// where it wasn't tried): its result, at a place.
    fn view_try_set(
        &mut self,
        r: &Place,
        rty: TyId,
        src: &Operand,
        kp: &Place,
        v: Operand,
        status: Operand,
    ) -> Place {
        let key = ty::Str::arg(self.addr(kp.clone()));
        let s = ty::RecordViewSource::arg(src.clone());
        let mirror = ty::Map::arg(Operand::Copy(self.field_place(r, rty, 0)));
        let out = Place::local(self.temp(Ty::I32));
        let status = ty::I32::arg(status);
        let vt = self
            .cx
            .view_record_value(rty)
            .unwrap_or_else(|| self.cx.any_ty());
        hooks::record_view_try_set_one(self, [vt], s, mirror, key, ty::Any::moved(v), status)
            .emit_end_to(self, out.clone());
        out
    }

    /// Whether the result of `view_try_set` at `res` is `n`.
    fn view_result_is(&mut self, res: &Place, n: i128) -> Operand {
        let got = Operand::Copy(res.clone());
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, got, cint(n, Ty::I32)))
    }

    /// The key operand of a keyed `recordView*` intrinsic, at a place.
    fn view_key_place(&mut self, k: &hir::Expr) -> Place {
        let kt = self.sub(k.ty);
        let vt = self.cx.ty(kt);
        let k = self.expr(k);
        self.record_place_agg(k, vt)
    }

    /// An aggregate operand `op` of VIR type `vt` at a place (to pass its address).
    fn record_place_agg(&mut self, op: Operand, vt: Ty) -> Place {
        match op {
            Operand::Copy(p) => p,
            op => {
                let t = self.temp(vt);
                self.assign(Place::local(t), Rvalue::Use(op));
                Place::local(t)
            }
        }
    }

    /// Before glue reads the entries (field 0) of the record of type `ty` at `r` directly: a
    /// view's mirror rebuilt from its source. Nothing in a type that is no view type.
    pub(super) fn record_view_sync_glue(&mut self, r: &Place, ty: TyId) {
        // A shaped record first becomes a plain one (record_shaped.rs).
        self.record_unshape(r, ty);
        if !self.cx.record_view(ty) {
            return;
        }
        self.when_view(r, ty, |lw, src, mirror| lw.view_resync(src, mirror, ty));
    }

    /// The mirror (field 0, at `mirror`) of the view of type `ty` whose source is `src` replaced by
    /// a new one built from the source (`recordViewSyncAll`), the old one dropped.
    pub(super) fn view_resync(&mut self, src: Operand, mirror: Place, ty: TyId) {
        let map_ty = self.cx.adt_field_tys(ty)[0];
        let fresh = Place::local(self.temp(Ty::Ptr));
        let vt = self
            .cx
            .view_record_value(ty)
            .unwrap_or_else(|| self.cx.any_ty());
        hooks::record_view_sync_all(self, [vt], ty::RecordViewSource::arg(src))
            .emit_end_to(self, fresh.clone());
        self.drop_glue(mirror.clone(), map_ty);
        self.assign(mirror, Rvalue::Use(Operand::Copy(fresh)));
    }

    /// The key of the view of the source the `any` at `p` holds in std's table of views:
    /// the object's address with bit 0 set, or for a function its identity (fn_wrappers.rs
    /// `fn_root`, any_fn_props.rs): the environment of the function its wrappers lead to, given
    /// one when it has none (a declared function's value gets the runtime's identity for its
    /// code). Each boxing of a function into `any` has its own data pointer, so that pointer
    /// would make a view per conversion (#3507).
    pub(super) fn record_view_key(&mut self, p: &Place) -> Operand {
        let data = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(proj(p, Proj::Field(0)))));
        let out = Place::local(self.temp(Ty::Ptr));
        let key = self.proxy_tag(data.clone());
        self.assign(out.clone(), Rvalue::Use(key));
        // A function value (`{code, env}`), as its table says (`FN_VALUE_ID`, which a program
        // with record views gives every function type's table); a class instance that is a
        // function (a function expression with `this`, an array method's value) is keyed by its
        // address, as any other object.
        let is_fn = self.any_is_fn_value(Operand::Copy(proj(p, Proj::Field(1))));
        let (yes, join) = (self.new_block(), self.new_block());
        self.branch(is_fn, yes, join);
        self.switch_to(yes);
        let ca = self.cx.closure_agg();
        let fp = self.operand_place(data, Ty::Ptr);
        let root = self.fn_root(&proj(&fp, Proj::Deref(Ty::Agg(ca))));
        self.fn_identity_into(&root);
        let env = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Use(Operand::Copy(proj(&root, Proj::Field(1)))),
        );
        // A function with no identity (a generic closure without captures has no code and no
        // environment) keeps the address key.
        let has = self.non_null(env.clone());
        let named = self.new_block();
        self.branch(has, named, join);
        self.switch_to(named);
        let key = self.proxy_tag(env);
        self.assign(out.clone(), Rvalue::Use(key));
        self.goto(join);
        self.switch_to(join);
        Operand::Copy(out)
    }

    /// In `AnyTo` the view type `ty` of the `any` at `p` (owned) holding an object: the object's
    /// live view (a new reference; the `any` is released), or a new one, which becomes its live
    /// view, moved into `out`, and on to `done`.
    pub(super) fn record_view_make(&mut self, p: &Place, ty: TyId, out: &Place, done: BlockId) {
        let key = self.record_view_key(p);
        let tyn = self.record_view_tyn(ty);
        let live = Place::local(self.temp(Ty::Ptr));
        self.array_view_get(Construct::View, key.clone(), tyn.clone(), live.clone());
        let has = self.non_null(Operand::Copy(live.clone()));
        let (hit, miss) = (self.new_block(), self.new_block());
        self.branch(has, hit, miss);
        self.switch_to(hit);
        let kept = self.share_value(Operand::Copy(live), ty);
        let any = self.cx.any_ty();
        self.drop_glue(p.clone(), any);
        self.assign(out.clone(), Rvalue::Use(kept));
        let made = self.new_block();
        self.goto(made);
        self.switch_to(miss);
        let arg = self.addr(p.clone());
        let src = Place::local(self.temp(Ty::Ptr));
        hooks::record_view_new(self, ty::Any::moved(arg)).emit_end_to(self, src.clone());
        let r = Place::local(self.temp(Ty::Ptr));
        let vt = self
            .cx
            .view_record_value(ty)
            .unwrap_or_else(|| self.cx.any_ty());
        hooks::record_view_make(
            self,
            [vt],
            ty::RecordViewSource::arg(Operand::Copy(src.clone())),
        )
        .emit_end_to(self, r.clone());
        // The view keeps the source: its reference moves into field 4.
        let word = self.rvalue_temp(Ty::U64, Rvalue::Cast(Operand::Copy(src), Ty::U64));
        let slot = self.field_place(&r, ty, VIEW_FIELD);
        self.assign(slot, Rvalue::Use(word));
        self.array_view_put(Construct::View, key, tyn, Operand::Copy(r.clone()));
        self.assign(out.clone(), Rvalue::Use(Operand::Copy(r)));
        self.goto(made);
        self.switch_to(made);
        if self.cast_error_caught() && self.cx.view_record_value(ty).is_some() {
            self.record_view_checked(out, p, ty);
        }
        self.goto(done);
    }

    /// After the typed view at `view` (of the view type `ty`, which took the `any` at `p`) is made
    /// by a conversion whose `TypeError` a `catch` takes (`cast_error_caught`): the source's values
    /// converted once (`recordViewCheck`), and the first that is not a value its conversion's
    /// `TypeError` (#5294), where a read's came from std's view code, past that `catch`.
    fn record_view_checked(&mut self, view: &Place, p: &Place, ty: TyId) {
        let Some(vt) = self.cx.view_record_value(ty) else {
            return;
        };
        let word = Operand::Copy(self.field_place(view, ty, VIEW_FIELD));
        let src = self.rvalue_temp(Ty::Ptr, Rvalue::Cast(word, Ty::Ptr));
        let msg = hooks::record_view_check(self, [vt], ty::RecordViewSource::arg(src))
            .emit(self)
            .place();
        let tag = self.any_tag_of(Operand::Copy(proj(&msg, Proj::Field(1))));
        let undef = cint(super::any::TAG_UNDEFINED as i128, Ty::U64);
        let ok = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, undef));
        let (fine, failed) = (self.new_block(), self.new_block());
        self.branch(ok, fine, failed);
        self.switch_to(failed);
        // The view holds the `any` it took (or it was released for a live view): it goes with
        // the view, not as the conversion's.
        let held = (self.cast_fail.drop).take_if(|(q, _)| q == p);
        self.drop_glue(view.clone(), ty);
        self.cast_failed_with(msg.clone());
        self.cast_fail.drop = held.or(self.cast_fail.drop.take());
        self.switch_to(fine);
        // An `undefined` given back as `any` may still hold a block of its own.
        let any = self.cx.any_ty();
        self.drop_glue(msg, any);
    }

    /// The number std's table keys the live views of the view type `ty` by. An object has a live
    /// view per record type (a `Record<string, number>` and a `Record<string, any>` of one
    /// object are two records, laid out each as its type), kept with the array views' (module
    /// docs "Identity").
    pub(super) fn record_view_tyn(&mut self, ty: TyId) -> Operand {
        let t = self.cx.ph_rep(ty);
        self.cx.view_key(t)
    }

    /// `ToDyn` of a record of the view type `t` (`data`, owned, with the descriptor `table`): a
    /// view is its source in an `any`, as in Node, where the view is the object itself. So `===`,
    /// `Object.is`, `Map`/`Set` keys and their hashes see the source (#3507), and converting the
    /// `any` back gives the same live view (`record_view_make`). The view's reference is
    /// released. A plain record is itself, and so is what `proxy_any_parts` made of a `Proxy` a
    /// variable of type `t` holds: only parts whose descriptor is still the record's own (`own`)
    /// are read as a record.
    pub(super) fn record_view_any_parts(
        &mut self,
        data: Operand,
        table: Operand,
        own: Operand,
        t: TyId,
    ) -> (Operand, Operand) {
        let Some(sty) = self.cx.view_source_ty() else {
            return (data, table);
        };
        let r = Place::local(self.copy_to_temp(data, Ty::Ptr));
        let (d, tb) = (self.temp(Ty::Ptr), self.temp(Ty::Ptr));
        self.assign(Place::local(d), Rvalue::Use(Operand::Copy(r.clone())));
        self.assign(Place::local(tb), Rvalue::Use(table));
        let mine = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Eq, Operand::Copy(Place::local(tb)), own),
        );
        let (record, join) = (self.new_block(), self.new_block());
        self.branch(mine, record, join);
        self.switch_to(record);
        let word = self.view_word(&r, t);
        let is = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Ne, word.clone(), cint(0, Ty::U64)),
        );
        let yes = self.new_block();
        self.branch(is, yes, join);
        self.switch_to(yes);
        let src = self.rvalue_temp(Ty::Ptr, Rvalue::Cast(word, Ty::Ptr));
        let sp = self.record_place(src);
        let target = self.field_place(&sp, sty, 0);
        let any = self.cx.any_ty();
        let shared = self.share_value(Operand::Copy(target), any);
        let avt = self.cx.ty(any);
        let held = Place::local(self.copy_to_temp(shared, avt));
        self.assign(
            Place::local(d),
            Rvalue::Use(Operand::Copy(proj(&held, Proj::Field(0)))),
        );
        self.assign(
            Place::local(tb),
            Rvalue::Use(Operand::Copy(proj(&held, Proj::Field(1)))),
        );
        self.drop_glue(r, t);
        self.goto(join);
        self.switch_to(join);
        (
            Operand::Copy(Place::local(d)),
            Operand::Copy(Place::local(tb)),
        )
    }
}
