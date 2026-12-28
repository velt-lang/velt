//! `m.with(f)` callbacks (https://veltlang.com/docs/reference/async/ "Thread safety"). The lock protects the
//! value only while `f` runs, and the value's counts are not atomic, so nothing `f` does may leave a reference to
//! a part of the value outside the lock, or one to an outside object inside it (#398). `with`'s result is
//! transferred as it leaves the lock (velt_vir async_fn/sync.rs `leave_lock`); this pass covers the rest:
//!
//! - **Promises** ([`promises`]). `f` runs synchronously, so a promise it makes runs after the lock is released
//!   — returned, stored or dropped — without the lock. One made from the locked value is an error (also by a
//!   function the callback calls, `super::summary`), and so is a callback whose result holds a promise where the
//!   callback's body is not visible (`callbacks`). Awaiting under the lock instead would need an asynchronous
//!   lock and a way to cancel a started promise together with its holder.
//! - **Stores** ([`stores`]). A value stored into the callback's captured state
//!   (`out.push(v.inner)`, `last = v.inner`), or an outside object stored into the value
//!   (`v.items.push(item)`), is transferred like a `spawn` argument: moved when it is the only
//!   reference, else copied — also when a function the callback calls stores it
//!   (`super::summary`). Stores within the value (`v.recent.push(v.byId.get(k)!)`) and within
//!   the outside state keep their identity. A call that stores a part of an argument it also
//!   modifies (`v.addTo(out)`) cannot copy it, and is an error.
//!
//! The callbacks are found by [`callbacks`]; one whose body is not found ([`opaque`]) is
//! accepted when no function it may be crosses the lock ([`candidates`]). The standard library's
//! own callbacks keep identity through stores: they move values out of the lock deliberately.

mod asked;
mod callbacks;
mod candidates;
mod dispatch;
mod facts;
mod gives;
mod handles;
pub(crate) mod hidden;
mod kept;
mod later;
mod links;
mod moves;
mod of_unit;
mod opaque;
mod promises;
mod read_only;
mod read_parts;
mod regions;
mod resources;
mod stored_parts;
mod stores;
mod summary;
mod values;
mod wrapped;

pub(crate) use of_unit::{of as of_unit, OfUnit};
use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, FnDef, TyId, TyKind};
use crate::visit::{self, VisitMut};

/// Values crossing the lock whose types `crate::weak_threads` checks for weak collections: the
/// function the type is in terms of, the type, how it crosses and where.
pub(crate) type WeakCrossings = Vec<(DefId, crate::hir::TyId, crate::body::GenCopy, Span)>;

/// Check and rewrite every `with` callback (module docs). Returns the crossings for
/// `crate::weak_threads`.
pub(crate) fn check_locked(cx: &mut Ctx) -> WeakCrossings {
    read_only::check(cx);
    let mut res = values::Resolver::default();
    let found = callbacks::find(cx, &mut res);
    if cx.rules.keeps_checks() {
        let named = found.named.iter().map(|n| n.0);
        let run = found.callbacks.iter().map(|c| c.0).chain(named).collect();
        let unknown = !found.opaque.is_empty();
        let noted = crate::kept_checks::Callbacks::of(cx, run, &res.looked, unknown);
        cx.rules.note_callbacks(noted);
    }
    if found.callbacks.is_empty() && found.named.is_empty() && found.opaque.is_empty() {
        return vec![];
    }
    crate::body::lazy_std::prepare_walk(cx);
    // An opaque callback's candidates may ask about any function: any named function with its
    // parameter types, even one never used as a value (`mutex_with_opaque_candidate`).
    let asked = found.opaque.is_empty().then(|| asked::asked(cx, &found));
    let summaries = summary::Summaries::compute(cx, asked);
    // Before the callbacks are rewritten: a candidate is checked as written. Only programs with
    // an opaque callback pay for the candidates.
    if !found.opaque.is_empty() {
        let direct = found
            .callbacks
            .iter()
            .filter(|c| c.1)
            .map(|c| c.0)
            .collect();
        let mut cands = candidates::Candidates::new(&summaries, direct);
        opaque::check(cx, &mut cands, &mut res, &found.opaque);
    }
    let callbacks = found.callbacks;
    let mutex_literals = found.mutex_literals;
    let write_literals = found.write_literals;
    let reads = read_callbacks(cx, &mut res, &found.reads);
    let mut seen_named = FxHashSet::default();
    for &(g, span) in &found.named {
        if seen_named.insert((g, span)) {
            named_callback(cx, &summaries, g, span);
        }
    }
    let lock_tys = program_lock_types(cx, &reads);
    let mut done = FxHashSet::default();
    let mut reported = FxHashSet::default();
    let mut weak = vec![];
    for (c, direct) in callbacks {
        if !done.insert(c) {
            continue;
        }
        if cx.fn_info(c).is_async {
            // A literal passed to `with` itself is reported by `with_callback` (body/expr/sync.rs).
            if !direct {
                async_callback_error(cx, c);
            }
            continue;
        }
        check_callback(
            cx,
            &summaries,
            &mut res,
            (c, direct),
            (
                (mutex_literals.contains(&c), write_literals.contains(&c)),
                reads.get(&c).copied(),
                &lock_tys,
            ),
            &mut reported,
            &mut weak,
        );
    }
    weak
}

