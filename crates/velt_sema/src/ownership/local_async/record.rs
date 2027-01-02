//! Which closures change what they captured, for the run time (`Program::changes_held`). A function
//! in `shared(...)` runs each call on a copy of what it captured, so a change would be lost. Where
//! [`super`] follows the function to `shared(...)` that is refused; where it can't (out of a `Map`,
//! a field, a function's result), the many-threads check panics on this flag (velt_vir
//! glue/many.rs). The walk is [`super::changes`]'s, once per closure, so it only runs for a program
//! that puts a function in `shared(...)`.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::{Diagnostic, Severity};

use crate::ctx::Ctx;
use crate::hir::{Def, DefId, Expr, ExprKind as E, LocalId, TyId, TyKind};
use crate::visit;

use super::changes::{callee_changes, changes, in_library, Memo, Root, Roots};
use super::labels::share_fix;
use super::settled::{body, Asking};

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
    cx.local_async = Default::default();
    add_object_changes(cx);
    // In a check by units (`crate::units`) a unit's closures get the flag whatever the program
    // shares (D2: a finished unit's facts can't depend on a later unit), and only the unit's
    // closures are looked at; a whole-program check looks only when it shares a function.
    let base = cx.unit_base;
    let by_units = cx.units_stage != crate::units::Stage::Both;
    if !by_units && !shares_a_function(cx) {
        return;
    }
    // Of the closures only lowering reads it; a plain check keeps no more than std's unit. The
    // `clone()`s below then don't see what a closure in a field changes: of theirs the check itself
    // reads `RegExp`'s alone (`ownership/many.rs`), which holds no closure.
    let read = crate::body::lazy_std::lowers(cx) || cx.makes_unit();
    let closures: Vec<DefId> = (base..cx.defs.len() as u32)
        .filter(|_| read)
        .map(DefId)
        .filter(|d| matches!(&cx.defs[d.0 as usize], Some(Def::Fn(f)) if !f.captures.is_empty()))
        .collect();
    let clones: Vec<(DefId, TyId)> = (base..cx.defs.len() as u32)
        .map(DefId)
        .filter_map(|d| match &cx.defs[d.0 as usize] {
            Some(Def::Fn(f)) if f.name.ends_with(".clone") && f.self_ty.is_some() => {
                f.self_ty.map(|t| (d, t))
            }
            _ => None,
        })
        .collect();
    // Only closures and library clone methods ask what their bodies change. A clone
    // defined by the program counts as a change without inspecting its body.
    if closures.is_empty() && clones.iter().all(|&(m, _)| !in_library(cx, m)) {
        cx.changes_held.extend(clones.into_iter().map(|(m, _)| m));
        return;
    }
    crate::check_work::add_capture_setup();
    let lits = super::WholeProgram::literals(cx);
    let keyed = super::keyed::keyed_fields(cx, &lits, &closures);
    let fed = std::rc::Rc::new(super::WholeProgram::fed(cx, keyed.keys().copied()));
    let fed_sites = std::rc::Rc::new(keyed);
    // One for all of them: only whether there is a change is asked, and they call into the same
    // functions.
    let mut memo = Memo {
        fed,
        fed_sites,
        lits,
        settled: Some(Default::default()),
        deep: true,
        checked: super::settled::checks(),
        ..Memo::default()
    };
    for c in closures {
        velt_common::give_up::point();
        let assigned = cx.try_fn(c).is_some_and(|i| i.assigns_capture);
        let Some(f) = body(cx, c, &memo) else {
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
            let params = FxHashMap::default();
            changes(cx, &f, &roots, &params, 0, &mut memo, &mut found);
        }
        if assigned || !found.is_empty() {
            cx.changes_held.insert(c);
        }
    }
    for (m, this) in clones {
        let changes = !in_library(cx, m) || {
            callee_changes(cx, m, 0, (true, this), 1, &mut memo).is_some()
        };
        if changes {
            cx.changes_held.insert(m);
        }
    }
}

