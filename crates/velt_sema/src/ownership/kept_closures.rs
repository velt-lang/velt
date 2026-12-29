//! `hir::Program::kept_closures`: the closure literals a callee may keep though it borrows them,
//! in a program with [`super::kept_fns`]'s rules on (`const on = (h) => { hs.push(h); … }`). Where
//! functions are compared, lowering has all kept copies of one share an environment (#1417), for
//! which each call prepares a slot (velt_vir `closure/kept_copy.rs`). So only those that may reach
//! a parameter some callee keeps ([`keepers`]) are listed: a literal given to a function value or a dynamic method, at the
//! position and of the function type of such a parameter. A value converted to another function
//! type is called through a wrapper, which hands its parameter on and is a keeper itself.

use rustc_hash::FxHashSet;

use super::kept_fns::{borrowed_locals, exposed, lent_args, local_of, may_keep_args, root};
use crate::body::LocalKind;
use crate::ctx::Ctx;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, FnDef, LocalId, TyId, TyKind};
use crate::visit;

/// How deep the types of two parameters are compared: deeper ones count as alike.
const DEPTH: u32 = 6;

/// A parameter whose function is kept: its position without `this` (`None`: any, of a function
/// with a rest parameter) and its type.
struct Keeper {
    /// Reached by a direct call of this function alone: its modes are inferred.
    of: Option<DefId>,
    at: Option<usize>,
    ty: TyId,
}

pub(crate) fn kept_closures(cx: &Ctx) -> std::collections::HashSet<DefId> {
    let mut out = std::collections::HashSet::new();
    if !cx.kept_fns.on {
        return out;
    }
    let keepers = keepers(cx);
    for (d, f) in bodies(cx) {
        if super::kept_fns::creates_no_closure(cx, d) {
            continue;
        }
        visit::exprs(&f.body.block, &mut |e: &Expr| {
            let E::Call { callee, args } = &e.kind else {
                return;
            };
            for a in reaching(cx, &keepers, callee, args) {
                let made = super::fn_values::made_of(a).into_iter();
                out.extend(made.filter(|&d| cx.fn_info(d).escaping));
            }
        });
    }
    out
}

/// The functions with code. One without keeps nothing and makes no closure: by units those are most, the
/// stubs of std's functions the program doesn't reach, and to ask anything of one decodes its record.
fn bodies<'c>(cx: &'c Ctx) -> impl Iterator<Item = (DefId, &'c FnDef)> + 'c {
    let empty = |f: &FnDef| f.body.block.stmts.is_empty() && f.body.block.value.is_none();
    cx.fn_defs
        .iter()
        .filter_map(move |&d| match cx.defs.get(d.0 as usize) {
            Some(Some(Def::Fn(f))) if !empty(f) => Some((d, f)),
            _ => None,
        })
}

/// The parameters of functions with fixed modes whose function is kept: by the body or a closure
/// in it, or by a callee it is handed on to that may be another keeper.
fn keepers(cx: &Ctx) -> Vec<Keeper> {
    // The bodies with function variables they don't own.
    let mut open: Vec<(DefId, &FnDef, FxHashSet<LocalId>)> = vec![];
    for (d, f) in bodies(cx) {
        let holds = |t: TyId| super::fn_values::is_fn(cx, t) || cx.has_type_params(t);
        let borrowed = borrowed_locals(cx, d, f, holds);
        if !borrowed.is_empty() {
            open.push((d, f, borrowed));
        }
    }
    let (mut found, mut seen) = (vec![], FxHashSet::default());
    let mut note = |found: &mut Vec<Keeper>, d: DefId, f: &FnDef, l: LocalId| {
        let Some((rd, rl)) = root(cx, d, f, l).filter(|&(rd, rl)| keeps(cx, rd, rl)) else {
            return false;
        };
        if !seen.insert((rd, rl)) {
            return false;
        }
        found.push(keeper(cx, rd, rl));
        true
    };
    for (d, f, borrowed) in &open {
        for l in exposed(cx, f, borrowed, false) {
            note(&mut found, *d, f, l);
        }
    }
    loop {
        let mut grown = false;
        for (d, f, borrowed) in &open {
            let mut handed = vec![];
            visit::exprs(&f.body.block, &mut |e: &Expr| {
                if let E::Call { callee, args } = &e.kind {
                    let on = reaching(cx, &found, callee, args).into_iter();
                    handed.extend(on.filter_map(local_of).filter(|l| borrowed.contains(l)));
                }
            });
            for l in handed {
                grown |= note(&mut found, *d, f, l);
            }
        }
        if !grown {
            return found;
        }
    }
}

/// Is variable `l` of `d`, which holds a kept function, one a literal may be lent to?
fn keeps(cx: &Ctx, d: DefId, l: LocalId) -> bool {
    let Some(Some(Def::Fn(f))) = cx.defs.get(d.0 as usize) else {
        return true;
    };
    let generic = cx.has_type_params(f.body.locals[l.0 as usize].ty);
    let info = cx.fn_info(d);
    match cx.has_fixed_modes(d) {
        // What std keeps of a type parameter's value it keeps once, and never compares with the
        // argument after that (`Set.add` behind an interface).
        true => !(generic && cx.scopes[info.module].is_std),
        // A function with inferred modes owns a function it keeps, and its callers hand over a
        // closure with an environment of its own; not a value of a type parameter, which it may
        // still borrow.
        false => generic && !cx.scopes[info.module].is_std,
    }
}

/// Variable `l` of `d`, where a kept function comes from. One that is no parameter (`this`, a
/// pattern's binding) may hold what any argument brought.
fn keeper(cx: &Ctx, d: DefId, l: LocalId) -> Keeper {
    let of = (!cx.has_fixed_modes(d)).then_some(d);
    let any = Keeper {
        of,
        at: None,
        ty: cx.ty.error,
    };
    let info = cx.fn_info(d);
    let Some(Some(Def::Fn(f))) = cx.defs.get(d.0 as usize) else {
        return any;
    };
    if info.local_kinds.get(l.0 as usize) != Some(&LocalKind::Param) {
        return any;
    }
    // A method's `this`, and that of a closure handed it as a parameter.
    let this = f.params.len().saturating_sub(info.params.len());
    let at = (f.params.iter().position(|p| p.local == l)).and_then(|i| i.checked_sub(this));
    let rest = crate::body::defaults::has_rest(cx, d) || cx.fn_sites.rest_closures.contains(&d);
    Keeper {
        of,
        at: at.filter(|_| !rest),
        ty: f.body.locals[l.0 as usize].ty,
    }
}

/// The arguments of a call that may reach a parameter in `keepers`.
fn reaching<'e>(cx: &Ctx, keepers: &[Keeper], callee: &Callee, args: &'e [Expr]) -> Vec<&'e Expr> {
    let called = match callee {
        Callee::Def(d, _) if !cx.has_fixed_modes(*d) => Some(*d),
        _ => None,
    };
    if called.is_none() && !may_keep_args(cx, callee, args) {
        return vec![];
    }
    if !keepers.iter().any(|k| k.of == called) {
        return vec![];
    }
    let lent = lent_args(cx, callee);
    // A method's arguments start with its receiver.
    let this = match (callee, called) {
        (Callee::Indirect(_), _) => 0,
        (_, Some(d)) => usize::from(cx.fn_info(d).this.is_some()),
        _ => 1,
    };
    let rest = matches!(callee, Callee::Indirect(f)
        if matches!(cx.ty.kind(f.ty), TyKind::FnPtr { rest: true, .. }));
    // The type a function value declares, else the argument's own.
    let param = |i: usize| match callee {
        Callee::Indirect(f) if !rest => match cx.ty.kind(cx.ty.core(f.ty).unwrap_or(f.ty)) {
            TyKind::FnPtr { params, .. } => params.get(i).copied(),
            _ => None,
        },
        _ => None,
    };
    let reaches = |i: usize, a: &Expr| {
        (i >= 64 || lent & (1 << i) == 0)
            && keepers.iter().filter(|k| k.of == called).any(|k| {
                let here = rest || k.at.is_none_or(|at| at + this == i);
                here && alike(cx, k.ty, param(i).unwrap_or(a.ty), DEPTH)
            })
    };
    let args = args.iter().enumerate();
    args.filter(|(i, a)| reaches(*i, a))
        .map(|(_, a)| a)
        .collect()
}

