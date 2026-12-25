//! Thread boundaries (https://veltlang.com/docs/reference/async/ "Tasks"): a value that enters a spawned task while
//! the program still uses it is deep-copied for the task, and a deep copy of a resource calls
//! the type's own `clone()` (velt_vir `transfer.rs`). A value owning a `[Symbol.dispose]`
//! resource without one cannot be copied, so passing it to `spawn` while it is still in use is
//! an error here, where it is visible: an argument of `spawn(f(…))` that became a share
//! (`Intrinsic::Share`, the variable is used again) and a shared capture of a spawned async
//! closure literal (or of one called at once). A value sent on a channel crosses the same way
//! (`ch.send(x)`, `ch.trySend(x)`: a function that hands its parameter to `Intrinsic::SlotPut`,
//! which moves it into the channel's raw memory, or to `Intrinsic::SlotTransfer`, which makes
//! it the receiver's before the channel stores it; std's `HandOff.give` too), so the same rule
//! applies to the value it is given.
//! A share inside an object, array, tuple or union literal built for the crossing is copied
//! too. Values that only turn out to be shared at run time (another reference made
//! earlier) are checked by the transfer itself, which panics instead of releasing the
//! resource twice.
//!
//! A value holding an `Atomic<T>` (outside a `shared`) crosses the same way and is an error
//! for the same uses: the task's copy would get its own atomics, so the changes either side
//! makes would never reach the other (docs/internals/design/atomics.md). An `Atomic` itself is
//! reported as a share (`atomic_copies.rs`).

use rustc_hash::FxHashMap;

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalDef, PassMode, TyId, TyKind,
};
use crate::visit;

use super::validate::place_text;

/// Where a value crosses to another task.
#[derive(Clone, Copy)]
enum Site {
    /// The operand of `spawn`.
    Spawn,
    /// The value given to a channel's `send` / `trySend`, or to a function that passes it on
    /// to one (the function called).
    Send(DefId),
}

/// Why `spawn` (or a channel send) copies a value.
enum Copied {
    /// The variable (its name) is used again after the `spawn`.
    UsedAgain(String),
    /// It stays where it is held (a field or element; the place's text), or is an expression
    /// whose value something else still references.
    Held(Option<String>),
    /// A call through a function value, an interface or an overridden method borrows it.
    Borrowed,
}

/// Can a value of `t` not be copied for another task: it owns a resource without `clone()`,
/// or holds an `Atomic` (module docs)?
fn copy_breaks(cx: &mut Ctx, t: TyId) -> bool {
    cx.owns_uncopyable(t) || copies_atomic(cx, t)
}

/// Does a copy of `t` copy an `Atomic` in it (not an `Atomic` itself, a share `atomic_copies`
/// reports)?
fn copies_atomic(cx: &mut Ctx, t: TyId) -> bool {
    cx.atomic_value(t).is_none() && cx.holds_atomic(t)
}

