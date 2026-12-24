//! The type of a module constant that functions in its own initializer read.

use crate::body::FnCx;
use crate::defs::DefInfo;
use crate::hir::{DefId, TyKind};

/// Module constant `d` without a written type, whose initializer `e` reads it inside a function
/// value (`const Level = component<P>(() => jsx(Level, …))`): typed by a trial check of `e` in
/// which those reads are of unknown type, when that gives `e` a type without them (TypeScript
/// infers it the same way). The reads then have that type.
pub(super) fn self_typed(fcx: &mut FnCx, d: DefId, e: &velt_syntax::ast::Expr) {
    let Some(name) = fcx.cx.global(d).map(|g| g.name.clone()) else {
        return;
    };
    if !crate::ast_walk::reads_in_fn_value(e, &name) {
        return;
    }
    if let Some(t) = fcx.written_call_type(e) {
        if let DefInfo::Global(g) = &mut fcx.cx.info[d.0 as usize] {
            g.ty = t;
        }
        return;
    }
    let kept = fcx.cx.global(d).is_some_and(|g| g.stored);
    let defs = fcx.cx.info.len() as u32;
    fcx.cx.typing_globals.push(d);
    let t = fcx.trial_type(e);
    fcx.cx.typing_globals.pop();
    // Not a type the trial made (an object literal's struct or interface): it was rolled back.
    let t = t.filter(|&t| {
        let mut made = false;
        fcx.cx.ty.visit(t, &mut |k| {
            made |= matches!(k, TyKind::Adt(x, _) | TyKind::Dyn(x, _) | TyKind::Closure(x) if x.0 >= defs);
        });
        !made && !fcx.cx.ty.has_error(t)
    });
    if let DefInfo::Global(g) = &mut fcx.cx.info[d.0 as usize] {
        g.stored = kept;
        if let Some(t) = t {
            g.ty = t;
        }
    }
}