/// The value of a `read` callback `c`'s lock: its first parameter after the captures.
fn read_value(cx: &Ctx, c: DefId) -> Option<TyId> {
    let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] else {
        return None;
    };
    f.params.get(f.captures.len()).map(|p| p.ty)
}

/// The types every `read` callback's value may hold (`regions::lock_types`): read mode counts
/// them all its own way, whichever lock a callback holds (VIR's lock set is the program's).
fn program_lock_types(cx: &mut Ctx, reads: &FxHashMap<DefId, bool>) -> FxHashSet<TyId> {
    let mut out = FxHashSet::default();
    let mut cs: Vec<DefId> = reads.keys().copied().collect();
    cs.sort_by_key(|c| c.0);
    for c in cs {
        if let Some(t) = read_value(cx, c) {
            regions::lock_types(cx, t, &mut out);
        }
    }
    out
}

/// The `read` callbacks among `reads` (callback, the function its `read` call is in), each with
/// whether it is nested in another `read` callback: its `read` call is in one, or in a closure
/// made in one.
fn read_callbacks(
    cx: &mut Ctx,
    res: &mut values::Resolver,
    reads: &[(DefId, DefId)],
) -> FxHashMap<DefId, bool> {
    let all: FxHashSet<DefId> = reads.iter().map(|r| r.0).collect();
    let mut out = FxHashMap::default();
    for &(c, d) in reads {
        let mut at = Some(d);
        let mut nested = false;
        for _ in 0..64 {
            let Some(x) = at else { break };
            if all.contains(&x) {
                nested = true;
                break;
            }
            at = res.parent(cx, x);
        }
        *out.entry(c).or_insert(false) |= nested;
    }
    out
}

/// A named function passed to `with` (`m.with(fire)`), checked like `(v) => fire(v)`: it has
/// nothing captured to store into, but a promise it starts from the value, or returns, would
/// run after the lock is released.
fn named_callback(cx: &mut Ctx, s: &summary::Summaries, g: DefId, span: Span) {
    let name = cx.fn_info(g).name.clone();
    let ret = cx.fn_info(g).ret;
    let msg = if cx.holds_promise(ret) {
        let r = cx.display(ret);
        format!("the function passed to `with` returns `{r}`, which would run after the lock is released")
    } else if s.get(g).is_some_and(|s| s.promises & 1 != 0) {
        format!("`{name}` starts a promise with the locked value, which would run after `with` releases the lock")
    } else {
        return;
    };
    cx.error(Diagnostic::error(msg, span).with_note(AWAIT_OUTSIDE));
}

pub(super) const AWAIT_OUTSIDE: &str = "`with` holds the lock only while the function runs, and a promise made there keeps running without it; take what you need out of the value (`const x = m.with((v) => v.x)` gives a copy), await outside `with`, and store the result with another `with`";