/// Records in `Ctx::closure_changes` the closures that change what they captured, for the report
/// where one leaves its task on a way the analysis doesn't follow (velt_vir glue/closure_left.rs),
/// with what each changes itself. An async one always (with nothing, when it only calls a closure
/// that does). A plain one of the program where anything `leaves` its task: also one the analysis saw
/// cross (`flags`), which it may not have refused; what the program gives its own `spawn` runs on a copy
/// as documented, which the run time tells apart. Else only where an async closure changes something
/// through it. Where anything leaves its task also each closure that captures something, for
/// [`add_object_changes`].
pub(super) fn record_closure_changes(
    cx: &mut Ctx,
    g: &super::graph::Graph,
    flags: &[u8],
    leaves: bool,
) {
    let mut closures: Vec<DefId> = (g.nodes.iter())
        .filter_map(|n| match n {
            super::graph::Node::Lit(c) => Some(*c),
            _ => None,
        })
        .collect();
    cx.crossed_closures = (g.nodes.iter().zip(flags))
        .filter_map(|(n, f)| match n {
            super::graph::Node::Lit(c) if f & super::CROSSES != 0 => Some(*c),
            _ => None,
        })
        .collect();
    closures.extend(&g.skipped);
    let is_async = |cx: &Ctx, c: DefId| match &cx.defs[c.0 as usize] {
        // (A call of a generator function runs nothing yet, and the generator changes the variable on the task
        // that made it, as a plain closure would.)
        Some(Def::Fn(f)) => Some(f.is_async && !f.is_generator),
        _ => None,
    };
    let mut through = FxHashSet::default();
    for &c in &closures {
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
    if through.is_empty() && !leaves {
        return;
    }
    for &c in &closures {
        let plain = is_async(cx, c) == Some(false);
        if !plain && (is_async(cx, c).is_none() || cx.closure_changes.contains_key(&c)) {
            continue;
        }
        let own = &cx.fn_info(c).mutated_captures;
        let alone = leaves && !in_library(cx, c);
        if alone || own.iter().any(|m| through.contains(m)) {
            let own = own.clone();
            cx.closure_changes.insert(c, (alone, own));
        }
    }
}

/// Adds to what a closure of `Ctx::closure_changes` changes itself the objects it captured that it
/// changes through a method or hands to a function that does (`FnInfo::known_captures`, found
/// once modes are inferred), and drops the closures that then change nothing. Of one the analysis saw
/// cross each of them is asked for, as of a callback ([`super::changes`]): a function may be given such an
/// object, or what holds it, and change something else.
fn add_object_changes(cx: &mut Ctx) {
    let crossed = std::mem::take(&mut cx.crossed_closures);
    let mut ask: Option<Crossed> = None;
    let mut all = std::mem::take(&mut cx.closure_changes);
    let mut closures: Vec<DefId> = all.keys().copied().collect();
    closures.sort_unstable();
    for c in closures {
        let (Some(Def::Fn(f)), Some(info)) = (&cx.defs[c.0 as usize], cx.try_fn(c)) else {
            continue;
        };
        let (is_async, through) = (f.is_async, !info.mutated_through.is_empty());
        let Some((alone, own)) = all.get_mut(&c) else {
            continue;
        };
        if *alone && !in_library(cx, c) {
            let known = info.known_captures;
            // (Of an async one, which `spawn` is given itself, `super::spawned` says what is lost; and a
            // plain `f` that gives a promise runs here in `spawn(f())`.)
            let along = !is_async && cx.ty.promise_payload(info.ret).is_none();
            let ask_all = crossed.contains(&c) && along;
            let more: Vec<(LocalId, String, bool)> = (f.captures.iter().enumerate().take(64))
                .map(|(i, k)| (k.inner, known & (1 << i) != 0))
                .filter(|(_, known)| *known || ask_all)
                .map(|(l, known)| (l, f.body.locals[l.0 as usize].name.clone(), known))
                .filter(|(_, name, _)| own.iter().all(|(n, _)| n != name))
                .collect();
            let span = f.span;
            for (l, name, known) in more {
                if !crossed.contains(&c) || changes_capture(cx, c, (l, known), &mut ask) {
                    own.push((name, span));
                }
            }
        }
        if own.is_empty() && !(is_async && through) {
            all.remove(&c);
        }
    }
    cx.closure_changes = all;
}

/// What closures that cross are asked ([`add_object_changes`]).
struct Crossed {
    whole: Asking,
    certain: Asking,
    /// The closures `spawn` is given itself, once one is asked about: what those lose is told by
    /// `super::spawned`.
    given: Option<FxHashSet<DefId>>,
}

/// Does closure `c` change what its capture `l` is? Where that isn't known, as it is changed by a name that is
/// given another value too, no: the program runs, with a warning at the change. So it does where the capture
/// isn't `known` as one it may change.
fn changes_capture(
    cx: &mut Ctx,
    c: DefId,
    (l, known): (LocalId, bool),
    ask: &mut Option<Crossed>,
) -> bool {
    let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] else {
        return false;
    };
    let f = f.clone();
    let ask = match ask {
        Some(ask) => ask,
        None => {
            let lits = super::WholeProgram::literals(cx);
            ask.insert(Crossed {
                whole: Asking::whole(&lits),
                certain: Asking::certain(&lits),
                given: None,
            })
        }
    };
    let local = &f.body.locals[l.0 as usize];
    let (name, ty) = (local.name.clone(), local.ty);
    let roots: Roots = [(l, (Root { local: l, ty }, true))].into_iter().collect();
    let (none, no_fns) = (FxHashSet::default(), FxHashMap::default());
    let named = (&none, &no_fns);
    let Some((_, span, _, via, _)) = ask.whole.change(cx, &f, &roots, named) else {
        return false;
    };
    if known && ask.certain.changes(cx, &f, &roots, named) {
        return true;
    }
    // (`spawn(f())` runs a plain `f` here, which gives the promise of an async one: nothing it has crosses.)
    if !f.is_async && cx.ty.promise_payload(cx.fn_info(c).ret).is_some() {
        return false;
    }
    let given = ask
        .given
        .get_or_insert_with(|| super::spawned::given_closures(cx));
    if given.contains(&c) {
        return false;
    }
    // (An error there says it already.)
    let said = |d: &Diagnostic| {
        let at = d.labels.first().map(|l| l.span);
        d.severity == Severity::Error
            && at.is_some_and(|s| s.file == f.span.file && f.span.lo <= s.lo && s.hi <= f.span.hi)
    };
    if cx.diags.iter().any(said) {
        return false;
    }
    let by = via.map_or_else(|| "this".to_string(), |call| format!("`{call}`"));
    let msg = format!(
        "{by} may change `{name}` in a closure that runs on another task: the change would be made to a copy of it"
    );
    let note = format!(
        "Node changes the one object. Return what the task computes and use that, or {}",
        share_fix(cx, &name, ty)
    );
    cx.error(Diagnostic::warning(msg, span).with_note(note));
    false
}

/// Does the program put a value that may hold a function in `shared(...)`, outside a lock?
fn shares_a_function(cx: &mut Ctx) -> bool {
    let mut tys: Vec<TyId> = vec![];
    let mut look = |e: &Expr| {
        if let E::Call {
            callee: crate::hir::Callee::Intrinsic(crate::hir::Intrinsic::SharedNew),
            args,
        } = &e.kind
        {
            tys.extend(args.iter().map(|a| a.ty));
        }
    };
    for (def, info) in cx.defs.iter().zip(cx.info.iter()) {
        if let Some(Def::Fn(f)) = def {
            visit::exprs(&f.body.block, &mut look);
        }
        // A module constant's value, a field's: no function's body has them.
        for init in crate::inst_sites::inits_of(info) {
            crate::visit_ref::exprs_in(init, &mut look);
        }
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
