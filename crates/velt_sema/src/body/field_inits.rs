//! The initializers of a class's fields (`x: number = 1`), checked once for each class.

use velt_common::Span;
use velt_syntax::ast;

use super::driver::detached;
use super::Want;
use crate::ctx::Ctx;
use crate::defs::ThrowSrc;
use crate::hir::{self, DefId, ExprKind as H, TyId};

/// [`super::field_defaults`], which keeps what this reports.
pub(super) fn check_field_defaults(cx: &mut Ctx, d: DefId) {
    if cx.adt(d).is_none_or(|a| a.decl.get().is_none()) || !cx.field_defaults_checked.insert(d) {
        return;
    }
    let a = cx.adt(d).expect("ICE: adt");
    let (decl, module, names, start, qual) = (
        a.decl.get().expect("ICE: decl"),
        a.module,
        a.generics.names.clone(),
        a.own_fields_start,
        a.qual_name.clone(),
    );
    let fields = cx.adt(d).expect("ICE: adt").fields[start..].to_vec();
    let saved = std::mem::replace(&mut cx.display_params, names.clone());
    for (i, f) in fields.iter().enumerate() {
        let Some(ast_field) = decl.fields.iter().find(|af| {
            // A static field may have an instance field's name.
            !af.is_static
                && (af.name.name == f.name
                    || cx.resolve_key(module, &af.name).ok() == Some(f.name.clone()))
        }) else {
            continue;
        };
        let mut throws = vec![];
        let default = match &ast_field.default {
            Some(e) => {
                let init = (e, f.ty, f.span);
                let h;
                (h, throws) = field_init(cx, d, module, format!("{qual}.{}", f.name), init);
                Some(h)
            }
            None if f.optional && cx.dynamic(f.ty).is_some() => {
                // `q?: any` left out holds the dynamic `undefined`, as in JavaScript.
                let mut fcx = detached(cx, module, &names);
                Some(fcx.dynamic_nothing(hir::Nothing::Undefined, f.ty, f.span))
            }
            None if f.optional => Some(hir::Expr {
                kind: H::Lit(hir::Lit::Null),
                ty: f.ty,
                span: f.span,
            }),
            None => None,
        };
        let field = &mut cx.adt_mut(d).fields[start + i];
        field.default = default;
        field.default_throws = throws;
    }
    // An inherited field given an initializer here (an error class's `name = "AppError"`).
    let redefined = cx.adt(d).expect("ICE: adt").redefined.clone();
    for (k, r) in redefined.iter().enumerate() {
        let Some(e) = decl
            .fields
            .iter()
            .find(|af| !af.is_static && af.name.name == r.name)
            .and_then(|af| af.default.as_ref())
        else {
            continue;
        };
        let inherited = &cx.adt(d).expect("ICE: adt").fields[r.field];
        let (fty, at) = (inherited.ty, inherited.span);
        let init = (e, fty, at);
        let (h, throws) = field_init(cx, d, module, format!("{qual}.{}", r.name), init);
        let r = &mut cx.adt_mut(d).redefined[k];
        r.init = Some(h);
        r.throws = throws;
    }
    cx.display_params = saved;
}

/// The initializer `e` of a field of class `d`, of type `ty` written at `at`, and what it throws.
/// Stored into the field as an assignment is: a promise's or a function's error type there takes
/// what the initializer brings.
fn field_init(
    cx: &mut Ctx,
    d: DefId,
    module: usize,
    fn_name: String,
    (e, ty, at): (&ast::Expr, TyId, Span),
) -> (hir::Expr, Vec<ThrowSrc>) {
    let names = cx.display_params.clone();
    let mut fcx = detached(cx, module, &names);
    fcx.owner = Some(d);
    fcx.fn_name = fn_name;
    let site = fcx.cx.decl_site(at, ty);
    let h = fcx.stored_into(site, |fx| fx.expr_coerce(e, ty, Want::Move));
    (h, std::mem::take(&mut fcx.f.uncaught))
}