fn async_callback_error(cx: &mut Ctx, c: DefId) {
    let span = cx.fn_info(c).span;
    cx.error(
        Diagnostic::error("the function passed to `with` cannot be async", span)
            .with_note("it runs while the lock is held; await before or after `with`"),
    );
}

/// Callback `c`, every closure made in it, and every closure a function value it calls (or
/// passes to a call) may be (`values`), recursively, taken out of `cx`; with the spans of the
/// function values resolved (to closures that are not async, and named functions) and the
/// named functions of each.
type Bodies = (
    Vec<(DefId, FnDef)>,
    FxHashSet<Span>,
    FxHashMap<Span, Vec<DefId>>,
);

fn take_bodies(cx: &mut Ctx, res: &mut values::Resolver, c: DefId) -> Bodies {
    let mut seen: Vec<DefId> = vec![];
    let mut resolved = FxHashSet::default();
    let mut named: FxHashMap<Span, Vec<DefId>> = FxHashMap::default();
    let mut todo = vec![c];
    while let Some(d) = todo.pop() {
        if seen.contains(&d) {
            continue;
        }
        seen.push(d);
        let Some(Def::Fn(mut f)) = cx.defs[d.0 as usize].take() else {
            continue;
        };
        let mut found = FnValues {
            cx,
            closures: vec![],
            values: vec![],
        };
        visit::block(&mut f.body.block, &mut found);
        let FnValues {
            closures, values, ..
        } = found;
        cx.defs[d.0 as usize] = Some(Def::Fn(f));
        todo.extend(closures);
        for v in values {
            let Some(cs) = res.expr(cx, d, &v) else {
                continue;
            };
            let (closures, fns): (Vec<DefId>, Vec<DefId>) = cs
                .into_iter()
                .partition(|&n| cx.fn_info(n).kind == crate::defs::FnKind::Closure);
            if closures.iter().all(|&n| !cx.fn_info(n).is_async) {
                resolved.insert(v.span);
                todo.extend(closures);
                named.insert(v.span, fns);
            }
        }
    }
    let mut bodies = vec![];
    for d in seen {
        if let Some(Def::Fn(f)) = cx.defs[d.0 as usize].take() {
            bodies.push((d, f));
        }
    }
    (bodies, resolved, named)
}

/// The closures made in a body, and the function values it calls or passes to a call.
struct FnValues<'a, 'm> {
    cx: &'a mut Ctx<'m>,
    closures: Vec<DefId>,
    values: Vec<Expr>,
}

impl VisitMut for FnValues<'_, '_> {
    fn expr(&mut self, e: &mut Expr) {
        match &e.kind {
            E::Closure(n) => self.closures.push(*n),
            E::Call { callee, args } => {
                if let Callee::Indirect(c) = callee {
                    self.values.push((**c).clone());
                }
                for a in args {
                    let fn_typed = matches!(
                        self.cx.ty.kind(a.ty),
                        TyKind::FnPtr { .. } | TyKind::Closure(_)
                    );
                    if fn_typed && !matches!(a.kind, E::Closure(_)) {
                        self.values.push(a.clone());
                    }
                }
            }
            _ => {}
        }
    }
}

/// What a callback does across the lock, found while its bodies are rewritten (transfers and
/// copies inserted).
struct Crossings {
    made: Vec<promises::Made>,
    unfixable: Vec<stores::Unfixable>,
    inward: Vec<(crate::hir::LocalId, Span, bool)>,
    stored_fns: Vec<(DefId, Span)>,
    made_stored: Vec<(DefId, crate::hir::LocalId, Span)>,
    kept: wrapped::Kept,
}

/// What callback `c` moves into the lock, whether it is a `read` callback (nested in another),
/// and the types any `read` callback's value may hold (`program_lock_types`).
type Taking<'a> = (
    &'a FxHashSet<crate::hir::LocalId>,
    Option<bool>,
    &'a FxHashSet<TyId>,
);

