//! Which closures change what they captured, for the run time (`Program::changes_held`). A function
//! in `shared(...)` runs each call on a copy of what it captured, so a change would be lost. Where
//! [`super`] follows the function to `shared(...)` that is refused; where it can't (out of a `Map`,
//! a field, a function's result), the many-threads check panics on this flag (velt_vir
//! glue/many.rs). The walk is [`super::changes`]'s, once per closure, so it only runs for a program
//! that puts a function in `shared(...)`.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::hir::{Def, DefId, Expr, ExprKind as E, TyId, TyKind};
use crate::visit;

use super::changes::{callee_changes, changes, in_library, Memo, Root, Roots};

/// Does function `d` write its argument `i` where neither the argument's mode nor its parameter
/// says so? The hooks that delete or define a member of an `any`, a typed array's method writing its elements through the array's buffer, and
/// `Reflect`'s writers, which write their target (`i` 0) through an `any`.
pub(super) fn writer(cx: &Ctx, d: DefId, i: usize) -> bool {
    let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
        return false;
    };
    let name = f.name.rsplit("::").next().unwrap_or(&f.name);
    if f.name.starts_with("std/lang/hooks/") && any_writer(name).is_some() {
        return i == 0;
    }
    let Some((class, method)) = name.rsplit_once('.') else {
        return false;
    };
    if f.name.starts_with("std/lang/proxy/reflect::") && class == "Reflect" {
        return i == 0 && matches!(method, "set" | "deleteProperty" | "defineProperty");
    }
    f.name.contains("typed_array")
        && class.ends_with("Array")
        && matches!(method, "fill" | "copyWithin" | "reverse" | "sort" | "set")
}

/// What the program wrote where the compiler calls hook `name` (std/lang/hooks), which changes the
/// `any` it is given first: a delete, a definition, or a write of a symbol's member.
pub(super) fn any_writer(name: &str) -> Option<&'static str> {
    match name {
        "anyDeleteRefused" => None,
        "addedDefine" => Some("Object.defineProperty"),
        _ if name.starts_with("anyDelete") => Some("delete"),
        _ if name.starts_with("anySetSym") => Some("="),
        _ => None,
    }
}

/// Put every closure and class `clone()` that changes what it holds in `Ctx::changes_held` (module
/// docs).
pub(crate) fn record_changed_captures(cx: &mut Ctx) {
    crate::body::lazy_std::prepare_walk(cx);
    add_object_changes(cx);
    // In a check by units (`crate::units`) a unit's closures get the flag whatever the program
    // shares (D2: a finished unit's facts can't depend on a later unit), and only the unit's
    // closures are looked at; a whole-program check looks only when it shares a function.
    let base = cx.unit_base;
    let by_units = cx.units_stage != crate::units::Stage::Both;
    if !by_units && !shares_a_function(cx) {
        return;
    }
    let closures: Vec<DefId> = (base..cx.defs.len() as u32)
        .map(DefId)
        .filter(|d| matches!(&cx.defs[d.0 as usize], Some(Def::Fn(f)) if !f.captures.is_empty()))
        .collect();
    let lits = std::rc::Rc::new(super::targets::Literals::scan(cx));
    let keyed = super::keyed::keyed_fields(cx, &lits, &closures);
    let fed = std::rc::Rc::new(super::fed::fed_fields(cx, keyed.keys().copied().collect()));
    let fed_sites = std::rc::Rc::new(keyed);
    let memo = || Memo {
        fed: fed.clone(),
        fed_sites: fed_sites.clone(),
        lits: lits.clone(),
        ..Memo::default()
    };
    for c in closures {
        let assigned = cx.try_fn(c).is_some_and(|i| i.assigns_capture);
        let Some(Def::Fn(f)) = cx.defs[c.0 as usize].take() else {
            continue;
        };
        let roots: Roots = (f.captures.iter())
            .filter(|k| !f.body.locals[k.inner.0 as usize].name.starts_with('#'))
            .map(|k| {
                let ty = f.body.locals[k.inner.0 as usize].ty;
                (k.inner, (Root { local: k.inner, ty }, true))
            })
            .collect();
        let mut found = vec![];
        if !assigned {
            let mut m = memo();
            changes(cx, &f, &roots, &FxHashMap::default(), 0, &mut m, &mut found);
        }
        if assigned || !found.is_empty() {
            cx.changes_held.insert(c);
        }
        cx.defs[c.0 as usize] = Some(Def::Fn(f));
    }
    let clones: Vec<(DefId, TyId)> = (base..cx.defs.len() as u32)
        .map(DefId)
        .filter_map(|d| match &cx.defs[d.0 as usize] {
            Some(Def::Fn(f)) if f.name.ends_with(".clone") && f.self_ty.is_some() => {
                f.self_ty.map(|t| (d, t))
            }
            _ => None,
        })
        .collect();
    for (m, this) in clones {
        let changes = !in_library(cx, m) || {
            let mut mm = memo();
            callee_changes(cx, m, 0, (true, this), 1, &mut mm).is_some()
        };
        if changes {
            cx.changes_held.insert(m);
        }
    }
}

