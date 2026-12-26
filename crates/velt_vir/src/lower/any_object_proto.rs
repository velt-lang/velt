//! `o.toString()` and `o.valueOf()` through `any` of an object without its own (#6581):
//! `Object.prototype`'s. The call slot answers them after the object's members, its class's and
//! those `defineProperty` added; so are `o.hasOwnProperty(k)` and `o.propertyIsEnumerable(k)`, by
//! std/lang/hooks/any_own.velt (loaded by `velt_sema` `body/expr/any_object_methods.rs`).

use velt_sema::hir::{TyId, TyKind};

use super::any::TAG_UNDEFINED;
use super::any_member::{ST_OK, ST_UNSUPPORTED};
use super::hook_calls::{self as hooks, ty, HookTy};
use super::{cint, FnLower, ScopeKind};
use crate::vir::{self, BinOp, Operand, Place, Rvalue, Ty, STR_AGG};

/// The methods answered here.
const ANSWERED: [&str; 4] = [
    "toString",
    "valueOf",
    "hasOwnProperty",
    "propertyIsEnumerable",
];

impl FnLower<'_, '_> {
    /// In the call slot of an object of type `ty` called with one of `Object.prototype`'s names:
    /// the answer in `out` and `ST_OK`, the arguments dropped. False (nothing done) for a method
    /// not supported yet.
    pub(super) fn object_proto_call(
        &mut self,
        name: &str,
        (data, argv, argc): (vir::Local, vir::Local, vir::Local),
        out: &Place,
        ty: TyId,
    ) -> bool {
        // The first of these that is live.
        let hook: &[&str] = match name {
            "hasOwnProperty" => &[
                velt_common::std_hook!(any_own_has_proxy),
                velt_common::std_hook!(any_own_has),
                velt_common::std_hook!(any_own_has_named),
            ],
            "propertyIsEnumerable" => &[
                velt_common::std_hook!(any_own_listed_proxy),
                velt_common::std_hook!(any_own_listed),
            ],
            "toString" => &[velt_common::std_hook!(any_tag_text)],
            "valueOf" => {
                self.any_drop_args(argv, 0, argc);
                let vp = self.any_value_place(data, ty);
                let v = self.share_value(Operand::Copy(vp), ty);
                self.any_box_into(v, ty, out);
                self.ret_status(ST_OK);
                return true;
            }
            _ => return false,
        };
        let hook = hook.iter().find_map(|h| self.cx.std_hook_live(h));
        match hook.filter(|_| name != "toString" || self.has_string_tag(ty)) {
            Some(def) => {
                self.push_scope(ScopeKind::Temps);
                let this = self.object_as_any(data, ty);
                self.invoke_builtin(def, &[], this, (argv, argc), out, None);
                self.pop_scope();
                self.ret_status(ST_OK);
                true
            }
            None if name == "toString" => {
                self.any_drop_args(argv, 0, argc);
                let vp = self.any_value_place(data, ty);
                let (_, buf) = self.new_strbuf(0);
                self.push_object_tag(&buf, &vp, ty);
                let text = Place::local(self.temp(Ty::Agg(STR_AGG)));
                let tp = self.addr(text.clone());
                self.strbuf_finish_at(buf, tp);
                let str_ = self.cx.intern(TyKind::Str);
                self.any_box_into(Operand::Copy(text), str_, out);
                self.ret_status(ST_OK);
                true
            }
            None => false,
        }
    }

    /// The address of an `any` that holds the object at `data` of type `ty`, dropped with the scope.
    fn object_as_any(&mut self, data: vir::Local, ty: TyId) -> Operand {
        let any = self.cx.any_ty();
        let avt = self.cx.ty(any);
        let held = Place::local(self.temp(avt));
        let vp = self.any_value_place(data, ty);
        let v = self.share_value(Operand::Copy(vp), ty);
        self.any_box_into(v, ty, &held);
        self.own_place(held.clone(), any);
        self.addr(held)
    }

    /// May the objects of type `ty` have a `[Symbol.toStringTag]`, their own or their class's, or one
    /// written to them later (a record's symbol keys, the keys an object's type lacks)?
    fn has_string_tag(&mut self, ty: TyId) -> bool {
        const TAG: &str = "[Symbol.toStringTag]";
        if self.cx.view_record_value(ty).is_some() || self.cx.extras_slot(ty).is_some() {
            return true;
        }
        let Some((d, _)) = self.plain_adt(ty) else {
            return false;
        };
        self.member_fields(d).iter().any(|f| f == TAG)
            || self.call_members_of(d).iter().any(|m| m.name == TAG)
    }