/// Report resources copied into spawned tasks (module docs). Gives the functions that send a
/// parameter on a channel, and which.
pub(crate) fn check_boundaries(cx: &mut Ctx) -> FxHashMap<DefId, Vec<usize>> {
    let fns: Vec<DefId> = cx.unit_fns();
    let senders = channel_senders(cx, &fns);
    let installers = worker_installers(cx, &fns);
    let mut installed: Vec<(Span, TyId)> = vec![];
    for d in fns {
        let Some(Def::Fn(mut f)) = cx.defs[d.0 as usize].take() else {
            continue;
        };
        let locals = f.body.locals.clone();
        let mut found: Vec<(Span, TyId, Copied, Site)> = vec![];
        let mut kept: Vec<(Span, String, bool, TyId)> = vec![];
        visit::exprs_mut(&mut f.body.block, &mut |e: &mut Expr| {
            let (i, args) = match &e.kind {
                E::Call {
                    callee: Callee::Intrinsic(i),
                    args,
                } => (i, args),
                E::Call {
                    callee: Callee::Def(g, _),
                    args,
                } => {
                    for &p in senders.get(g).into_iter().flatten() {
                        if let Some(a) = args.get(p) {
                            crossing_copies(cx, a, &locals, Site::Send(*g), &mut found);
                        }
                    }
                    // Installed on the workers: each gets a copy, moved or not (#5224, E4).
                    // A function's captures are `local_async`'s (`many::Copied::Installed`).
                    for &p in installers.get(g).into_iter().flatten() {
                        if let Some(a) = args.get(p) {
                            if cx.owns_uncopyable(a.ty) {
                                installed.push((a.span, a.ty));
                            }
                        }
                    }
                    return;
                }
                _ => return,
            };
            match (i, args.as_slice()) {
                (Intrinsic::Spawn | Intrinsic::SpawnHandled, [p, ..]) => {
                    spawned_copies(cx, p, &locals, &mut found)
                }
                (Intrinsic::SharedNew, [x]) => shared_kept(cx, x, &locals, &mut kept),
                _ => {}
            }
        });
        cx.defs[d.0 as usize] = Some(Def::Fn(f));
        // A sender call that is itself the operand of `spawn` (`spawn(producer(ch, x))`) is
        // reported once, for the `spawn`.
        let spawned: Vec<Span> = found
            .iter()
            .filter(|f| matches!(f.3, Site::Spawn))
            .map(|f| f.0)
            .collect();
        found.retain(|f| matches!(f.3, Site::Spawn) || !spawned.contains(&f.0));
        for (span, ty, why, site) in found {
            report(cx, span, ty, why, site);
        }
        for (span, name, local, ty) in kept {
            report_shared(cx, span, &name, local, ty);
        }
        for (span, ty) in installed.drain(..) {
            report_installed(cx, span, ty);
        }
    }
    senders
}

/// A value installed on the workers (velt/task `installOnWorkers`, #5224) owns a resource
/// without `clone()`: each worker would need a copy of it (E4).
fn report_installed(cx: &mut Ctx, span: Span, ty: TyId) {
    let what = cx.uncopyable_why(ty);
    let part = cx.uncopyable_part(ty).unwrap_or(ty);
    let pn = cx.display(part);
    let d = Diagnostic::error(
        format!("this value is installed on the workers, which each get a copy of it, but {what}"),
        span,
    )
    .with_note(format!(
        "give `{pn}` a `clone()` method that duplicates the resource (each worker then gets its own), or share one: `shared(new Mutex(…))`"
    ));
    cx.error(d);
}

/// The functions among `fns` that install a parameter on the workers (`Intrinsic::WorkerInstall`,
/// velt/task `installOnWorkers`), or pass it on to one that does, with those parameters: found
/// as [`channel_senders`] are, and kept in std's unit summary the same way.
fn worker_installers(cx: &mut Ctx, fns: &[DefId]) -> FxHashMap<DefId, Vec<usize>> {
    let known = match cx.units_stage {
        crate::units::Stage::App => cx.unit_sums.installers.clone(),
        _ => FxHashMap::default(),
    };
    let out = handed_from(cx, fns, known, Sink::Install);
    if cx.units_stage == crate::units::Stage::Std {
        cx.unit_sums.installers = out.clone();
    }
    out
}

/// What a parameter is handed to ([`handed_from`]).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Sink {
    /// A channel (`Intrinsic::SlotPut`'s value, `Intrinsic::SlotTransfer`'s).
    Channel,
    /// The workers (`Intrinsic::WorkerInstall`).
    Install,
}

/// The functions among `fns` that hand a parameter to a channel, with the indices of those
/// parameters (`this` is parameter 0, as in the call's arguments): `Channel.send` and
/// `Channel.trySend` pass it on to `Intrinsic::SlotTransfer` (`HandOff.give` to
/// `Intrinsic::SlotPut`), and a function that passes its parameter on to one of those
/// (`enqueue(ch, x)` calling `ch.send(x)`) hands it over too. A parameter the body assigns (`c = new Conn(…)`) may send another value, so it
/// is left out (`LocalDef::mutable` would also cover a parameter whose contents change).
///
/// A finished unit's senders come from its summary (`units::Summaries::senders`, which std's
/// stage keeps): its bodies are not among `fns`, and the program's functions pass on to them.
fn channel_senders(cx: &mut Ctx, fns: &[DefId]) -> FxHashMap<DefId, Vec<usize>> {
    let known = match cx.units_stage {
        crate::units::Stage::App => cx.unit_sums.senders.clone(),
        _ => FxHashMap::default(),
    };
    let out = handed_from(cx, fns, known, Sink::Channel);
    if cx.units_stage == crate::units::Stage::Std {
        cx.unit_sums.senders = out.clone();
    }
    out
}

