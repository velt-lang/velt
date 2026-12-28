//! The initializers of a class's fields (`driver`).

use velt_syntax::ast;

use super::detached;
use crate::ctx::Ctx;
use crate::hir::{self, DefId, ExprKind as H, TyId};

/// [`super::field_defaults`], which keeps what this reports.
pub(in crate::body) fn check_field_defaults(cx: &mut Ctx, d: DefId) {
    if cx.adt(d).is_none_or(|a| a.decl.get().is_none()) || !cx.field_defaults_checked.insert(d) {
        return;
    }
    let what = crate::body::recheck::once_done::Once::Fields(d);
    crate::body::recheck::once_done::check(cx, what, |cx| check_fields(cx, d));
}

fn check_fields(cx: &mut Ctx, d: DefId) {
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
                let init = (e, f.ty, f.span, ast_field.name.span);
                let h;
                (h, throws) = field_init(cx, d, module, format!("{qual}.{}", f.name), init);
                Some(h)
            }
            None if f.has_default && cx.dynamic(f.ty).is_some() => {
                // `q?: any` left out, or `q: any` without an initializer, holds the dynamic
                // `undefined`, as in JavaScript.
                let mut fcx = detached(cx, module, &names);
                Some(fcx.dynamic_nothing(hir::Nothing::Undefined, f.ty, f.span))
            }
            None if f.has_default => Some(hir::Expr {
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
    crate::body::redefined_inits::check(cx, d, decl, module, &qual);
    cx.display_params = saved;
}

/// The initializer `e` of a field of class `d` named at `own`, of type `ty` written at `at`, and
/// what it throws.
/// Stored into the field as an assignment is: a promise's or a function's error type there takes
/// what the initializer brings.
pub(in crate::body) fn field_init(
    cx: &mut Ctx,
    d: DefId,
    module: usize,
    fn_name: String,
    (e, ty, at, own): (&ast::Expr, TyId, velt_common::Span, velt_common::Span),
) -> (hir::Expr, Vec<crate::defs::ThrowSrc>) {
    let names = cx.display_params.clone();
    let generics = cx
        .adt(d)
        .map(|a| (a.generics.bounds.clone(), a.generics.constraints.clone()));
    let mut fcx = detached(cx, module, &names);
    (fcx.bounds, fcx.constraints) = generics.unwrap_or_default();
    fcx.owner = Some(d);
    fcx.fn_name = fn_name;
    let site = fcx.cx.store_site(at, ty);
    let mut h = fcx.stored_into(site, |fx| fx.field_init(d, own, e, Some(ty)));
    let throws = std::mem::take(&mut fcx.f.uncaught);
    crate::body::detached_closures::make_apart(cx, &mut h, names.len());
    crate::body::init_reads::share_again(cx, &mut h);
    (h, throws)
}
