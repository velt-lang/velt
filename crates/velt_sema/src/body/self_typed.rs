//! The type of a module constant that functions in its own initializer read.

use rustc_hash::FxHashSet;

use crate::ast_walk::names_in_fn_values;
use crate::body::{FnCx, Want};
use crate::ctx::{Ctx, Item};
use crate::defs::{BodyState, DefInfo};
use crate::hir::{DefId, TyKind};

/// Module constant `d` without a written type, whose initializer `e` reads it inside a function
/// value (`const Level = component<P>(() => jsx(Level, …))`): typed by a trial check of `e` in
/// which those reads are of unknown type, when that gives `e` a type without them (TypeScript
/// infers it the same way). The reads then have that type. So for one that reads it through others
/// that aren't typed yet either (`Even`, whose function calls `Odd`, whose function calls `Even`).
///
/// An error of the trial is no reason against the type, as for a function's own `const`
/// (`late_consts`): most are of the unknown type (`Level(n - 1, null)`: a `null` for what?), and the
/// check after it, which knows the type, reports the others.
pub(super) fn self_typed(fcx: &mut FnCx, d: DefId, e: &velt_syntax::ast::Expr) {
    let Some(name) = fcx.cx.global(d).map(|g| g.name.clone()) else {
        return;
    };
    if !leads_back(fcx.cx, fcx.module, e, &name) {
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
    let mut t = None;
    fcx.trial_with(|fx| *t.insert(fx.expr(e, None, Want::Borrow).ty));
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

/// How many constants [`leads_back`] looks into.
const LIMIT: usize = 64;

/// Does a function value in `e` read module `m`'s constant `name`, itself or through one in the
/// initializer of another constant of the module that has no type yet? Inside such a trial of another
/// constant only itself: that trial needs no type of this one, and constants that all read each other
/// would each try the rest again in every try.
fn leads_back(cx: &Ctx, m: usize, e: &velt_syntax::ast::Expr, name: &str) -> bool {
    let through = cx.typing_globals.is_empty();
    let mut seen = FxHashSet::default();
    let mut work = vec![e];
    let mut found = false;
    while let Some(e) = work.pop() {
        names_in_fn_values(e, &mut |n| {
            found |= n == name;
            if found || !through || seen.len() == LIMIT {
                return;
            }
            let Some(Item::Def(d)) = cx.scopes[m].items.get(n) else {
                return;
            };
            let untyped = cx.global(*d).filter(|g| {
                g.module == m && g.src.ann.is_none() && matches!(g.state, BodyState::Unchecked)
            });
            if let Some(init) = untyped.and_then(|g| g.src.init) {
                if seen.insert(*d) {
                    work.push(init);
                }
            }
        });
        if found {
            return true;
        }
    }
    false
}
