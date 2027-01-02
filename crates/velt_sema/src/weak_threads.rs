//! Weak collections hidden from the thread checks by their written type
//! (docs/internals/design/weak-refs.md "Threads and `shared`"). A `WeakMap`, `WeakSet` or
//! `WeakRef` belongs to the task that made it, so a value holding one cannot cross threads:
//! as `with`'s result or something its callback uses from outside, as a `shared(...)` value, a
//! `spawn` argument, a channel message or an async closure's capture. The checks where those
//! are written (`body/expr/sync.rs`, `tasks.rs`, …) see the written type
//! (`Ctx::holds_weak`); this pass, after all bodies, finds the weak collections it hides:
//!
//! - **Interface and base-class values.** An interface value holds one when some class
//!   converted to the interface anywhere in the program (`ToDyn`) holds one; a class value,
//!   when some subclass upcast to it does (`Upcast`). The set of such interfaces and classes
//!   grows to a fixed point (a class can hold an interface value).
//! - **Type parameters.** A crossing whose type mentions a type parameter
//!   (`lockWith<T, R>(m, f): R { return m.with(f); }`) is checked at each instantiation: the
//!   generic crossings of each function are propagated to its callers with the call's type
//!   arguments (`crate::dispatch::Rounds`, as `crate::promise_copies` does for copies), and a
//!   call that makes one hold a weak collection is reported there. A conversion to an
//!   interface in generic code (`new H<T>(x)` as a `Peek`) is instantiated the same way.
//! - **Closures.** A closure literal passed to another task, or stored into a locked value
//!   (`ownership::locked`, `Ctx::weak_crossings`), is checked by what it captures.
//!
//! Plain interface use stays legal: only an interface that some weak-holding class is
//! converted to is treated as holding one.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use crate::body::GenCopy;
use crate::ctx::Ctx;
use crate::dispatch::{instantiate, Dispatch, Rounds};
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, Intrinsic, LocalId, Stmt, StmtKind as S, TyId, TyKind,
};
use crate::inst_sites::carry_guard;
use crate::names_cause::holds_no_cause;
use crate::types::collect_params;

/// What a type found in a body does: crosses threads, or is converted to the interface or
/// base class (a source of what values of that type may hold).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Need {
    Cross(GenCopy, Span),
    Source(DefId),
}

/// The crossings and conversions of one body.
struct Found<'a, 'm> {
    cx: &'a Ctx<'m>,
    sends: &'a [DefId],
    std: bool,
    needs: Vec<(TyId, Need)>,
    /// Closure literals passed to another task, captures checked after the walk.
    task_fns: Vec<(DefId, Span)>,
    /// Where a closure whose captures `task_fns` lists is passed to another task: the value
    /// crossing there is that closure (`unshared_locks`).
    known: Vec<Span>,
    /// Locals passed to another task, and where: a local bound once to a closure is that
    /// closure (`closure_locals`).
    local_fns: Vec<(LocalId, Span)>,
    /// Locals declared with a closure literal.
    closure_locals: FxHashMap<LocalId, DefId>,
    /// Locals assigned after their declaration.
    assigned: FxHashSet<LocalId>,
    /// Closure literals passed to `with`, captures checked after the walk.
    lock_fns: Vec<DefId>,
    /// Closure literals given to `shared(...)` or as a lock's value, which several tasks may
    /// call: captures checked after the walk.
    shared_fns: Vec<(DefId, Span)>,
    /// Async closures made here.
    async_fns: Vec<DefId>,
    /// Spans of `this` upcast for a base constructor (`super(...)`): not a use of the subclass
    /// as its base.
    super_receivers: FxHashSet<Span>,
    /// Locals declared from an async call's promise (`const p = run(h)`), with that call's
    /// arguments: a later `spawn(p)` passes them to another task as `spawn(run(h))` would.
    promises: FxHashMap<LocalId, Vec<(TyId, Span, Option<DefId>)>>,
    /// The spawned calls, for the errors they are known to throw.
    spawned: crate::spawned_errors::Spawned,
}