/// Run the checks of callback `c` on its `bodies` (`take_bodies`), rewriting them.
fn crossings(
    cx: &mut Ctx,
    s: &summary::Summaries,
    c: DefId,
    bodies: &mut [(DefId, FnDef)],
    resolved: FxHashSet<Span>,
    named: FxHashMap<Span, Vec<DefId>>,
    (moved, read, all_lock_tys): Taking,
) -> Crossings {
    let mut r = regions::Regions::new(c, bodies, moved);
    r.sums = s.sums.clone();
    r.read = read;
    if read.is_some() {
        let value = bodies.iter().find(|(d, _)| *d == c).and_then(|(_, f)| {
            let n = f.captures.len();
            f.params.get(n).map(|p| p.ty)
        });
        if let Some(t) = value {
            let mut tys = FxHashSet::default();
            r.lock_opaque = regions::lock_types(cx, t, &mut tys);
            r.lock_tys = tys;
        }
    }
    r.resolved = resolved;
    r.named = named;
    stores::grow(cx, &mut r, s, bodies);
    let std = cx.scopes[cx.fn_info(c).module].is_std;
    let mut made = vec![];
    for (d, f) in bodies.iter_mut() {
        // An async closure's body runs when it is called (that call makes the promise).
        if *d == c || !cx.fn_info(*d).is_async {
            made.extend(promises::made_from_value(cx, &r, s, *d, f, !std));
        }
    }
    let mut unfixable = vec![];
    if let Some((_, f)) = bodies.iter().find(|(d, _)| *d == c) {
        unfixable.extend(resource_results(cx, &r, c, f));
    }
    let mut inward = vec![];
    let mut stored_fns = vec![];
    if !std {
        for (d, f) in bodies.iter_mut() {
            let (u, i, fns) = stores::visit(cx, &mut r, s, *d, f, true);
            unfixable.extend(u);
            inward.extend(i);
            stored_fns.extend(fns);
        }
        if let (Some(_), Some((_, f))) = (read, bodies.iter().find(|(d, _)| *d == c)) {
            unfixable.extend(read_results(cx, &r, c, f));
        }
        unfixable.extend(stored_then_given(&r));
    }
    Crossings {
        made,
        unfixable,
        inward,
        stored_fns,
        made_stored: std::mem::take(&mut r.made_stored),
        kept: wrapped::Kept {
            stored: std::mem::take(&mut r.stored_literals),
            made_fns: std::mem::take(&mut r.made_fns),
            alias: r.alias.clone(),
            lock_tys: all_lock_tys.clone(),
            callback: c,
        },
    }
}

/// Report the promises callback `c` makes from the locked value and transfer what it stores
/// across the lock (module docs).
/// `reported`: spans already reported (a closure may be checked with several callbacks).
fn check_callback(
    cx: &mut Ctx,
    s: &summary::Summaries,
    res: &mut values::Resolver,
    (c, direct): (DefId, bool),
    ((at_mutex, at_write), read, lock_tys): ((bool, bool), Option<bool>, &FxHashSet<TyId>),
    reported: &mut FxHashSet<Span>,
    weak: &mut WeakCrossings,
) {
    // A callback written at a `Mutex`'s `with` takes along what only it uses (`moves`).
    let moved = match direct && at_mutex {
        true => moves::into_lock(cx, res, c),
        false => FxHashSet::default(),
    };
    let (mut bodies, resolved, named) = take_bodies(cx, res, c);
    crate::body::lazy_std::bodies_taken(cx);
    weak_across(cx, (c, direct), &bodies, reported, weak);
    let found = crossings(
        cx,
        s,
        c,
        &mut bodies,
        resolved,
        named,
        (&moved, read, lock_tys),
    );
    crate::body::lazy_std::put_bodies_back(cx, bodies);
    for (n, at) in found.stored_fns {
        for (ty, name, _, is_weak) in crate::weak_threads::captures(cx, n) {
            let what = crate::body::GenCopy::LockFn(name);
            match is_weak {
                true => {
                    let d = crate::body::weak_capture_error(&what, at);
                    cx.error(d);
                }
                false => weak.push((n, ty, what, at)),
            }
        }
    }
    for m in found.made {
        let span = made_span(&m);
        if !reported.insert(span) {
            continue;
        }
        promise_error(cx, m);
    }
    for u in found.unfixable {
        if !reported.insert(u.span) {
            continue;
        }
        unfixable_error(cx, u);
    }
    // A resource stored as itself is taken along into the lock, or an error (`resources`).
    // So is one at an `RwLock`'s `write`, which takes nothing else along.
    let take = direct && (at_mutex || at_write);
    let refused = resources::into_lock(cx, res, c, take, &found.inward, reported);
    let inward = (found.inward.into_iter())
        .filter(|(l, ..)| !refused.contains(l))
        .collect();
    later_uses(cx, res, c, inward, reported);
    wrapped::made_copied(cx, found.made_stored, reported);
    wrapped::wrapped_changers(cx, &found.kept, reported);
}