/// Records in `Ctx::closure_changes` the closures that change what they captured, for the report
/// where one leaves its task on a way the analysis doesn't follow (velt_vir glue/closure_left.rs),
/// with what each changes itself. An async one always (with nothing, when it only calls a closure
/// that does). A plain one where what the program `threw` may cross, unless the analysis saw it
/// cross (`flags`): then it was refused, or runs on a copy as documented. Else only where an async
/// closure changes something through it. Also where a thrown value may cross: each closure not seen
/// to cross that captures something, for [`add_object_changes`].
pub(super) fn record_closure_changes(
    cx: &mut Ctx,
    g: &super::graph::Graph,
    flags: &[u8],
    threw: bool,
) {
    let mut closures: Vec<(DefId, bool)> = (g.nodes.iter().zip(flags))
        .filter_map(|(n, f)| match n {
            super::graph::Node::Lit(c) => Some((*c, f & super::CROSSES != 0)),
            _ => None,
        })
        .collect();
    closures.extend(g.skipped.iter().map(|&c| (c, false)));
    let is_async = |cx: &Ctx, c: DefId| match &cx.defs[c.0 as usize] {
        Some(Def::Fn(f)) if !f.is_generator => Some(f.is_async),
        _ => None,
    };
    let mut through = FxHashSet::default();
    for &(c, _) in &closures {
        if is_async(cx, c) == Some(true) {
            let info = cx.fn_info(c);
            if info.mutated_captures.is_empty() && info.mutated_through.is_empty() {
                continue;
            }
            through.extend(info.mutated_through.iter().cloned());
            let own = info.mutated_captures.clone();
            cx.closure_changes.insert(c, (true, own));
        }
    }
    if through.is_empty() && !threw {
        return;
    }
    for &(c, crosses) in &closures {
        let plain = is_async(cx, c) == Some(false);
        if !plain && (is_async(cx, c).is_none() || cx.closure_changes.contains_key(&c)) {
            continue;
        }
        let own = &cx.fn_info(c).mutated_captures;
        let alone = threw && !crosses && !in_library(cx, c);
        if alone || own.iter().any(|m| through.contains(m)) {
            let own = own.clone();
            cx.closure_changes.insert(c, (alone, own));
        }
    }
}

/// The async closure literal a `spawn` of `p` runs itself (velt_vir async_fn/spawn.rs
/// `async_closure_literal`), in either branch of a conditional.
fn spawned_literal(p: &Expr) -> Vec<DefId> {
    match &p.kind {
        E::Closure(d) => vec![*d],
        E::Block(b) if b.stmts.is_empty() => b.value.as_deref().map_or(vec![], spawned_literal),
        E::If { then, els, .. } => [then, els]
            .iter()
            .flat_map(|x| spawned_literal(x))
            .collect(),
        E::Call {
            callee: crate::hir::Callee::Indirect(f),
            args,
        } if args.is_empty() => match &f.kind {
            E::Closure(_) | E::Block(_) => spawned_literal(f),
            _ => vec![],
        },
        _ => vec![],
    }
}