/// The functions among `fns` that hand a parameter to `sink` (as [`channel_senders`] describes),
/// on top of those known (`out`).
fn handed_from(
    cx: &mut Ctx,
    fns: &[DefId],
    mut out: FxHashMap<DefId, Vec<usize>>,
    sink: Sink,
) -> FxHashMap<DefId, Vec<usize>> {
    // (function, callee, argument index, parameter index): the parameter is passed on as is.
    let mut passes: Vec<(DefId, DefId, usize, usize)> = vec![];
    for &d in fns {
        let Some(Def::Fn(mut f)) = cx.defs[d.0 as usize].take() else {
            continue;
        };
        let n = f.params.len();
        let param = |a: Option<&Expr>| match a.map(|v| &v.kind) {
            Some(E::Local(l, _)) if (l.0 as usize) < n => Some(l.0 as usize),
            _ => None,
        };
        let mut sent: Vec<usize> = vec![];
        let mut assigned: Vec<usize> = vec![];
        let from = passes.len();
        visit::exprs_mut(&mut f.body.block, &mut |e: &mut Expr| match &e.kind {
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                assigned.extend(param(Some(place)));
            }
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::SlotPut),
                args,
            } if sink == Sink::Channel => sent.extend(param(args.get(1))),
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::SlotTransfer),
                args,
            } if sink == Sink::Channel => sent.extend(param(args.first())),
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::WorkerInstall),
                args,
            } if sink == Sink::Install => sent.extend(param(args.first())),
            E::Call {
                callee: Callee::Def(g, _),
                args,
            } => {
                for (i, a) in args.iter().enumerate() {
                    if let Some(p) = param(Some(a)) {
                        passes.push((d, *g, i, p));
                    }
                }
            }
            _ => {}
        });
        cx.defs[d.0 as usize] = Some(Def::Fn(f));
        sent.retain(|p| !assigned.contains(p));
        let kept: Vec<_> = passes
            .drain(from..)
            .filter(|x| !assigned.contains(&x.3))
            .collect();
        passes.extend(kept);
        if !sent.is_empty() {
            out.insert(d, sent);
        }
    }
    loop {
        let mut grew = false;
        for &(d, g, i, p) in &passes {
            let forwards = out.get(&g).is_some_and(|ps| ps.contains(&i));
            if forwards && !out.get(&d).is_some_and(|ps| ps.contains(&p)) {
                out.entry(d).or_default().push(p);
                grew = true;
            }
        }
        if !grew {
            return out;
        }
    }
}

/// The values `a` (an argument that crosses to another task at `site`) copies there although
/// they own a resource that cannot be copied: `a` itself when it is a share
/// (`Intrinsic::Share`: the program still uses the value), and the shares an object, array,
/// tuple or union literal is built from in place.
fn crossing_copies(
    cx: &mut Ctx,
    a: &Expr,
    locals: &[LocalDef],
    site: Site,
    out: &mut Vec<(Span, TyId, Copied, Site)>,
) {
    let parts: Vec<&Expr> = match &a.kind {
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args: place,
        } => {
            if copy_breaks(cx, a.ty) {
                let why = match place.first().map(|x| &x.kind) {
                    Some(E::Local(l, _)) => Copied::UsedAgain(locals[l.0 as usize].name.clone()),
                    Some(_) => Copied::Held(Some(place_text(cx, locals, &place[0]))),
                    None => Copied::Held(None),
                };
                out.push((a.span, a.ty, why, site));
            }
            return;
        }
        E::AdtLit { fields: args, .. }
        | E::Variant { args, .. }
        | E::ArrayLit(args)
        | E::Tuple(args) => args.iter().collect(),
        E::WrapSome(e) | E::Upcast(e) | E::ToDyn { expr: e, .. } => vec![e],
        _ => return,
    };
    for p in parts {
        crossing_copies(cx, p, locals, site, out);
    }
}

