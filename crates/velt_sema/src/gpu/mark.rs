//! `@gpu` where it is written: a top-level function with a body, not generic, async or a
//! generator. What the function does is checked after every body is ([`super::check`]).

use velt_common::{std_hook, std_item};
use velt_syntax::ast;

use crate::ctx::{Ctx, Item};
use crate::defs::FnKind;
use crate::hir::{DecoratorTarget, DefId};

/// The `gpu` decorator's definition, when velt/gpu's module declaring it is loaded.
pub(crate) fn role(cx: &Ctx) -> Option<DefId> {
    match cx.std_def(std_hook!(decorator_gpu)) {
        Some(Item::Def(d)) => Some(d),
        _ => None,
    }
}

/// velt/gpu's `gpuCode`, when it is loaded.
pub(crate) fn code_role(cx: &Ctx) -> Option<DefId> {
    match cx.std_def(std_item!(gpu_code, "gpuCode")) {
        Some(Item::Def(d)) => Some(d),
        _ => None,
    }
}

/// Checks `@gpu` on function `d` (signature `sig`), if it has one, and notes it in
/// `Ctx::gpu`.
pub(crate) fn check(cx: &mut Ctx, role: Option<DefId>, d: DefId, sig: &ast::FnSig) {
    let Some(role) = role else {
        return;
    };
    let uses = cx.decorator_uses.get(&DecoratorTarget::Def(d));
    let Some(span) = uses.and_then(|u| u.iter().find(|u| u.def == role).map(|u| u.span)) else {
        return;
    };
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