    /// The names of [`ANSWERED`] the program calls through `any`: a record's own entry of such a name
    /// comes first ([`Self::record_proto_call`]).
    pub(super) fn record_protos(&self) -> Vec<&'static str> {
        (ANSWERED.into_iter())
            .filter(|n| self.cx.any_called(n))
            .collect()
    }

    /// [`Self::object_proto_call`] for a record whose entry of the name called, with the descriptor
    /// `entry`, is `undefined`. A record made by `Object.create(null)` has no such methods.
    pub(super) fn record_proto_call(
        &mut self,
        names: &[&str],
        entry: &Operand,
        (data, key, argv, argc): (vir::Local, vir::Local, vir::Local, vir::Local),
        out: &Place,
        ty: TyId,
    ) {
        if names.is_empty() {
            return;
        }
        let tag = self.any_tag_of(entry.clone());
        let none = Rvalue::Binary(BinOp::Eq, tag, cint(TAG_UNDEFINED as i128, Ty::U64));
        let none = self.rvalue_temp(Ty::Bool, none);
        let (lacks, call) = (self.new_block(), self.new_block());
        self.branch(none, lacks, call);
        self.switch_to(lacks);
        if self.cx.hir.null_proto_records() {
            let record = self.any_value_place(data, ty);
            let bare = self.record_null_proto(&record, ty);
            let inherits = self.new_block();
            self.branch(bare, call, inherits);
            self.switch_to(inherits);
        }
        for name in names {
            let next = self.on_key(key, name);
            if !self.object_proto_call(name, (data, argv, argc), out, ty) {
                self.any_drop_args(argv, 0, argc);
                self.ret_status(ST_UNSUPPORTED);
            }
            self.switch_to(next);
        }
        self.goto(call);
        self.switch_to(call);
    }

    /// In a call of the proxy of type `ty`: `hasOwnProperty` and `propertyIsEnumerable` by its
    /// `getOwnPropertyDescriptor`. Continues in the block for any other key, and for one of these
    /// that its target has a member of its own for.
    pub(super) fn proxy_own_call(
        &mut self,
        (data, key, argv, argc, out): (vir::Local, vir::Local, vir::Local, vir::Local, vir::Local),
        ty: TyId,
    ) {
        let loaded = velt_common::std_hook!(any_own_has_proxy);
        if self.cx.std_hook_live(loaded).is_none() {
            return;
        }
        let out = self.any_out(out);
        for name in ["hasOwnProperty", "propertyIsEnumerable"] {
            if self.cx.any_called(name) {
                let next = self.on_key(key, name);
                self.push_scope(ScopeKind::Temps);
                let this = ty::Any::arg(self.object_as_any(data, ty));
                let asked = ty::Str::arg(Operand::Copy(Place::local(key)));
                let own = hooks::any_own_shadowed(self, this, asked).emit(self).op();
                self.pop_scope();
                let answer = self.new_block();
                self.branch(own, next, answer);
                self.switch_to(answer);
                self.object_proto_call(name, (data, argv, argc), &out, ty);
                self.switch_to(next);
            }
        }
    }

    /// After a call that a proxy of type `ty` without traps passed to its target (`t`, the parts of its
    /// `any`): a `valueOf()` that gave the target itself gives the proxy, its `this` in JavaScript.
    pub(super) fn proxy_value_of(
        &mut self,
        (data, key, out): (vir::Local, vir::Local, vir::Local),
        ty: TyId,
        t: [&Operand; 2],
        st: &Operand,
    ) {
        if !self.cx.any_called("valueOf") {
            return;
        }
        let next = self.on_key(key, "valueOf");
        let any = self.cx.any_ty();
        let ok = Rvalue::Binary(BinOp::Eq, st.clone(), cint(ST_OK, Ty::U8));
        let ok = self.rvalue_temp(Ty::Bool, ok);
        self.goto_unless(ok, next);
        let out = self.any_out(out);
        let (d, desc) = self.any_parts(Operand::Copy(out.clone()), any);
        for (a, b) in [(d, t[0]), (desc, t[1])] {
            let same = Rvalue::Binary(BinOp::Eq, a, b.clone());
            let same = self.rvalue_temp(Ty::Bool, same);
            self.goto_unless(same, next);
        }
        self.drop_glue(out.clone(), any);
        let vp = self.any_value_place(data, ty);
        let v = self.share_value(Operand::Copy(vp), ty);
        self.any_box_into(v, ty, &out);
        self.goto(next);
        self.switch_to(next);
    }

    /// On to the block `other` unless `test`.
    fn goto_unless(&mut self, test: Operand, other: vir::BlockId) {
        let on = self.new_block();
        self.branch(test, on, other);
        self.switch_to(on);
    }
}
