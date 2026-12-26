//! `@gpu` where it is written: a top-level function with a body, not generic, async or a
//! generator; and `@index` on a `u32` parameter of one. What the function does is checked after every body is ([`super::check`]).

use velt_common::{std_hook, std_item, Diagnostic, Span};
use velt_syntax::ast;

use super::ir::Handle;
use crate::ctx::{Ctx, Item};
use crate::defs::{FnKind, FnSource};
use crate::hir::{DecoratorTarget, DefId, IntTy, TyKind};

/// The definitions of velt/gpu's decorators, when their module is loaded.
#[derive(Clone, Copy)]
pub(crate) struct Roles {
    gpu: DefId,
    index: DefId,
}

pub(crate) fn roles(cx: &Ctx) -> Option<Roles> {
    let role = |name: &str| match cx.std_def(name) {
        Some(Item::Def(d)) => Some(d),
        _ => None,
    };
    Some(Roles {
        gpu: role(std_hook!(decorator_gpu))?,
        index: role(std_hook!(decorator_gpu_index))?,
    })
}

/// velt/gpu's `gpuCode`, when it is loaded.
pub(super) fn code_role(cx: &Ctx) -> Option<DefId> {
    match cx.std_def(std_item!(gpu_code, "gpuCode")) {
        Some(Item::Def(d)) => Some(d),
        _ => None,
    }
}

/// velt/gpu's vectors and their numbers of parts, when the program loads them.
pub(super) fn vector_roles(cx: &Ctx) -> Vec<(DefId, u8)> {
    let types = [
        (std_item!(gpu_vec2f, "Vec2f"), 2),
        (std_item!(gpu_vec3f, "Vec3f"), 3),
        (std_item!(gpu_vec4f, "Vec4f"), 4),
    ];
    let defs = types.into_iter().filter_map(|(t, n)| match cx.std_def(t) {
        Some(Item::Def(d)) => Some((d, n)),
        _ => None,
    });
    defs.collect()
}

/// velt/gpu's vectors of `i32`s and their numbers of parts, when the program loads them.
pub(super) fn ints_roles(cx: &Ctx) -> Vec<(DefId, u8)> {
    sized(
        cx,
        &[
            (std_item!(gpu_vec2i, "Vec2i"), 2),
            (std_item!(gpu_vec3i, "Vec3i"), 3),
            (std_item!(gpu_vec4i, "Vec4i"), 4),
        ],
    )
}

/// The same of those of `bool`s.
pub(super) fn mask_roles(cx: &Ctx) -> Vec<(DefId, u8)> {
    sized(
        cx,
        &[
            (std_item!(gpu_vec2b, "Vec2b"), 2),
            (std_item!(gpu_vec3b, "Vec3b"), 3),
            (std_item!(gpu_vec4b, "Vec4b"), 4),
        ],
    )
}

/// Those of `types` that the program loads.
fn sized(cx: &Ctx, types: &[(&str, u8)]) -> Vec<(DefId, u8)> {
    let defs = types.iter().filter_map(|(t, n)| match cx.std_def(t) {
        Some(Item::Def(d)) => Some((d, *n)),
        _ => None,
    });
    defs.collect()
}

/// velt/gpu's textures and samplers, when the program loads them.
pub(super) fn handle_roles(cx: &Ctx) -> Vec<(DefId, Handle)> {
    let types = [
        (std_item!(gpu_texture_2d, "Texture2D"), Handle::Texture2d),
        (std_item!(gpu_texture_cube, "TextureCube"), Handle::Cube),
        (
            std_item!(gpu_texture_2d_array, "Texture2DArray"),
            Handle::Texture2dArray,
        ),
        (
            std_item!(gpu_writable_texture_2d_array, "WritableTexture2DArray"),
            Handle::Writable2dArray,
        ),
        (std_item!(gpu_sampler, "Sampler"), Handle::Sampler),
        (
            std_item!(gpu_writable_texture_2d, "WritableTexture2D"),
            Handle::Writable2d,
        ),
        (
            std_item!(gpu_depth_texture_2d, "DepthTexture2D"),
            Handle::Depth2d,
        ),
        (
            std_item!(
                gpu_depth_texture_multisampled_2d,
                "DepthTextureMultisampled2D"
            ),
            Handle::DepthSamples2d,
        ),
        (
            std_item!(gpu_depth_texture_2d_array, "DepthTexture2DArray"),
            Handle::Depth2dArray,
        ),
        (
            std_item!(gpu_compare_sampler, "CompareSampler"),
            Handle::CompareSampler,
        ),
    ];
    let defs = types.into_iter().filter_map(|(t, h)| match cx.std_def(t) {
        Some(Item::Def(d)) => Some((d, h)),
        _ => None,
    });
    defs.collect()
}