/// A trial: how much of the program the closures that cross reach by calls.
pub(super) fn print_reach(cx: &Ctx, g: &super::graph::Graph, flags: &[u8]) {
    use crate::hir::Callee;
    let size = |f: &crate::hir::FnDef| {
        let mut n = 0usize;
        visit::exprs(&f.body.block, &mut |_: &Expr| n += 1);
        n
    };
    let body = |d: DefId| match &cx.defs[d.0 as usize] {
        Some(Def::Fn(f)) if crate::body::lazy_std::walks(cx, d) => Some(f),
        _ => None,
    };
    let mut slots: FxHashMap<String, Vec<DefId>> = FxHashMap::default();
    let (mut all, mut all_size, mut own, mut own_size) = (0, 0, 0, 0);
    for i in 0..cx.defs.len() {
        let d = DefId(i as u32);
        if let Some(f) = body(d) {
            all += 1;
            let s = size(f);
            all_size += s;
            if !in_library(cx, d) {
                own += 1;
                own_size += s;
            }
            if f.self_ty.is_some() {
                let name = f.name.rsplit('.').next().unwrap_or("").to_string();
                slots.entry(name).or_default().push(d);
            }
        }
    }
    let mut work: Vec<DefId> = (g.nodes.iter().zip(flags))
        .filter_map(|(n, f)| match n {
            super::graph::Node::Lit(c) if f & super::CROSSES != 0 && !in_library(cx, *c) => {
                Some(*c)
            }
            _ => None,
        })
        .collect();
    let seeds = work.len();
    let mut seen = FxHashSet::default();
    let (mut n, mut s, mut on, mut os) = (0, 0, 0, 0);
    while let Some(d) = work.pop() {
        let Some(f) = body(d).filter(|_| seen.insert(d)) else {
            continue;
        };
        n += 1;
        let z = size(f);
        s += z;
        if !in_library(cx, d) {
            on += 1;
            os += z;
        }
        visit::exprs(&f.body.block, &mut |e: &Expr| match &e.kind {
            E::Closure(c) | E::FnRef(c, _) => work.push(*c),
            E::Call { callee, args } => {
                let name = match callee {
                    Callee::Def(c, _) => {
                        work.push(*c);
                        None
                    }
                    Callee::Virtual { slot } => match cx.ty.kind(args[0].ty) {
                        TyKind::Adt(d, _) => match &cx.defs[d.0 as usize] {
                            Some(Def::Adt(a)) => a.vtable.get(*slot as usize).and_then(|m| {
                                Some(cx.try_fn(*m)?.name.rsplit('.').next()?.to_string())
                            }),
                            _ => None,
                        },
                        _ => None,
                    },
                    Callee::Dyn { slot, .. } | Callee::ParamMethod { slot, .. } => {
                        let iface = match (callee, args.first().map(|a| cx.ty.kind(a.ty))) {
                            (Callee::ParamMethod { iface, .. }, _) => Some(*iface),
                            (_, Some(TyKind::Dyn(d, _))) => Some(*d),
                            _ => None,
                        };
                        iface.and_then(|d| match &cx.defs[d.0 as usize] {
                            Some(Def::Interface(i)) => {
                                i.methods.get(*slot as usize).map(|m| m.name.clone())
                            }
                            _ => None,
                        })
                    }
                    _ => None,
                };
                work.extend(name.and_then(|n| slots.get(&n)).into_iter().flatten());
            }
            _ => {}
        });
    }
    eprintln!("graph-reach: seeds {seeds}; bodies {n} of {all}, expressions {s} of {all_size}; the program's own {on} of {own}, {os} of {own_size}");
}

