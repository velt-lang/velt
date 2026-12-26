//! The initializers a class gives fields it inherits (`AdtInfo::redefined`): `x: number = 2` over a
//! base class's `x`, and an error class's `name = "AppError"`, which sets the prelude `Error`'s
//! `#name`, or `name: string;`, which its constructor assigns.

use velt_syntax::ast;

use super::driver::field_init;
use crate::ctx::Ctx;
use crate::hir::{self, DefId, ExprKind as H};

/// Checks those of class `d` (`decl`, in module `module`, its qualified name `qual`).
pub(super) fn check(cx: &mut Ctx, d: DefId, decl: &ast::TypeDecl, module: usize, qual: &str) {
    let redefined = cx.adt(d).expect("ICE: adt").redefined.clone();
    for (k, r) in redefined.iter().enumerate() {
        if r.init.is_some() {
            // A constructor's parameter property (collect/shapes.rs): its value is the parameter's.
            continue;
        }
        let mut own = decl.fields.iter();
        let own = own.find(|af| !af.is_static && af.name.name == r.name);
        let Some(ast_field) = own.filter(|af| !af.declared_only) else {
            continue;
        };
        let inherited = &cx.adt(d).expect("ICE: adt").fields[r.field];
        let Some(e) = ast_field.default.as_ref() else {
            // `name: string;` in an error class: what the constructor assigns.
            let unset = hir::Expr {
                kind: H::Lit(hir::Lit::Str("Error".to_string())),
                ty: inherited.ty,
                span: ast_field.span,
            };
            cx.adt_mut(d).redefined[k].init = Some(unset);
            continue;
        };
        let init = (e, inherited.ty, inherited.span, ast_field.name.span);
        let (h, throws) = field_init(cx, d, module, format!("{qual}.{}", r.name), init);
        let r = &mut cx.adt_mut(d).redefined[k];
        r.init = Some(h);
        r.throws = throws;
    }
}

/// Those of class `d` that [`check`] checked, not checked any more (`once_done`).
pub(super) fn unset(cx: &mut Ctx, d: DefId) {
    let Some(a) = cx.adt(d) else { return };
    let Some(decl) = a.decl.get().filter(|_| !a.redefined.is_empty()) else {
        return;
    };
    for r in &mut cx.adt_mut(d).redefined {
        // (A constructor's parameter property is no field of the declaration's.)
        if (decl.fields.iter()).any(|af| !af.is_static && af.name.name == r.name) {
            (r.init, r.throws) = (None, vec![]);
        }
    }
}