/// The values `p` (the operand of `spawn`) copies into the task although they own a resource
/// that cannot be copied.
fn spawned_copies(
    cx: &mut Ctx,
    p: &Expr,
    locals: &[LocalDef],
    out: &mut Vec<(Span, TyId, Copied, Site)>,
) {
    match &p.kind {
        E::If { then, els, .. } => {
            spawned_copies(cx, then, locals, out);
            spawned_copies(cx, els, locals, out);
        }
        E::Block(b) if b.stmts.is_empty() => {
            if let Some(v) = &b.value {
                spawned_copies(cx, v, locals, out);
            }
        }
        E::Call {
            callee: Callee::Def(..),
            args,
        } => {
            for a in args {
                crossing_copies(cx, a, locals, Site::Spawn, out);
            }
        }
        // An async closure literal called at once is spawned like the literal itself (its
        // captures go to the task; velt_vir async_fn/spawn.rs).
        E::Call {
            callee: Callee::Indirect(f),
            args,
        } if args.is_empty() && matches!(f.kind, E::Closure(_)) => {
            spawned_copies(cx, f, locals, out);
        }
        // Through a function value, an interface or an overridden method, the callee only
        // borrows its arguments (and receiver): the task always gets copies.
        E::Call {
            callee: Callee::Indirect(_) | Callee::Virtual { .. } | Callee::Dyn { .. },
            args,
        } => {
            for a in args {
                if copy_breaks(cx, a.ty) {
                    out.push((a.span, a.ty, Copied::Borrowed, Site::Spawn));
                }
            }
        }
        E::Closure(c) => {
            let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] else {
                return;
            };
            let shared: Vec<_> = f
                .captures
                .iter()
                .filter(|k| k.mode == PassMode::Owned && k.share)
                .map(|k| k.outer)
                .collect();
            for l in shared {
                let local = &locals[l.0 as usize];
                if copy_breaks(cx, local.ty) {
                    out.push((
                        p.span,
                        local.ty,
                        Copied::UsedAgain(local.name.clone()),
                        Site::Spawn,
                    ));
                }
            }
        }
        _ => {}
    }
}

fn report(cx: &mut Ctx, span: Span, ty: TyId, why: Copied, site: Site) {
    let (op, task) = match site {
        Site::Spawn => ("spawn".to_string(), "the task"),
        Site::Send(g) => {
            let name = match &cx.defs[g.0 as usize] {
                Some(Def::Fn(f)) => f.name.rsplit(['.', ':']).next().unwrap_or("send"),
                _ => "send",
            };
            (name.to_string(), "the receiving task")
        }
    };
    let (what, clone, share) = match cx.owns_uncopyable(ty) {
        true => {
            let what = cx.uncopyable_why(ty);
            let part = cx.uncopyable_part(ty).unwrap_or(ty);
            let clone = match cx.ty.kind(part) {
                TyKind::Promise(..) => "await the promise first".to_string(),
                _ => format!(
                    "give `{}` a `clone()` method that duplicates the resource",
                    cx.display(part)
                ),
            };
            let share = "or share it instead of copying: `shared(new Mutex(…))`".to_string();
            (what, clone, share)
        }
        // An `Atomic` changed through a copy changes the copy's word.
        false => {
            let tn = cx.display(ty);
            (
                format!("`{tn}` holds an `Atomic`, and changes to the copy's atomics would not reach this one"),
                "read the values it needs (`.load()`) and pass those".to_string(),
                match cx.ty.kind(ty) {
                    // An array has no constructor to call inside the `shared`.
                    TyKind::Array(_) => "or share it so every task changes the same atomics: `shared(xs)` with its last reference, or keep it in a class and share that".to_string(),
                    _ => format!("or share it so every task changes the same atomics: `shared(new {tn}(…))`"),
                },
            )
        }
    };
    let d = match why {
        Copied::Borrowed => Diagnostic::error(
            format!("the spawned task would get a copy of this value (a call through a function value, an interface or an overridden method only borrows it), but {what}"),
            span,
        )
        .with_note(format!("call a function directly to hand the value over (`spawn(f(x))`), {clone}, {share}")),
        Copied::UsedAgain(name) => Diagnostic::error(
            format!("`{name}` is still used after `{op}`, so {task} would get a copy, but {what}"),
            span,
        )
        .with_note(format!(
            "pass the last reference (don't use `{name}` after the `{op}`), {clone}, {share}"
        )),
        Copied::Held(place) => {
            let held = place.map_or_else(
                || "this value is still referenced elsewhere".to_string(),
                |p| format!("`{p}` stays where it is held"),
            );
            Diagnostic::error(
                format!("{held}, so {task} would get a copy, but {what}"),
                span,
            )
            .with_note(format!(
                "{task} cannot take it from where it is held; {clone}, {share}"
            ))
        }
    };
    cx.error(d);
}