/// May a value of type `a` be passed for a parameter of type `b` as it is? What functions throw
/// and what promises reject with are left out, and a type parameter or an `any` is like any type.
fn alike(cx: &Ctx, a: TyId, b: TyId, depth: u32) -> bool {
    let open = |t: TyId| {
        cx.dynamic(t).is_some()
            || matches!(
                cx.ty.kind(t),
                TyKind::Error | TyKind::Param(_) | TyKind::Op(..)
            )
    };
    let (a, b) = (cx.ty.core(a).unwrap_or(a), cx.ty.core(b).unwrap_or(b));
    if a == b || depth == 0 || open(a) || open(b) {
        return true;
    }
    let one = |a: TyId, b: TyId| alike(cx, a, b, depth - 1);
    let all =
        |x: &[TyId], y: &[TyId]| x.len() == y.len() && x.iter().zip(y).all(|(a, b)| one(*a, *b));
    match (cx.ty.kind(a), cx.ty.kind(b)) {
        // A literal, which may take fewer parameters than the type it is given for.
        (TyKind::FnPtr { params, ret, .. }, TyKind::Closure(c))
        | (TyKind::Closure(c), TyKind::FnPtr { params, ret, .. }) => {
            let c = cx.fn_info(*c);
            let own = c.params.iter().map(|p| p.ty);
            c.params.len() <= params.len()
                && own.zip(params).all(|(a, b)| one(a, *b))
                && (*ret == cx.ty.unit || one(c.ret, *ret))
        }
        (TyKind::Closure(_), TyKind::Closure(_)) => true,
        (
            TyKind::FnPtr {
                params: p, ret: r, ..
            },
            TyKind::FnPtr {
                params: q, ret: s, ..
            },
        ) => all(p, q) && one(*r, *s),
        (TyKind::Promise(x, _), TyKind::Promise(y, _))
        | (TyKind::Array(x), TyKind::Array(y))
        | (TyKind::Shared(x), TyKind::Shared(y)) => one(*x, *y),
        (TyKind::Map(k, v), TyKind::Map(l, w)) => one(*k, *l) && one(*v, *w),
        (TyKind::Tuple(x), TyKind::Tuple(y)) => all(x, y),
        // Object types and unions have twins (read-only ones, views).
        (TyKind::Adt(..) | TyKind::Dyn(..), TyKind::Adt(..) | TyKind::Dyn(..)) => true,
        _ => false,
    }
}
