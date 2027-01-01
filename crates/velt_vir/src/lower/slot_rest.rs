//! What the slots of an `any`'s table do with a key that names none of its type's members: a
//! property `defineProperty` added to the object (any_added_props.rs), what every object has from
//! `Object.prototype`, or none. That is the same for every type, so one function a slot does it
//! (`Glue::AnyGetRest`, `AnySetRest`, `AnyCallRest` and `AnyHasRest`, each made once, for the type `any`), which
//! the slot's own function of a type ends with. `AnyHas` has one more for arrays and tuples, made for
//! the type `any[]`, with what every array has from `Array.prototype`.

use velt_sema::hir::{Nothing, TyId, TyKind};

use super::any_glue::OBJECT_PROTO;
use super::any_has::{HAS_NO, HAS_YES};
use super::any_has_builtin::ARRAY_PROTO;
use super::any_member::{ST_NOT_FN, ST_OK, ST_UNSUPPORTED};
use super::any_set::ST_MISSING;
use super::glue::{Glue, VtableKey};
use super::FnLower;
use crate::vir::{Const, Local, Operand, Place, Terminator, Ty};

fn arg(l: Local) -> Operand {
    Operand::Copy(Place::local(l))
}

impl FnLower<'_, '_> {
    /// Ends the block with what `g` answers for `args`.
    fn rest(&mut self, g: Glue, args: Vec<Operand>) {
        let any = self.cx.any_ty();
        let st = self.call_glue(g, any, args);
        self.terminate(Terminator::Return(st));
    }

    /// The end of an `AnyGet` slot: `out` is where the value goes.
    pub(super) fn get_rest(&mut self, data: Local, key: Local, out: Local) {
        self.rest(Glue::AnyGetRest, vec![arg(data), arg(key), arg(out)]);
    }

    /// The end of the `AnyHas` slot of an object type.
    pub(super) fn has_rest(&mut self, data: Local, key: Local) {
        self.rest(Glue::AnyHasRest, vec![arg(data), arg(key)]);
    }

    /// The end of the `AnyHas` slot of an array or tuple type.
    pub(super) fn has_rest_of_array(&mut self, data: Local, key: Local) {
        let any = self.cx.any_ty();
        let array = self.cx.intern(TyKind::Array(any));
        let st = self.call_glue(Glue::AnyHasRest, array, vec![arg(data), arg(key)]);
        self.terminate(Terminator::Return(st));
    }

    /// The bodies of the two, for `any` and for `any[]`.
    pub(super) fn has_rest_body(&mut self, data: Local, key: Local, ty: TyId) {
        if matches!(self.cx.kind(ty), TyKind::Array(_)) {
            self.has_known(key, ARRAY_PROTO);
        } else if self.added_props() {
            // A property `defineProperty` added (any_added_props.rs).
            self.added_has(data, key, HAS_YES);
        }
        self.has_known(key, &OBJECT_PROTO);
        self.ret_status(HAS_NO);
    }

    /// The end of the `AnySet` slot of `ty`: `*v` is taken.
    pub(super) fn set_rest(&mut self, data: Local, key: Local, v: Local, ty: TyId) {
        // The end of the message for a property that is not writable, with the object's name.
        let after = match self.added_props() {
            true => {
                let after = self.read_only_end(ty);
                let after = self.cx.static_str_object(&after);
                Operand::Const(Const::Static(after), Ty::Ptr)
            }
            false => super::cint(0, Ty::Ptr),
        };
        let args = vec![arg(data), arg(key), arg(v), after];
        self.rest(Glue::AnySetRest, args);
    }

    /// The descriptor of an `any` that holds an object of type `ty`.
    pub(super) fn type_desc(&mut self, ty: TyId) -> Operand {
        let imp = self.cx.hir.any_impl().unwrap_or(0);
        self.vtable_addr(VtableKey::Impl(imp, ty))
    }

    /// The end of the `AnyCall` slot of `ty`: the arguments are taken.
    pub(super) fn call_rest(
        &mut self,
        (data, key): (Local, Local),
        (argv, argc, out): (Local, Local, Local),
        ty: TyId,
    ) {
        let desc = self.type_desc(ty);
        let args = vec![arg(data), desc, arg(key), arg(argv), arg(argc), arg(out)];
        self.rest(Glue::AnyCallRest, args);
    }

    /// The bodies of the three.
    pub(super) fn rest_body(&mut self, g: Glue, args: &[Local]) {
        match (g, args) {
            (Glue::AnyGetRest, &[data, key, out]) => {
                let outp = self.any_out(out);
                if self.added_props() {
                    self.added_get(data, key, &outp);
                }
                let next = self.on_keys(key, OBJECT_PROTO);
                self.ret_status(ST_UNSUPPORTED);
                self.switch_to(next);
                self.any_nothing_into(Nothing::Undefined, &outp);
                self.ret_status(ST_OK);
            }
            (Glue::AnySetRest, &[data, key, v, after]) => {
                if self.added_props() {
                    self.added_set((data, key, v), arg(after));
                }
                self.any_set_proto(key, v);
                let proto = OBJECT_PROTO.into_iter().filter(|n| *n != "__proto__");
                let next = self.on_keys(key, proto);
                self.any_set_refuse(v, ST_UNSUPPORTED);
                self.switch_to(next);
                self.any_set_refuse(v, ST_MISSING);
            }
            (Glue::AnyCallRest, &[data, desc, key, argv, argc, out]) => {
                self.added_call((data, arg(desc)), (key, argv, argc, out));
                // Those answered for the type are done in its own slot (any_object_proto.rs).
                let answered = self.record_protos();
                let mut called = OBJECT_PROTO.to_vec();
                called.retain(|n| self.cx.any_called(n) && !answered.contains(n));
                if !called.is_empty() {
                    let next = self.on_keys(key, called);
                    self.any_drop_args(argv, 0, argc);
                    self.ret_status(ST_UNSUPPORTED);
                    self.switch_to(next);
                }
                self.any_drop_args(argv, 0, argc);
                self.ret_status(ST_NOT_FN);
            }
            _ => super::ice("the rest of another slot"),
        }
    }
}