/// A weak collection used across the lock (docs/internals/design/weak-refs.md "Threads and
/// `shared`"): captured from outside by a closure `with` calls (`with`'s argument itself is
/// checked by body/expr/sync.rs `no_weak_in_lock` when it is written there), or captured by a
/// closure made under the lock when `with` returns a function value; or the result of a
/// callback not written at the `with` (`lockWith(m, (v) => new WeakRef(v.k))`, where a
/// generic helper calls `m.with(f)`). A type that may hide one (an interface value, a base
/// class, a type parameter) is checked by `crate::weak_threads`, which sees the whole program.
fn weak_across(
    cx: &mut Ctx,
    (c, direct): (DefId, bool),
    bodies: &[(DefId, FnDef)],
    reported: &mut FxHashSet<Span>,
    weak: &mut WeakCrossings,
) {
    struct Made(FxHashSet<DefId>);
    impl crate::visit_ref::Visit for Made {
        fn expr(&mut self, e: &Expr) {
            if let E::Closure(n) = e.kind {
                self.0.insert(n);
            }
        }
    }
    let mut made = Made(FxHashSet::default());
    for (_, f) in bodies {
        crate::visit_ref::block(&f.body.block, &mut made);
    }
    let ret = cx.fn_info(c).ret;
    if !direct {
        let at = cx.fn_info(c).span;
        let what = crate::body::GenCopy::LockResult;
        if cx.holds_weak(ret) {
            if reported.insert(at) {
                let d = crate::body::weak_copy_error(cx, ret, &what, at);
                cx.error(d);
            }
        } else {
            weak.push((c, ret, what, at));
        }
    }
    let returns_fn = cx.holds_fn(ret);
    for (d, f) in bodies {
        let inside = made.0.contains(d);
        if (*d == c && direct) || (inside && !returns_fn) {
            continue;
        }
        for cap in &f.captures {
            let l = &f.body.locals[cap.inner.0 as usize];
            let (ty, at) = (l.ty, l.span);
            if !l.weak && !cx.holds_weak(ty) {
                let what = crate::body::GenCopy::LockCapture(l.name.clone());
                weak.push((*d, ty, what, at));
                continue;
            }
            if !reported.insert(at) {
                continue;
            }
            let held = match l.weak {
                true => crate::body::Held::variable(),
                false => crate::body::Held::new(cx.holds_weak_field_only(ty)),
            };
            let msg = match inside {
                true => format!(
                    "a function returned from `with` cannot capture {}",
                    held.named(&l.name)
                ),
                false => format!("`with` calls a function that uses {}", held.named(&l.name)),
            };
            cx.error(Diagnostic::error(msg, at).with_note(held.lock_note()));
        }
    }
}

fn made_span(m: &promises::Made) -> Span {
    match m {
        promises::Made::Here(span, _)
        | promises::Made::ByCall(span, _)
        | promises::Made::Resource(span, _)
        | promises::Made::Kept(span) => *span,
    }
}