/// velt/gpu's matrices and their numbers of columns, when the program loads them.
pub(super) fn matrix_roles(cx: &Ctx) -> Vec<(DefId, u8)> {
    let types = [
        (std_item!(gpu_mat3f, "Mat3f"), 3),
        (std_item!(gpu_mat4f, "Mat4f"), 4),
    ];
    let defs = types.into_iter().filter_map(|(t, n)| match cx.std_def(t) {
        Some(Item::Def(d)) => Some((d, n)),
        _ => None,
    });
    defs.collect()
}

/// Where decorator `role` stands on `target`.
fn mark(cx: &Ctx, role: DefId, target: DecoratorTarget) -> Option<Span> {
    let uses = cx.decorator_uses.filling().get(&target)?;
    uses.iter().find(|u| u.def == role).map(|u| u.span)
}

/// Is `@gpu` written on function `d`, whose decorators are not checked yet? A body checked while
/// signatures are collected (`ReturnType<typeof f>`) may name it: [`check`] notes the mark, or
/// says why it can't stand there, later.
pub(super) fn written_before_check(cx: &Ctx, d: DefId) -> bool {
    let (Some(roles), Some(f)) = (roles(cx), cx.try_fn(d)) else {
        return false;
    };
    let Some(FnSource::Decl(decl)) = f.source.get() else {
        return false;
    };
    let checked = &decl.sig as *const ast::FnSig as usize;
    !cx.decorated_checked.contains(&checked)
        && decl.sig.decorators.iter().any(|dec| {
            let path = crate::decorators::path_of(&dec.expr);
            path.and_then(|p| cx.lookup_path_at(f.module, &p, p.last()?.span))
                .is_some_and(|i| matches!(i, Item::Def(d) if d == roles.gpu))
        })
}

/// Checks `@gpu` on function `d` (signature `sig`) and `@index` on its parameters, if it has them,
/// and notes them in `Ctx::gpu`.
pub(crate) fn check(cx: &mut Ctx, roles: Option<Roles>, d: DefId, sig: &ast::FnSig) {
    let Some(roles) = roles else {
        return;
    };
    let marked = mark(cx, roles.gpu, DecoratorTarget::Def(d));
    let mut first = None;
    for i in 0..sig.params.len() as u32 {
        let Some(at) = mark(cx, roles.index, DecoratorTarget::Param(d, i)) else {
            continue;
        };
        match first {
            Some(first) => cx.error(
                Diagnostic::error("a function has one `@index`: a run has one number", at)
                    .with_label(first, "the first is here"),
            ),
            None => check_index(cx, marked.is_some(), (d, i), at),
        }
        first = first.or(Some(at));
    }
    let Some(span) = marked else {
        return;
    };
    if let Some((p, e)) = written_default(sig) {
        let msg = format!("`{}` of a `@gpu` function has a default value", p.name.name);
        let d = Diagnostic::error(msg, e.span)
            .with_note("whoever runs the function on the graphics card gives each value: leave the default out, or give it in a function that calls this one");
        cx.error(d);
    }
    let f = cx.fn_info(d);
    let nested = cx.nested.iter().any(|n| n.item == Item::Def(d));
    let why = match f.kind {
        FnKind::Extern => Some("a function with a body, not to a `declare function`"),
        FnKind::Free if nested => Some("a top-level function, not to one declared in a body"),
        FnKind::Free if !f.generics.names.is_empty() => {
            Some("a function without type parameters: what it calls may be generic")
        }
        FnKind::Free if f.is_async || sig.is_async => {
            Some("a function that isn't `async`: nothing waits on the graphics card")
        }
        FnKind::Free if f.is_generator || sig.is_generator => Some("a function, not a generator"),
        FnKind::Free if sig.this_param.is_some() => Some("a function without a `this` parameter"),
        FnKind::Free => None,
        _ => Some("a top-level function"),
    };
    match why {
        Some(why) => cx.err(format!("`@gpu` applies to {why}"), span),
        None => cx.gpu.marked.push(d),
    }
}

/// The first parameter with a default value the program writes: `k?: u32` is a `null` one to the
/// parser, and an error for its type.
fn written_default(sig: &ast::FnSig) -> Option<(&ast::Param, &ast::Expr)> {
    (sig.params.iter().filter(|p| !p.optional)).find_map(|p| Some((p, p.default.as_ref()?)))
}

/// `@index` at `at`, on parameter `param` of a function that is `marked` `@gpu` or not.
fn check_index(cx: &mut Ctx, marked: bool, param: (DefId, u32), at: Span) {
    let ty = (cx.fn_info(param.0).params.get(param.1 as usize)).map(|p| cx.ty.kind(p.ty));
    if !marked {
        cx.err(
            "`@index` applies to a parameter of a function marked `@gpu`",
            at,
        );
    } else if !matches!(ty, Some(TyKind::Int(IntTy::U32))) {
        cx.err("`@index` applies to a `u32`, the number of the run", at);
    } else {
        cx.gpu.indices.push(param);
    }
}