/// The values the program still uses that `shared(x)` would take into the `shared`: `x`, and
/// what it is built from in place (a `Mutex`, an object, array or union literal, a `new`
/// whose constructor keeps the argument, a closure's captures), as shares of a variable used
/// again. `shared` takes the value itself (docs/internals/design/semantics.md "Threads"): a copy
/// made for it would silently stop aliasing the variable.
fn shared_kept(cx: &Ctx, x: &Expr, locals: &[LocalDef], out: &mut Vec<(Span, String, bool, TyId)>) {
    let parts: Vec<&Expr> = match &x.kind {
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::Share),
            args,
        } => {
            let shared_ty = matches!(cx.ty.kind(x.ty), TyKind::Str | TyKind::Shared(_));
            if !shared_ty {
                if let Some(p) = args.first() {
                    let local = matches!(p.kind, E::Local(..));
                    out.push((x.span, place_text(cx, locals, p), local, x.ty));
                }
            }
            return;
        }
        E::Call {
            callee: Callee::Intrinsic(Intrinsic::MutexNew | Intrinsic::RwLockNew),
            args,
        }
        | E::AdtLit { fields: args, .. }
        | E::Variant { args, .. }
        | E::ArrayLit(args)
        | E::Tuple(args)
        | E::New { args, .. } => args.iter().collect(),
        E::WrapSome(e) | E::Upcast(e) | E::Downcast(e) | E::ToDyn { expr: e, .. } => vec![e],
        E::Closure(c) => {
            if let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] {
                for k in f
                    .captures
                    .iter()
                    .filter(|k| k.mode == PassMode::Owned && k.share)
                {
                    let l = &locals[k.outer.0 as usize];
                    out.push((x.span, l.name.clone(), true, l.ty));
                }
            }
            return;
        }
        _ => return,
    };
    for p in parts {
        shared_kept(cx, p, locals, out);
    }
}

fn report_shared(cx: &mut Ctx, span: Span, name: &str, local: bool, ty: TyId) {
    // An `Atomic` itself: reported as a share (`atomic_copies.rs`).
    if cx.atomic_value(ty).is_some() {
        return;
    }
    let msg = match (local, cx.holds_atomic(ty)) {
        (true, false) => format!("`{name}` is still used after `shared(...)`; `shared` takes the value itself (move it in, or share a clone)"),
        (true, true) => format!("`{name}` is still used after `shared(...)`; `shared` takes the value itself (move it in)"),
        (false, false) => format!("`{name}` stays where it is held; `shared(...)` takes the value itself (share a clone)"),
        (false, true) => format!("`{name}` stays where it is held; `shared(...)` takes the value itself"),
    };
    let copy = match cx.owns_uncopyable(ty) {
        true => {
            let part = cx.uncopyable_part(ty).unwrap_or(ty);
            format!(
                ", or give `{}` a `clone()` and pass `{name}.clone()`",
                cx.display(part)
            )
        }
        // A copy of an `Atomic` is a new word: build the value inside the `shared` instead.
        false if cx.holds_atomic(ty) => {
            format!(", or build it inside: `shared(new {}(…))`", cx.display(ty))
        }
        false => format!(", or pass a copy: `{name}.clone()`"),
    };
    let mut d = Diagnostic::error(msg, span).with_note(format!(
        "use it through the `shared` value from now on (`m.with((v) => …)`){copy}"
    ));
    // `place_text` renders an element as `xs[..]` and anything else unnamed as "the value": only
    // a name that is code can go in the snippet.
    let code = !name.contains("[..]") && name != "the value";
    if !local && code {
        // A field can hand its value over without a copy once nothing needs it there.
        d = d.with_note(format!(
            "or, where nothing needs it there any more, take it out without a copy: `const v = {name}; {name} = …;` (a new value), then `shared(v)`"
        ));
    }
    cx.error(d);
}
