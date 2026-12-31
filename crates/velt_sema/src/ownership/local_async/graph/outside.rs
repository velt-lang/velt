//! The `shared(...)` outside of every function: in the value of a module constant, or of a class's
//! field. The graph walks functions alone, so nothing said that a function given there crosses.

use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, TyKind};
use crate::visit_ref;

use super::super::types;
use super::{Ctx, DefInfo, Graph, Home, To, Walk};

/// Follows what the program gives those `shared(...)`, as in a function's body.
pub(super) fn shares(cx: &Ctx, g: &mut Graph) {
    // `Walk` wants one: no local of it is read, as those of an initializer are its constant's
    // (`Walk::local`).
    let is_fn = |d: &Option<Def>| matches!(d, Some(Def::Fn(_)));
    let mut any: Option<&FnDef> = None;
    for i in crate::body::lazy_std::walked(cx, cx.info.len()) {
        let module = match &cx.info[i] {
            DefInfo::Global(v) => v.module,
            DefInfo::Adt(a) => a.module,
            _ => continue,
        };
        if cx.scopes[module].is_std {
            continue;
        }
        for init in crate::inst_sites::inits_of(&cx.info[i]) {
            visit_ref::exprs_in(init, &mut |e: &Expr| {
                if !shares_function(cx, e) {
                    return;
                }
                if any.is_none() {
                    any = match cx.defs.iter().find(|d| is_fn(d)) {
                        Some(Some(Def::Fn(f))) => Some(f),
                        _ => None,
                    };
                }
                let Some(f) = any else { return };
                let d = DefId(i as u32);
                g.consts.push(d);
                let mut w = Walk {
                    cx,
                    g: &mut *g,
                    d,
                    f,
                    home: Home::of(cx, module),
                    std: false,
                    no_rest: false,
                };
                w.value(e, To::Drop);
                g.consts.pop();
            });
        }
    }
}

/// Is `e` a `shared(...)` of a function, or of what may hold one, outside a lock?
fn shares_function(cx: &Ctx, e: &Expr) -> bool {
    let E::Call {
        callee: Callee::Intrinsic(Intrinsic::SharedNew),
        args,
    } = &e.kind
    else {
        return false;
    };
    args.iter().any(|a| {
        let lock = match cx.ty.kind(a.ty) {
            TyKind::Adt(d, _) => Some(*d) == cx.mutex_ty() || Some(*d) == cx.rwlock_ty(),
            _ => false,
        };
        !lock && types::carries_fn(cx, a.ty)
    })
}