impl Found<'_, '_> {
    /// A `spawn` argument `a` (a call, a conditional or block of calls, or a local holding a
    /// promise): what goes to the other task.
    fn spawned(&mut self, p: &Expr) {
        let mut calls = vec![];
        crate::body::expr::tasks::spawned_calls(p, &mut calls);
        for a in calls.into_iter().flatten() {
            self.needs.push((a.ty, Need::Cross(GenCopy::Task, a.span)));
            self.cross_fn(a, a.span);
        }
        // The function a spawned call runs through a value (`spawn((async () => …)())`,
        // `spawn(f())`): it runs on the other task with what it captures.
        let mut callees = vec![];
        spawned_callees(p, &mut callees);
        for c in callees {
            if !self.cross_fn(c, c.span) {
                self.needs.push((c.ty, Need::Cross(GenCopy::Task, c.span)));
            }
        }
        if let E::Local(l, _) = &peel(p).kind {
            for &(t, at, closure) in self.promises.get(l).into_iter().flatten() {
                self.needs.push((t, Need::Cross(GenCopy::TaskPromise, at)));
                if let Some(n) = closure {
                    self.task_fns.push((n, at));
                    self.known.push(at);
                }
            }
        }
    }

    /// A value `a` passed to another task at `at`: a closure written there has its captures
    /// cross (`task_fns`), and is known (`known`); a local is looked at after the walk
    /// (`local_fns`). Is `a` a closure written there?
    fn cross_fn(&mut self, a: &Expr, at: Span) -> bool {
        match peel(a).kind {
            E::Closure(n) => {
                self.task_fns.push((n, at));
                self.known.push(at);
                true
            }
            E::Local(l, _) => {
                self.local_fns.push((l, at));
                false
            }
            _ => false,
        }
    }
}

impl crate::visit_ref::Visit for Found<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        let S::Let {
            local,
            init: Some(init),
        } = &s.kind
        else {
            return;
        };
        if let E::Closure(n) = peel(init).kind {
            self.closure_locals.insert(*local, n);
        }
        self.spawned.declared(*local, init);
        if !matches!(self.cx.ty.kind(init.ty), TyKind::Promise(..)) {
            return;
        }
        let mut calls = vec![];
        crate::body::expr::tasks::spawned_calls(init, &mut calls);
        let args = (calls.into_iter().flatten())
            .map(|a| {
                let closure = match peel(a).kind {
                    E::Closure(n) => Some(n),
                    _ => None,
                };
                (a.ty, a.span, closure)
            })
            .collect::<Vec<_>>();
        if !args.is_empty() {
            self.promises.insert(*local, args);
        }
    }

    fn expr(&mut self, e: &Expr) {
        if let E::Assign { place, .. } | E::CompoundAssign { place, .. } = &e.kind {
            if let E::Local(l, _) = peel(place).kind {
                self.assigned.insert(l);
            }
        }
        match &e.kind {
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::MutexWith | Intrinsic::LockRead),
                args,
            } => {
                let at = args.get(1).map_or(e.span, |f| f.span);
                self.needs
                    .push((e.ty, Need::Cross(GenCopy::LockResult, at)));
                if let Some(E::Closure(n)) = args.get(1).map(|f| &peel(f).kind) {
                    self.lock_fns.push(*n);
                }
            }
            // `x.clone()`: a weak collection or `weak` field its written type hides (through an
            // interface value, a base class or `unknown`) cannot be copied either. A generic
            // receiver is left to the clone glue's panic (velt_vir glue/clone.rs): following std's
            // generic clones would instantiate every body of every program that clones.
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Clone),
                args,
            } => {
                if let [x] = args.as_slice() {
                    if !is_generic(self.cx, x.ty) {
                        self.needs.push((x.ty, Need::Cross(GenCopy::Clone, e.span)));
                    }
                }
            }
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::SharedNew),
                args,
            } => {
                if let [x] = args.as_slice() {
                    self.needs
                        .push((x.ty, Need::Cross(GenCopy::Shared, x.span)));
                    if let E::Closure(n) = peel(x).kind {
                        self.shared_fns.push((n, x.span));
                    }
                }
            }
            // A lock's value is used by the tasks that take the lock, each on its own thread.
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::MutexNew | Intrinsic::RwLockNew),
                args,
            } => {
                if let Some(E::Closure(n)) = args.first().map(|x| &peel(x).kind) {
                    self.shared_fns.push((*n, args[0].span));
                }
            }
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Spawn),
                args,
            } => {
                if let Some(p) = args.first() {
                    self.spawned(p);
                }
                // What the task's thread hands back: its result and the error it throws.
                if let TyKind::Promise(t, err) = self.cx.ty.kind(e.ty) {
                    let (t, err) = (*t, *err);
                    self.needs
                        .push((t, Need::Cross(GenCopy::TaskResult, e.span)));
                    // One that says nothing (`TyTable::one_error`): what the call is known to throw.
                    if self.cx.ty.table.one_error != Some(err) {
                        self.needs
                            .push((err, Need::Cross(GenCopy::TaskError, e.span)));
                    } else if let Some(p) = args.first() {
                        self.spawned.spawn(p, e.span);
                    }
                }
            }
            E::Call {
                callee: Callee::Def(m, _),
                args,
            } if self.sends.contains(m) => {
                if let Some(TyKind::Adt(_, targs)) = args.first().map(|r| self.cx.ty.kind(r.ty)) {
                    if let [t] = targs.as_slice() {
                        self.needs.push((*t, Need::Cross(GenCopy::Task, e.span)));
                    }
                }
                if let Some(a) = args.get(1) {
                    self.cross_fn(a, e.span);
                }
            }
            E::Call {
                callee: Callee::Def(d, _),
                args,
            } if self
                .cx
                .try_fn(*d)
                .is_some_and(|f| f.kind == crate::defs::FnKind::Ctor) =>
            {
                if let Some(
                    recv @ Expr {
                        kind: E::Upcast(_), ..
                    },
                ) = args.first()
                {
                    self.super_receivers.insert(recv.span);
                }
            }
            // An async closure may run as a task on another thread. A generator closure, async
            // or not, makes generators, which never leave their thread (velt_vir
            // glue/transfer.rs panics for one), so what it captures stays on this task.
            E::Closure(n) if !self.std && self.cx.fn_info(*n).is_async => {
                self.async_fns.push(*n);
            }
            E::ToDyn { expr, impl_index } => {
                if let Some(imp) = self.cx.impls.get(*impl_index as usize) {
                    self.needs.push((expr.ty, Need::Source(imp.iface)));
                    // An `unknown` is made by the `any` table: what it may hold is recorded
                    // under `unknown` too, which is what a crossing `unknown` names.
                    if let TyKind::Dyn(d, _) = self.cx.ty.kind(e.ty) {
                        if *d != imp.iface {
                            self.needs.push((expr.ty, Need::Source(*d)));
                        }
                    }
                }
            }
            // Every error is an `Error` where it is caught.
            E::Throw(x) if crate::throws::common::common().rules => {
                if let Some(base) = self.cx.prelude_adt("Error") {
                    if self.cx.class_of(x.ty).is_some_and(|(d, _)| d != base) {
                        self.needs.push((x.ty, Need::Source(base)));
                    }
                }
            }
            E::Upcast(inner) if !self.super_receivers.contains(&e.span) => {
                if let Some((base, _)) = self.cx.class_of(e.ty) {
                    if self.cx.class_of(inner.ty).is_some_and(|(d, _)| d != base) {
                        self.needs.push((inner.ty, Need::Source(base)));
                    }
                }
            }
            _ => {}
        }
    }
}