/// The callback's results that are a part of the value owning a resource without `clone()`:
/// `with`'s result leaves the lock as a copy (async_fn/sync.rs `leave_lock`), which cannot be
/// made (r3; at run time it panicked).
fn resource_results(
    cx: &mut Ctx,
    r: &regions::Regions,
    c: DefId,
    f: &FnDef,
) -> Vec<stores::Unfixable> {
    let mut out = vec![];
    for e in results(f) {
        let mut x = &e;
        while let E::Call {
            callee: Callee::Intrinsic(crate::hir::Intrinsic::Share),
            args,
        } = &x.kind
        {
            match args.as_slice() {
                [a] => x = a,
                _ => break,
            }
        }
        let part = crate::body::places::is_place(x) && r.mentions(cx, c, x) & regions::IN != 0;
        if part && !cx.holds_promise(e.ty) && cx.owns_uncopyable(e.ty) {
            out.push(stores::Unfixable {
                span: e.span,
                kind: stores::Cross::Resource,
            });
        }
    }
    out
}

/// What may be the caller's objects stored into a variable of a `read` callback's bodies after
/// that variable went into the caller's containers: from the first store on, the callback no
/// longer counts the object as its own.
fn stored_then_given(r: &regions::Regions) -> Vec<stores::Unfixable> {
    let mut out = vec![];
    for &(d, l, at) in &r.inbound {
        let after = r
            .outed
            .iter()
            .any(|&(d2, l2, s)| d2 == d && l2 == l && s.hi <= at.lo);
        if after {
            let kind = stores::Cross::AfterStored;
            out.push(stores::Unfixable { span: at, kind });
        }
    }
    out
}

/// The variables whose objects (or parts of them) value `e` holds as themselves, not through
/// a plain value read from them (`l.length`).
fn held_locals(cx: &mut Ctx, e: &Expr, out: &mut Vec<crate::hir::LocalId>) {
    if !cx.is_shared_value(e.ty) || cx.is_string_value(e.ty) {
        return;
    }
    match &e.kind {
        E::Local(l, _) => out.push(*l),
        E::Field { base: x, .. }
        | E::Index { base: x, .. }
        | E::UnwrapSome(x, _)
        | E::Upcast(x)
        | E::WrapSome(x) => held_locals(cx, x, out),
        E::Call {
            callee: Callee::Intrinsic(crate::hir::Intrinsic::Share),
            args,
        } => args.iter().for_each(|a| held_locals(cx, a, out)),
        E::ArrayLit(xs) | E::Tuple(xs) | E::AdtLit { fields: xs, .. } => {
            xs.iter().for_each(|x| held_locals(cx, x, out))
        }
        _ => {}
    }
}

/// What body `f` returns: its `return`s' values and its block's value.
fn results(f: &FnDef) -> Vec<Expr> {
    struct Results(Vec<Expr>);
    impl crate::visit_ref::Visit for Results {
        fn stmt(&mut self, s: &crate::hir::Stmt) {
            if let crate::hir::StmtKind::Return(Some(e)) = &s.kind {
                self.0.push(e.clone());
            }
        }
    }
    let mut found = Results(vec![]);
    crate::visit_ref::block(&f.body.block, &mut found);
    found.0.extend(f.body.block.value.as_deref().cloned());
    found.0
}

/// The results of a `read` callback `c` nested in another that hold a part of the value it
/// reads (`read_parts::read_part`): JavaScript gives the outer callback that part itself.
fn read_results(cx: &mut Ctx, r: &regions::Regions, c: DefId, f: &FnDef) -> Vec<stores::Unfixable> {
    let mut out = vec![];
    for e in results(f) {
        let bits = r.mentions(cx, c, &e);
        if read_parts::read_part(cx, r, c, &e, (regions::OUT, bits)) {
            let kind = stores::Cross::ReadPart { returned: true };
            out.push(stores::Unfixable { span: e.span, kind });
            continue;
        }
        // An object it also stored into the caller's containers would leave as a copy.
        if !cx.is_shared_value(e.ty) || cx.is_string_value(e.ty) {
            continue;
        }
        let mut held = vec![];
        held_locals(cx, &e, &mut held);
        let stored = held.into_iter().any(|l| {
            let k = r.key((c, l));
            r.outed.iter().any(|&(d, v, _)| (d, v) == k)
        });
        if stored {
            let kind = stores::Cross::ReturnStored;
            out.push(stores::Unfixable { span: e.span, kind });
        }
    }
    out
}

