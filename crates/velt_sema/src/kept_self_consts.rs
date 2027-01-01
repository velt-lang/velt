//! Does an edit make a module constant, or a `let`, depend on itself (`crate::kept_again`)? In
//! `const made = mid(3)`, the body of `mid` is checked while `made` is, and a build from nothing refuses one that
//! reads `made`, or keeps the constant in the module state when only a function value of its initializer does.
//! Checked again alone, the edited body finds the constant done, so the reload looks for the way back itself and
//! leaves such an edit to a whole check.
//!
//! Only what the edit names anew can close a circle: what was there is as the kept check had it.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::defs::{FnKind, FnSource};
use crate::hir::{Callee, DefId, Expr, ExprKind as E};
use crate::visit_ref::def_exprs;

/// The functions and module constants a definition's code names, as far as its check asks for them.
pub(crate) type Names = FxHashSet<DefId>;

/// What the code of `d` names.
pub(crate) fn names(cx: &Ctx, d: DefId) -> Names {
    let mut names = Names::default();
    let (init, any_call) = cx.global(d).map_or((false, false), |g| (true, g.mutable));
    add(cx, d, init, any_call, &mut names);
    names
}

/// Adds what the code of `d` names. `init`: it is a constant's initializer or in one, whose function values
/// (`value`) don't run with it: of what they call, only a result that isn't written is asked for. So of what a
/// module `let`'s calls, which may be any call.
fn add(cx: &Ctx, d: DefId, init: bool, value: bool, names: &mut Names) {
    let mut closures = vec![];
    def_exprs(cx, d, &mut |e: &Expr| match &e.kind {
        E::Global(g) => {
            names.insert(*g);
        }
        E::Call {
            callee: Callee::Def(f, _),
            ..
        } if !value || infers_result(cx, *f) => {
            names.insert(*f);
        }
        E::FnRef(f, _) if !init || infers_result(cx, *f) => {
            names.insert(*f);
        }
        E::Closure(c) => closures.push(*c),
        _ => {}
    });
    for c in closures {
        add(cx, c, init, init, names);
    }
}

/// Does a use of `f` need its body's check, for what it returns?
fn infers_result(cx: &Ctx, f: DefId) -> bool {
    cx.try_fn(f).is_some_and(|f| {
        f.kind != FnKind::Ctor
            && !matches!(f.source.get(), Some(FnSource::Decl(decl)) if decl.sig.ret.is_some())
    })
}

/// The constant through which the code of `d`, which named `before`, leads back to `d` by something it names
/// anew.
pub(crate) fn leads_back(cx: &Ctx, d: DefId, before: &Names) -> Option<DefId> {
    let constant = |d: DefId| cx.global(d).map(|_| d);
    // With the first constant on the way, `d` itself counted.
    let own = constant(d);
    let mut todo: Vec<(DefId, Option<DefId>)> = (names(cx, d).difference(before))
        .map(|&n| (n, own.or_else(|| constant(n))))
        .collect();
    let mut seen: FxHashSet<(DefId, bool)> = FxHashSet::default();
    while let Some((at, through)) = todo.pop() {
        if at == d {
            if through.is_some() {
                return through;
            }
            continue;
        }
        // Std's code names none of the program's.
        if of_std(cx, at) || !seen.insert((at, through.is_some())) {
            continue;
        }
        let next = names(cx, at);
        todo.extend(
            next.into_iter()
                .map(|n| (n, through.or_else(|| constant(n)))),
        );
    }
    None
}

fn of_std(cx: &Ctx, d: DefId) -> bool {
    let module = match cx.global(d) {
        Some(g) => Some(g.module),
        None => cx.try_fn(d).map(|f| f.module),
    };
    module.is_none_or(|m| cx.modules[m].is_std)
}