/// The function values the calls `spawn(p)` starts call through, as `spawned_calls` finds the
/// calls (a conditional's branches, a block's value).
fn spawned_callees<'e>(p: &'e Expr, out: &mut Vec<&'e Expr>) {
    match &p.kind {
        E::Call {
            callee: Callee::Indirect(f),
            ..
        } => out.push(f),
        E::If { then, els, .. } => {
            spawned_callees(then, out);
            spawned_callees(els, out);
        }
        E::Block(b) => {
            if let Some(v) = &b.value {
                spawned_callees(v, out);
            }
        }
        _ => {}
    }
}

/// `e` without the conversions, shares and transfers around it.
pub(crate) fn peel(mut e: &Expr) -> &Expr {
    loop {
        e = match &e.kind {
            E::WrapSome(x) | E::Upcast(x) | E::ToDyn { expr: x, .. } => x,
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Share | Intrinsic::Transfer),
                args,
            } if args.len() == 1 => &args[0],
            _ => return e,
        }
    }
}

/// A capture of a closure ([`captures`]).
pub(crate) type Captured = (TyId, String, Span, bool);

/// The captures of closure `n`: type, name, where the captured variable is declared, and whether
/// it is a `weak` variable (whose slot belongs to this task's weak core, whatever its type).
pub(crate) fn captures(cx: &Ctx, n: DefId) -> Vec<Captured> {
    match &cx.defs[n.0 as usize] {
        Some(Def::Fn(f)) => f
            .captures
            .iter()
            .map(|c| &f.body.locals[c.inner.0 as usize])
            .map(|l| (l.ty, l.name.clone(), l.span, l.weak))
            .collect(),
        _ => vec![],
    }
}