/// Report a variable used after the callback `c` stored it into the value as a copy, or as
/// itself (a resource without `clone()`, `later`).
fn later_uses(
    cx: &mut Ctx,
    res: &mut values::Resolver,
    c: DefId,
    inward: Vec<(crate::hir::LocalId, Span, bool)>,
    reported: &mut FxHashSet<Span>,
) {
    let Some(f) = res.parent(cx, c) else { return };
    let at = cx.fn_info(c).span;
    let mut seen = FxHashSet::default();
    for (l, stored, itself) in inward {
        if !seen.insert(l) {
            continue;
        }
        let Some(use_at) = later::later_use(cx, f, l, at) else {
            continue;
        };
        if !reported.insert(use_at) {
            continue;
        }
        let (name, ty) = match &cx.defs[f.0 as usize] {
            Some(Def::Fn(body)) => {
                let local = &body.body.locals[l.0 as usize];
                (local.name.clone(), local.ty)
            }
            _ => continue,
        };
        if itself {
            resource_used_later(cx, &name, ty, use_at, stored);
            continue;
        }
        cx.error(
            Diagnostic::error(
                format!("`{name}` is still used after `with` stored it in the locked value, which got a copy"),
                use_at,
            )
            .with_label(stored, "stored here as a copy: other threads use the value, and the original stays outside")
            .with_note(format!("changes to `{name}` from here on do not reach the locked value; use it through the lock (`m.with((v) => …)`), or store `{name}.clone()` to make the copy explicit")),
        );
    }
}

/// `name` (of type `ty`, owning a resource without `clone()`) is used at `use_at` after a
/// callback stored it into the value as itself, at `stored` (#458).
fn resource_used_later(cx: &mut Ctx, name: &str, ty: crate::hir::TyId, use_at: Span, stored: Span) {
    let part = cx.uncopyable_part(ty).unwrap_or(ty);
    let pn = cx.display(part);
    cx.error(
        Diagnostic::error(
            format!("`{name}` is still used after `with` stored it in the locked value"),
            use_at,
        )
        .with_label(stored, format!("stored here as itself: `{pn}` owns a resource and has no `clone()`, so it cannot be copied"))
        .with_note(format!("other threads use it through the lock from here on, so using `{name}` outside it would share it without the lock; use it through the lock (`m.with((v) => …)`), or give `{pn}` a `clone()` method that duplicates the resource and store `{name}.clone()`")),
    );
}

fn promise_error(cx: &mut Ctx, m: promises::Made) {
    let (msg, span) = match m {
        promises::Made::Here(span, ty) => {
            let t = cx.display(ty);
            let msg = format!(
                "this `{t}` uses the locked value, and would run after `with` releases the lock"
            );
            (msg, span)
        }
        promises::Made::Resource(span, ty) => {
            let (t, why) = (cx.display(ty), cx.uncopyable_why(ty));
            let part = cx.uncopyable_part(ty).unwrap_or(ty);
            let pn = cx.display(part);
            let msg = format!("the promise made here runs after `with` releases the lock, so it would need its own copy of this `{t}`, but {why}");
            let note = format!("give `{pn}` a `clone()` method that duplicates the resource, take what the promise needs out of the value (`m.with((v) => v.x)`) and start it after `with`, or keep the resource shared: `shared(new Mutex(…))`");
            cx.error(Diagnostic::error(msg, span).with_note(note));
            return;
        }
        promises::Made::Kept(span) => {
            let msg = "this calls a function kept in the locked value, and the promise it makes may use what that function captured after `with` releases the lock";
            let note = "a function kept in a `Mutex`'s value that captured objects and makes a promise must be an async closure (each call gets its own copy of what it captured), or take what it needs as arguments; or take what you need out of the value and start the work after `with`";
            cx.error(Diagnostic::error(msg, span).with_note(note));
            return;
        }
        promises::Made::ByCall(span, name) if name.is_empty() => (
            "this starts a promise with the locked value, which would run after `with` releases the lock".to_string(),
            span,
        ),
        promises::Made::ByCall(span, name) => (
            format!("`{name}` starts a promise with the locked value, which would run after `with` releases the lock"),
            span,
        ),
    };
    cx.error(Diagnostic::error(msg, span).with_note(AWAIT_OUTSIDE));
}

