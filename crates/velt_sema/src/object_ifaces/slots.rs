//! The methods of an object type's implementation of an interface (`crate::object_ifaces`) that
//! call the function in one of the object's fields.

use crate::collect::forwarders::{synth_method, Host, Target};
use crate::ctx::Ctx;
use crate::defs::ParamSig;
use crate::hir::{Def, DefId, ExprKind as H, PassMode, StmtKind, TyId, TyKind};

impl Ctx<'_> {
    /// The method in slot `j` of `iface<full>` calling the function in field `i` (of type
    /// `fn_ty`) with the first `takes` arguments.
    pub(crate) fn fn_field_slot(
        &mut self,
        d: DefId,
        self_ty: TyId,
        iface: DefId,
        full: &[TyId],
        (j, i, fn_ty, takes, via_any): (usize, usize, TyId, usize, bool),
    ) -> DefId {
        let m = self.iface(iface).expect("ICE: iface").methods[j].clone();
        let params: Vec<ParamSig> = (m.params.iter())
            .map(|p| {
                let ty = self.subst(p.ty, full);
                let mode = match self.is_copy(ty) {
                    true => PassMode::Copy,
                    false => PassMode::Borrow,
                };
                ParamSig {
                    ty,
                    mode,
                    default: None,
                    ..p.clone()
                }
            })
            .collect();
        let ret = self.slot_ret(&m, full);
        let mut host = Host::adt(self, d);
        // The type parameters of a generic method (an object type has none itself).
        host.generics = m.generics.clone();
        let name = format!(
            "{}.<fn {}>",
            self.adt(d).map_or("", |a| &a.qual_name),
            m.name
        );
        let target = Target::Field {
            index: i as u32,
            fn_ty,
            this: None,
        };
        let def = synth_method(self, &host, self_ty, name, params, ret, false, target);
        let TyKind::FnPtr { ret: gives, .. } = *self.ty.kind(fn_ty) else {
            // A `Function`: the body is `call_on_body`'s.
            return def;
        };
        // The call passes the arguments the function takes, and gives what it returns (dropped
        // for a `void` method).
        let Some(Def::Fn(f)) = &mut self.defs[def.0 as usize] else {
            panic!("ICE: a synthesized method without a body");
        };
        for s in &mut f.body.block.stmts {
            if let StmtKind::Expr(call) | StmtKind::Return(Some(call)) = &mut s.kind {
                if let H::Call { args, .. } = &mut call.kind {
                    args.truncate(takes);
                }
                call.ty = gives;
            }
        }
        if via_any {
            let TyKind::FnPtr { params: tys, .. } = self.ty.kind(fn_ty).clone() else {
                panic!("ICE: a call through `any` of a field that is no function");
            };
            self.args_via_any(def, (0, takes), &tys, (gives, ret));
            return def;
        }
        self.assign_args(def, d, takes, fn_ty);
        // The result converted to the method's as a plain assignment converts it.
        if ret != self.ty.unit && !self.same_ty(gives, ret) {
            self.assign_result(def, d, (gives, ret), (true, "result"));
        }
        def
    }
}