/// A trial: what [`super::infer_local_async`] leaves for a program it looks at no graph of.
pub(super) fn without_graph(cx: &mut Ctx, plain: bool) {
    // The literal a `spawn` runs has one call, whose state takes its captures from where they are.
    let mut spawned = FxHashSet::default();
    for def in cx.defs.iter() {
        let Some(Def::Fn(f)) = def else {
            continue;
        };
        visit::exprs(&f.body.block, &mut |e: &Expr| {
            use crate::hir::{Callee, Intrinsic};
            if let E::Call {
                callee: Callee::Intrinsic(Intrinsic::Spawn | Intrinsic::SpawnHandled),
                args,
            } = &e.kind
            {
                spawned.extend(spawned_literal(&args[0]));
            }
        });
    }
    for i in 0..cx.defs.len() {
        let c = DefId(i as u32);
        let Some(Def::Fn(f)) = &mut cx.defs[i] else {
            continue;
        };
        if f.captures.is_empty() || f.is_generator {
            continue;
        }
        let is_async = f.is_async;
        f.shares_captures |= is_async && !spawned.contains(&c);
        if is_async || (plain && !in_library(cx, c)) {
            if let Some(own) = cx.try_fn(c).map(|i| i.mutated_captures.clone()) {
                cx.closure_changes.insert(c, (true, own));
            }
        }
    }
}

/// Adds to what a closure of `Ctx::closure_changes` changes itself the objects it captured that it
/// changes through a method or hands to a function that may (`FnInfo::modified_captures`, known
/// once modes are inferred), and drops the closures that then change nothing.
fn add_object_changes(cx: &mut Ctx) {
    let mut all = std::mem::take(&mut cx.closure_changes);
    all.retain(|&c, (alone, own)| {
        let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] else {
            return false;
        };
        let Some(info) = cx.try_fn(c) else {
            return true;
        };
        if *alone && !in_library(cx, c) {
            for (i, k) in f.captures.iter().enumerate().take(64) {
                let name = &f.body.locals[k.inner.0 as usize].name;
                if info.modified_captures & (1 << i) != 0 && own.iter().all(|(n, _)| n != name) {
                    own.push((name.clone(), f.span));
                }
            }
        }
        !own.is_empty() || (f.is_async && !info.mutated_through.is_empty())
    });
    cx.closure_changes = all;
}

/// Does the program put a value that may hold a function in `shared(...)`, outside a lock?
fn shares_a_function(cx: &mut Ctx) -> bool {
    let mut tys: Vec<TyId> = vec![];
    for def in cx.defs.iter() {
        let Some(Def::Fn(f)) = def else {
            continue;
        };
        visit::exprs(&f.body.block, &mut |e: &Expr| {
            if let E::Call {
                callee: crate::hir::Callee::Intrinsic(crate::hir::Intrinsic::SharedNew),
                args,
            } = &e.kind
            {
                tys.extend(args.iter().map(|a| a.ty));
            }
        });
    }
    let mut seen = FxHashSet::default();
    tys.into_iter().any(|t| may_hold_fn(cx, t, &mut seen))
}

fn may_hold_fn(cx: &mut Ctx, t: TyId, seen: &mut FxHashSet<TyId>) -> bool {
    if !seen.insert(t) {
        return false;
    }
    match cx.ty.kind(t).clone() {
        TyKind::FnPtr { .. } | TyKind::Closure(_) | TyKind::Dyn(..) | TyKind::Param(_) => true,
        TyKind::Shared(_) => false,
        TyKind::Adt(d, _) if Some(d) == cx.mutex_ty() || Some(d) == cx.rwlock_ty() => false,
        TyKind::Adt(d, _) if crate::names_cause::holds_no_cause(cx, d) => false,
        k => cx.parts_of(k).into_iter().any(|p| may_hold_fn(cx, p, seen)),
    }
}