fn unfixable_error(cx: &mut Ctx, u: stores::Unfixable) {
    if let stores::Cross::ResourceInPlace(ty) = u.kind {
        let part = cx.uncopyable_part(ty).unwrap_or(ty);
        let (t, pn) = (cx.display(ty), cx.display(part));
        let msg = format!("this stores a `{t}` into the locked value, but it also stays where it is, and `{pn}` owns a resource without `clone()`, so it cannot be copied");
        let note = format!("other threads would share it with this place outside the lock; give `{pn}` a `clone()` method that duplicates the resource, or move it into the value: store a variable holding it that is not used afterwards, or create it inside the callback");
        cx.error(Diagnostic::error(msg, u.span).with_note(note));
        return;
    }
    let (msg, note) = match u.kind {
        stores::Cross::Changed { inward } => {
            let what = match inward {
                true => "an outside object in the locked value",
                false => "a part of the locked value outside it",
            };
            (
                format!("this call may store {what}, and also changes that argument"),
                "the stored object would be shared by threads without the lock, and an argument the call changes cannot be passed as a copy; return what you need from `with` (it comes out as a copy), or pass a copy (`x.clone()`) of what the call only reads",
            )
        }
        stores::Cross::Opaque => (
            "this call passes the locked value to a function whose body is not visible here, together with something outside the lock".to_string(),
            "the function might store a part of one in the other, shared by threads without the lock; call a function or a closure written here (`const f = (s) => ...`), or pass a copy (`x.clone()`)",
        ),
        stores::Cross::ResourceInPlace(_) => return,
        stores::Cross::ReturnStored => (
            "this `read` returns an object it also stored into the caller's containers, which would leave the `read` as a copy, where JavaScript returns that same object".to_string(),
            "use it through the caller's container after `read` (`out[0]`), or return a value made for the result",
        ),
        stores::Cross::CaughtPart => (
            "this changes, through an object the `read` callback made, what may be the caller's object, which the compiler cannot tell from the value's own here".to_string(),
            "change the caller's object through the caller's own variable (`mine[0].push(5)`), or after `read`",
        ),
        stores::Cross::CallAlias => (
            "a closure made in a `read` callback changes a variable bound to a function's result, which may be the caller's object".to_string(),
            "inside such a closure the compiler cannot tell the caller's object from one the callback made; change it in the callback itself, or after `read`",
        ),
        stores::Cross::AfterStored => (
            "this puts what may be the caller's object into an object the `read` callback made, after storing that object into the caller's containers".to_string(),
            "from that store on, the callback no longer counts the object as its own; put the caller's objects in before storing it, or make the change after `read`",
        ),
        stores::Cross::ReadPart { returned } => {
            let what = match returned {
                true => "this `read` returns",
                false => "this stores",
            };
            (
                format!("{what} a part of the value an `RwLock` holds outside the `read` callback, where JavaScript would share it"),
                "Velt cannot share the lock's own objects with code that does not hold the lock, and a silent copy would not see later changes on either side; store a copy you make explicitly (`structuredClone(…)`, or a new object made from the part's fields), or make the change inside `write`",
            )
        }
        stores::Cross::Resource => (
            "this would copy an object that owns a resource without `clone()` across the `with` lock".to_string(),
            "a part of the locked value stored outside it, returned from `with`, or kept by a promise made here must be copied; give the resource type a `clone()` method, or use it inside the callback",
        ),
    };
    cx.error(Diagnostic::error(msg, u.span).with_note(note));
}