/// Record the crossing `what` makes of closure `n`'s capture of type `t` (at `at`); a `weak`
/// variable's is reported at once.
fn capture_crossing(
    cx: &mut Ctx,
    own: &mut Vec<(TyId, Need)>,
    (t, weak): (TyId, bool),
    what: GenCopy,
    at: Span,
) {
    match weak {
        true => {
            let d = crate::body::weak_capture_error(&what, at);
            cx.error(d);
        }
        false => own.push((t, Need::Cross(what, at))),
    }
}

fn is_generic(cx: &Ctx, t: TyId) -> bool {
    let mut ps = vec![];
    collect_params(&cx.ty, t, &mut ps);
    !ps.is_empty()
}

/// Was a crossing of this kind with a written type holding a weak collection reported where
/// it is written? (Closures are checked here only.)
fn checked_where_written(what: &GenCopy) -> bool {
    !matches!(
        what,
        GenCopy::TaskFn(_)
            | GenCopy::LockFn(_)
            | GenCopy::SharedFn(_)
            | GenCopy::TaskResult
            | GenCopy::TaskError
            | GenCopy::TaskPromise
    )
}

/// `recorded`: the crossings `ownership::check_locked` found.
pub(crate) fn check(cx: &mut Ctx, recorded: crate::ownership::WeakCrossings) {
    // In a check by units, std's code the program has: a conversion of a weak-holding class in a
    // std module the program never loads makes nothing it runs (`lazy_std::walks`).
    crate::body::lazy_std::prepare_walk(cx);
    // Each function's crossings and conversions.
    let sends = cx.channel_sends();
    let mut own: FxHashMap<DefId, Vec<(TyId, Need)>> = FxHashMap::default();
    for (d, t, what, at) in recorded {
        own.entry(d).or_default().push((t, Need::Cross(what, at)));
    }
    let (mut lock_fns, mut task_fns, mut async_fns) = (vec![], vec![], vec![]);
    let mut known: FxHashSet<Span> = FxHashSet::default();
    // Closures reached through a local bound to them, and where they cross (`known` too).
    let mut local_task_fns: Vec<(DefId, Span)> = vec![];
    let mut shared_fns = vec![];
    // In a check by units, std's code the program has (`lazy_std::walks`), asked before a
    // definition is read (reading decodes it).
    for i in crate::body::lazy_std::walked(cx, cx.defs.len()) {
        velt_common::give_up::point();
        let Some(Def::Fn(f)) = &cx.defs[i] else {
            continue;
        };
        let def = DefId(i as u32);
        let std = cx.try_fn(def).is_some_and(|fi| cx.scopes[fi.module].is_std);
        let mut found = Found {
            cx: &*cx,
            sends: &sends,
            std,
            needs: vec![],
            task_fns: vec![],
            known: vec![],
            local_fns: vec![],
            closure_locals: FxHashMap::default(),
            assigned: FxHashSet::default(),
            lock_fns: vec![],
            shared_fns: vec![],
            async_fns: vec![],
            super_receivers: FxHashSet::default(),
            promises: FxHashMap::default(),
            spawned: Default::default(),
        };
        crate::visit_ref::block(&f.body.block, &mut found);
        // A local passed to another task that is bound once to a closure and never assigned
        // (a `const`, or a `let` with no assignment; not boxed, so no closure assigns it) is
        // that closure.
        for &(l, at) in &found.local_fns {
            let local = &f.body.locals[l.0 as usize];
            if let Some(&n) = found.closure_locals.get(&l) {
                let once = !local.mutable || !found.assigned.contains(&l);
                if once && !local.boxed {
                    local_task_fns.push((n, at));
                    found.known.push(at);
                }
            }
        }
        known.extend(std::mem::take(&mut found.known));
        lock_fns.extend(std::mem::take(&mut found.lock_fns));
        task_fns.extend(std::mem::take(&mut found.task_fns));
        async_fns.extend(std::mem::take(&mut found.async_fns));
        shared_fns.extend(std::mem::take(&mut found.shared_fns));
        let (mut needs, spawned, assigned) = (found.needs, found.spawned, found.assigned);
        let errors = spawned.errors(cx, &assigned).into_iter();
        needs.extend(errors.map(|(t, at)| (t, Need::Cross(GenCopy::TaskError, at))));
        if !needs.is_empty() {
            own.entry(def).or_default().extend(needs);
        }
    }
    for n in lock_fns {
        for (t, name, at, weak) in captures(cx, n) {
            let what = GenCopy::LockCapture(name);
            capture_crossing(cx, own.entry(n).or_default(), (t, weak), what, at);
        }
    }
    for (n, at) in task_fns {
        for (t, name, _, weak) in captures(cx, n) {
            let what = GenCopy::TaskFn(name);
            capture_crossing(cx, own.entry(n).or_default(), (t, weak), what, at);
        }
    }
    // A closure found through a local is judged by its captures for locks only: its `weak`
    // captures are left to the transfer's check at run time, as before (weak_capture_transfer,
    // weak_field_transfer_closure), so those crossings are skipped below.
    let mut local_spans: FxHashSet<Span> = FxHashSet::default();
    for (n, at) in local_task_fns {
        local_spans.insert(at);
        for (t, name, _, weak) in captures(cx, n) {
            if !weak {
                let need = Need::Cross(GenCopy::TaskFn(name), at);
                own.entry(n).or_default().push((t, need));
            }
        }
    }
    for n in async_fns {
        for (t, name, at, weak) in captures(cx, n) {
            let what = GenCopy::Capture(name);
            capture_crossing(cx, own.entry(n).or_default(), (t, weak), what, at);
        }
    }
    for (n, at) in shared_fns {
        for (t, name, _, weak) in captures(cx, n) {
            let what = GenCopy::SharedFn(name);
            capture_crossing(cx, own.entry(n).or_default(), (t, weak), what, at);
        }
    }
    let crosses = own
        .values()
        .flatten()
        .any(|(_, n)| matches!(n, Need::Cross(..)));
    if !crosses {
        return;
    }
    // Concrete crossings: (where, type, how, through the call of).
    let mut concrete: Vec<(Span, TyId, GenCopy, Option<DefId>)> = vec![];
    let mut sources: Vec<(DefId, TyId)> = vec![];
    let mut generic_cross = false;
    let mut generic_sources = vec![];
    for (t, n) in own.values().flatten() {
        match (n, is_generic(cx, *t)) {
            (Need::Cross(..), true) => generic_cross = true,
            (Need::Source(d), true) => generic_sources.push(*d),
            (Need::Cross(what, at), false) => concrete.push((*at, *t, what.clone(), None)),
            (Need::Source(d), false) => sources.push((*d, *t)),
        }
    }
    // Instantiating the generic code walks every body again: only when a generic crossing, or
    // a generic conversion to an interface or class a crossing value may hold, needs it.
    if generic_cross || {
        let reach = reachable(cx, &concrete, &sources);
        generic_sources.iter().any(|d| reach.contains(d))
    } {
        instantiations(cx, &own, &mut concrete, &mut sources);
    }
    // What the crossing values may hold (`hir::Program::weak_crossed`), also behind an interface
    // or base-class value: every type converted to one that crosses.
    for &(_, t, ..) in &concrete {
        cx.note_crossing(t);
    }
    loop {
        let more: Vec<TyId> = (sources.iter())
            .filter(|(d, t)| cx.weak_crossed.contains(d) && !cx.crossing_seen.contains(t))
            .map(|&(_, t)| t)
            .collect();
        if more.is_empty() {
            break;
        }
        more.into_iter().for_each(|t| cx.note_crossing(t));
    }
    // The interfaces and classes whose values may hold a weak collection, and a class that
    // makes each one.
    // `Error` says nothing of what an error holds where every one is an `Error`: what crosses is
    // looked at when it does.
    let unsaid = match crate::throws::common::common().rules {
        true => cx.prelude_adt("Error"),
        false => None,
    };
    let mut hiding: FxHashSet<DefId> = FxHashSet::default();
    let mut why: FxHashMap<DefId, TyId> = FxHashMap::default();
    loop {
        let mut grew = false;
        for &(d, t) in &sources {
            if Some(d) != unsaid && !hiding.contains(&d) && cx.holds_weak_with(t, &hiding) {
                hiding.insert(d);
                why.insert(d, t);
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }
    concrete.sort_by_key(|(s, ..)| (s.file, s.lo, s.hi));
    crate::unshared_locks::check(cx, &concrete, &sources, &known);
    let mut reported = FxHashSet::default();
    for (at, t, what, via) in concrete {
        let written = via.is_none() && checked_where_written(&what) && cx.holds_weak(t);
        let through_local = matches!(what, GenCopy::TaskFn(_)) && local_spans.contains(&at);
        if written || through_local || !cx.holds_weak_with(t, &hiding) || !reported.insert(at) {
            continue;
        }
        // What the value hides, when it holds a weak collection only that way: the source
        // converted to the interface or class says whether that is a `weak` field.
        let source = hidden(cx, t, &hiding, &mut FxHashSet::default())
            .and_then(|h| why.get(&h).map(|&src| (h, src)));
        let fields = match source {
            Some((_, src)) => cx.holds_weak_field_only(src),
            None => cx.holds_weak_field_only(t),
        };
        let mut d = crate::body::weak_copy_error_as(cx, t, &what, at, fields);
        // The callback of a generic helper's `with` written in this call is reported itself
        // (`ownership::locked`): the same error once is enough.
        let inside = |s: Span| s.file == at.file && s.lo >= at.lo && s.hi <= at.hi;
        let again = via.is_some()
            && cx.diags.iter().any(|x| {
                x.is_error()
                    && x.message == d.message
                    && x.labels.first().is_some_and(|l| inside(l.span))
            });
        if again {
            continue;
        }
        if let Some(g) = via {
            let name = cx.fn_info(g).name.clone();
            let name = name.rsplit("::").next().unwrap_or(&name).to_string();
            d = d.with_note(format!(
                "`{name}` does this with a value of a type parameter, which this call makes `{}`",
                cx.display(t)
            ));
        }
        if let Some((h, src)) = source {
            let (hn, kind) = match (cx.iface(h), cx.adt(h)) {
                (Some(i), _) => (i.name.clone(), "an interface value"),
                (_, Some(a)) => (a.name.clone(), "a class value"),
                _ => (String::new(), "a value"),
            };
            let sn = cx.display(src);
            let held = match fields {
                true => "a `weak` field",
                false => "a weak collection",
            };
            let a = match hn.starts_with(['a', 'e', 'i', 'o', 'u', 'A', 'E', 'I', 'O', 'U']) {
                true => "an",
                false => "a",
            };
            d = d.with_note(format!(
                "{a} `{hn}` may be a `{sn}`, which holds {held}: {kind} may hold anything converted to it in the program"
            ));
        }
        cx.error(d);
    }
}

/// The interfaces and classes a value crossing threads (`concrete`) may hold, following what
/// is converted to them (`sources`).
fn reachable(
    cx: &mut Ctx,
    concrete: &[(Span, TyId, GenCopy, Option<DefId>)],
    sources: &[(DefId, TyId)],
) -> FxHashSet<DefId> {
    let mut by_target: FxHashMap<DefId, Vec<TyId>> = FxHashMap::default();
    for &(d, t) in sources {
        by_target.entry(d).or_default().push(t);
    }
    let mut out = FxHashSet::default();
    let mut seen = FxHashSet::default();
    let mut todo: Vec<TyId> = concrete.iter().map(|c| c.1).collect();
    while let Some(t) = todo.pop() {
        if !seen.insert(t) {
            continue;
        }
        let kind = cx.ty.kind(t).clone();
        if let TyKind::Adt(d, _) | TyKind::Dyn(d, _) = kind {
            if out.insert(d) {
                todo.extend(by_target.get(&d).into_iter().flatten().copied());
            }
        }
        match kind {
            TyKind::Adt(d, _) if holds_no_cause(cx, d) => {}
            TyKind::Adt(d, args) => {
                let tys: Vec<TyId> = match &cx.info[d.0 as usize] {
                    crate::defs::DefInfo::Adt(a) => a.fields.iter().map(|f| f.ty).collect(),
                    crate::defs::DefInfo::Enum(e) => e
                        .variants
                        .iter()
                        .flat_map(|v| v.payload.iter().copied())
                        .collect(),
                    _ => vec![],
                };
                todo.extend(tys.into_iter().map(|f| cx.subst(f, &args)));
            }
            k => todo.extend(crate::types::contents(&k)),
        }
    }
    out
}

/// The interface or class in `t` that hides a weak collection, if `t` holds one only that way.
fn hidden(
    cx: &mut Ctx,
    t: TyId,
    hiding: &FxHashSet<DefId>,
    seen: &mut FxHashSet<TyId>,
) -> Option<DefId> {
    if !seen.insert(t) || cx.holds_weak(t) {
        return None;
    }
    let parts: Vec<TyId> = match cx.ty.kind(t).clone() {
        TyKind::Adt(d, _) | TyKind::Dyn(d, _) if hiding.contains(&d) => return Some(d),
        TyKind::Shared(_) | TyKind::FnPtr { .. } => return None,
        TyKind::Adt(d, _) if holds_no_cause(cx, d) => return None,
        TyKind::Adt(d, args) => {
            let tys: Vec<TyId> = match &cx.info[d.0 as usize] {
                crate::defs::DefInfo::Adt(a) => a.fields.iter().map(|f| f.ty).collect(),
                crate::defs::DefInfo::Enum(e) => e
                    .variants
                    .iter()
                    .flat_map(|v| v.payload.iter().copied())
                    .collect(),
                _ => vec![],
            };
            tys.into_iter().map(|f| cx.subst(f, &args)).collect()
        }
        k => crate::types::contents(&k),
    };
    parts.into_iter().find_map(|p| hidden(cx, p, hiding, seen))
}

/// A type to check, with the call that instantiated it.
type Req = ((TyId, Need), Option<(Span, DefId)>);

/// The generic crossings and conversions of `own`, instantiated at every call (module docs):
/// the concrete ones are added to `concrete` (with the call) and `sources`.
fn instantiations(
    cx: &mut Ctx,
    own: &FxHashMap<DefId, Vec<(TyId, Need)>>,
    concrete: &mut Vec<(Span, TyId, GenCopy, Option<DefId>)>,
    sources: &mut Vec<(DefId, TyId)>,
) {
    let mut facts = crate::promise_copies::collect(cx);
    let mut dispatch = Dispatch::default();
    for (_, fx) in &mut facts {
        for (t, span) in std::mem::take(&mut fx.dispatch) {
            for (m, args) in dispatch.targets(cx, t) {
                fx.dyn_calls.push((m, args, span));
            }
        }
    }
    let reads = facts.iter().enumerate().flat_map(|(i, (_, fx))| {
        let calls = fx.calls.iter().chain(&fx.dyn_calls).map(|(d, _, _)| *d);
        calls
            .chain(fx.closures.iter().copied())
            .map(move |d| (i, d))
    });
    let mut rounds = Rounds::new(facts.len(), reads);
    let mut needs: FxHashMap<DefId, Vec<(TyId, Need, u64)>> = FxHashMap::default();
    let mut found_at: FxHashSet<(Span, TyId, Need)> = FxHashSet::default();
    while let Some(i) = rounds.pop() {
        let (f, fx) = &facts[i];
        // With guard bits (`inst_sites::carry_guard`).
        let mut reqs: Vec<(Req, u64)> = own
            .get(f)
            .into_iter()
            .flatten()
            .map(|n| ((n.clone(), None), 0))
            .collect();
        for ((d, targs, span), site) in fx.calls.iter().zip(&fx.guards) {
            for (t, n, need) in needs.get(d).into_iter().flatten() {
                if let Some(g) = carry_guard(cx, *need, targs, *site) {
                    reqs.push((((cx.subst(*t, targs), n.clone()), Some((*span, *d))), g));
                }
            }
        }
        for (m, args, span) in &fx.dyn_calls {
            for (t, n, need) in needs.get(m).into_iter().flatten() {
                let Some(g) = carry_guard(cx, *need, args, 0) else {
                    continue;
                };
                if let Some(t) = instantiate(cx, *t, args) {
                    reqs.push((((t, n.clone()), Some((*span, *m))), g));
                }
            }
        }
        for c in &fx.closures {
            for (t, n, need) in needs.get(c).into_iter().flatten() {
                reqs.push((((*t, n.clone()), None), *need));
            }
        }
        let mut grew = false;
        for (((t, n), at), guard) in reqs {
            if is_generic(cx, t) {
                let ns = needs.entry(*f).or_default();
                if !ns.contains(&(t, n.clone(), guard)) {
                    ns.push((t, n, guard));
                    grew = true;
                }
            } else if let Some((span, callee)) = at {
                if !found_at.insert((span, t, n.clone())) {
                    continue;
                }
                match n {
                    Need::Cross(what, _) => concrete.push((span, t, what, Some(callee))),
                    Need::Source(d) => sources.push((d, t)),
                }
            }
        }
        if grew {
            rounds.changed(*f);
        }
    }
}
