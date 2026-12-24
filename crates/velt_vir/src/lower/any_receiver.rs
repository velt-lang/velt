//! The accessors of an object as functions that take their `this` first (#1732, #823): what
//! `Reflect.get(o, k, receiver)` and `Reflect.set` (std/lang/proxy/receiver.velt) call to run a
//! getter or setter of `o` on another object. The `AnyGet` slot (any_glue.rs) gives them under a
//! key that no property has, [`GET`] or [`SET`] and the property's name, in a program that asks
//! (std's note [`ASKS`]); `undefined` where the property is none of that kind:
//!
//! - of a class instance, the accessor's method: its `this` must be an instance of the class that
//!   declares it, or a proxy of one (the class is then proxiable, proxy_typed.rs);
//! - of an object literal, the function sema stores for another `this` (velt_sema
//!   `literal_receiver.rs`), which takes any object, or where it has none the literal's own (one that
//!   doesn't use `this` drops the argument).
//!
//! The call is one of a function held as `any`, so another `this` is the `TypeError` of that
//! argument, and what the accessor throws goes where the call's errors go.

use velt_sema::hir::{DefId, DynMemberKind, Nothing, TyId, TyKind};

use super::any_member::ST_OK;
use super::{cfunc, cint, FnLower, ThunkKind, Work};
use crate::vir::{self, Operand, Place, Rvalue, Ty};

/// std's note that it asks for the functions.
const ASKS: &str = "receiver";
/// What the keys start with (std/lang/proxy/receiver.velt has them too).
const GET: &str = "\u{FFFF}get ";
const SET: &str = "\u{FFFF}set ";
/// The key that is there where the type has any such function.
const ANY_OF_THEM: &str = "\u{FFFF}accessors";

impl FnLower<'_, '_> {
    /// In the `AnyGet` slot of the object type `ty` (its value at `data`): the keys of its
    /// accessors' functions (module docs). On in the block for any other key.
    pub(super) fn accessor_keys(
        &mut self,
        (data, key): (vir::Local, vir::Local),
        out: &Place,
        (ty, d): (TyId, DefId),
    ) {
        if !self.cx.std_used(ASKS) {
            return;
        }
        let mut found = false;
        for m in self.dyn_members_of(d) {
            // A built-in's getter (`Map.size`) runs on the object that has it.
            let std = match self.cx.kind(m.owner) {
                TyKind::Adt(o, _) => self.std_class(o),
                _ => false,
            };
            if std {
                continue;
            }
            let (start, hidden, held) = match m.kind {
                DynMemberKind::Getter => (GET, "#get ", m.name.clone()),
                DynMemberKind::Setter => (SET, "#set ", format!("set {}", m.name)),
                _ => continue,
            };
            let hidden = format!("{hidden}{}", m.name);
            let fields = &self.cx.adt_def(d).fields;
            let field = |n: &str| fields.iter().position(|f| f.name == n);
            let at = field(&hidden).or_else(|| field(&held));
            let Some(i) = at else {
                if let Some(r) = self.ready_with(ty, &m, true) {
                    found = true;
                    let next = self.on_key(key, &format!("{start}{}", m.name));
                    if self.accessor_method_into((r.def, &r.targs), out) {
                        self.ret_status(ST_OK);
                    } else {
                        self.ret_status(super::any_member::ST_UNSUPPORTED);
                    }
                    self.switch_to(next);
                }
                continue;
            };
            let fty = self.cx.member_ty(ty, i as u32);
            found = true;
            let next = self.on_key(key, &format!("{start}{}", m.name));
            let vp = self.any_value_place(data, ty);
            let fp = self.field_place(&vp, ty, i as u32);
            let f = self.share_value(Operand::Copy(fp), fty);
            self.any_box_into(f, fty, out);
            self.ret_status(ST_OK);
            self.switch_to(next);
        }
        if found {
            let next = self.on_key(key, ANY_OF_THEM);
            self.any_nothing_into(Nothing::Null, out);
            self.ret_status(ST_OK);
            self.switch_to(next);
        }
    }

    /// The accessor `def<targs>` of a class as a function value, `this` its first parameter, into
    /// `out`. `false`: it can't be one.
    fn accessor_method_into(&mut self, (def, targs): (DefId, &[TyId]), out: &Place) -> bool {
        let f = self.cx.fn_def(def);
        let params: Vec<TyId> = f.params.iter().map(|p| p.ty).collect();
        let this = params.first().map(|&t| self.cx.subst(t, targs));
        let Some(this) = this.filter(|&t| self.cx.is_class(t)) else {
            return false;
        };
        // A proxy may be its `this`.
        self.cx.facts.proxy_targets.insert(this);
        let throws = match self.cx.fn_throws(f, targs) {
            Some(e) => e,
            None => self.cx.intern(TyKind::Never),
        };
        let (ret, _) = self.cx.call_sig(f);
        let ret = self.cx.subst(ret, targs);
        let params = params.into_iter().map(|t| self.cx.subst(t, targs));
        let params = params.collect();
        let fty = self.cx.intern(TyKind::FnPtr {
            params,
            ret,
            throws,
            rest: false,
        });
        let thunk = Work::Thunk(ThunkKind::Env(None), def, targs.to_vec());
        let code = cfunc(self.cx.func(thunk));
        let ca = self.cx.closure_agg();
        let v = Rvalue::Aggregate(ca, vec![code, cint(0, Ty::Ptr)]);
        let v = self.rvalue_temp(Ty::Agg(ca), v);
        self.any_box_into(v, fty, out);
        true
    }
}
