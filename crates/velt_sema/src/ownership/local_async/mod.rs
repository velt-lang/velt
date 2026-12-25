//! Local async closures (#208, https://veltlang.com/docs/reference/functions/ "Captures"): an async closure that
//! never reaches a thread boundary captures like a sync closure, so it may modify what it
//! captured and the enclosing code may assign the variables it captured, as in JavaScript.
//!
//! Every call of an async closure is a started promise on the caller's task, which never runs
//! at the same time as the task's other code. What makes sharing unsafe is another thread: a
//! spawned task, a `shared(...)` value, a channel, or a
//! promise settled for another task. An async closure is **non-local** when its value may
//! reach one of them ([`graph`]):
//! - spawned: a spawned closure literal (`spawn(async () => …)`), the callee of a spawned call
//!   (`spawn(f())`), an argument of one (`spawn(run(f))`) or what the spawned function returns;
//! - the argument of `shared(...)` or `new Mutex(...)`, a channel send, a value settling a
//!   promise (`Intrinsic::Transfer`);
//! - through locals, parameters (from every direct caller), return values, and the captures of
//!   a closure that is itself non-local;
//! - through the heap, by type ([`types`]): a closure stored in a field, element or map value,
//!   or passed to an unknown callee (a function value, an interface method or an overridden
//!   method, which may keep it), is non-local when a value crossing a boundary has a type
//!   reaching a function type of the same shape; for a field of a function type, only when it is
//!   stored in that field (`Node::FnField`, #6013);
//! - an argument of a call through a function value that may be a closure whose parameter
//!   crosses (`resolve(x)`), matched by type in each instantiation of the closure's function,
//!   except a closure held only in locals, which is the callee only of the calls its value
//!   reaches ([`call_sites`]). A generic function declared in the program that nothing calls
//!   or uses as a value has no instantiation, so its closures cross nothing; a generic closure
//!   (`<T>(x: T) => …`, and the wrapper made for a generic function used as a generic value,
//!   `const mk = relay`) is called through dispatch, which names no type arguments, so its
//!   closures match by the generic type.
//!
//! An unknown callee is not a boundary itself (#2726): its call runs on this task. A callback it
//! keeps and later runs on another thread gets there through a boundary (a spawn, a channel, a
//! settled promise, `shared(...)`), whose transfer copies what is still shared (the task-creation
//! rule, docs/internals/design/semantics.md "Threads"). A value of unknown origin keeps the
//! type it had where it flowed in, so a generic parameter that crosses brings its callers'
//! concrete types. A boundary inside a library (std, a package) reaches the program's closures
//! only through values the program hands to the library ([`heap_reaches`]): the types of what
//! the library itself makes and sends to another thread stand for the library's own closures.
//!
//! A local async closure (`FnDef::shares_captures`) shares its by-value captures with each call
//! (lowering's `take_capture`) and its assigned captured variables live in cells
//! (`crate::moves`, like a generator closure's). A non-local one keeps today's rules: each call
//! copies what it captured, and modifying a capture is an error naming the boundary.
//!
//! The run time covers paths the analysis does not follow: a closure environment, and a
//! captured variable's cell, that are still shared when they cross are copied (velt_vir
//! glue/transfer_env.rs), and a local closure that becomes callable from several threads at
//! once panics in the many-threads check (glue/many.rs).
//!
//! What a value of a dynamic type the program threw or rejected with holds (`catch (e)`, the
//! error of a `Promise<T, any>`) is one of them: followed here it would be every value the program
//! throws anywhere. A closure in it that changes what it captured (`Program::closure_changes`,
//! record.rs) is reported where it crosses, when the task that made it still holds it or the
//! variable (glue/closure_left.rs).

mod as_error;
mod call_sites;
mod callbacks;
mod change_messages;
mod changes;
mod containers;
mod dyn_fields;
mod events;
mod fed;
mod from_std;
mod generic_closures;
mod gives;
mod graph;
mod holds;
mod instances;
mod keyed;
mod labels;
mod leftovers;
mod module_installs;
mod reach;
mod readers;
mod record;
mod reports;
mod rest_branches;
mod settles;
mod spawned;
pub(in crate::ownership) mod targets;
pub(crate) mod trace;
mod types;
mod unknown_callees;
mod untyped_calls;
mod values;
mod views;
mod why;
mod worker_awaits;
mod worker_callbacks;
mod worker_caught;
mod worker_held;
mod worker_implicit;
mod worker_late;
mod worker_places;
mod worker_roots;
mod worker_uses;
mod worker_writes;

pub(crate) use keyed::components;
pub(super) use types::subclass_map;
pub(crate) use types::subclasses_from;

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;
use crate::hir::{Def, DefId, TyId, TyKind};

use graph::{Boundary, Graph, Node, Why, CROSSES, STORED};
use instances::{class_insts, instances, method_class};
pub(in crate::ownership::local_async) use labels::{reaches, with_why};
use reports::{report_atomics, report_generators, report_mutated};
use why::heap_reaches;

pub(crate) use changes::check_crossing_changes;
pub(crate) use record::record_changed_captures;
pub(crate) use spawned::{check_changes_after_handover, check_spawned_changes};
pub(crate) use worker_roots::app_props;

/// A callback that a library runs on other threads: the closure, and where (with the label) the
/// program hands it to the library.
#[derive(Clone)]
pub(crate) struct Crossing {
    pub closure: DefId,
    pub at: velt_common::Span,
    pub label: String,
    /// Where the closure was made a dynamic value, when that is why it crosses (`Why::made_dyn`).
    pub made_dyn: Option<velt_common::Span>,
    /// What to say of the value std gave that may hold it ([`labels::given`]).
    pub given: Option<String>,
    /// It is installed on the workers (`Boundary::Install`, #5224): each worker runs its own copy.
    pub installed: bool,
    /// A closure the program keeps, which the code on the workers may find (`worker_held`): the
    /// captures that code made itself.
    pub held: Option<Vec<crate::hir::LocalId>>,
}

/// A call that installs values on the workers.
#[derive(Clone)]
pub(crate) struct ValueInstall {
    pub at: velt_common::Span,
    /// The types of what it installs beside functions it names (`super::module_installs`).
    pub types: Vec<crate::hir::TyId>,
    /// No function the program installs there is known (`installOnWorkers(new App())`).
    pub object: bool,
    /// The closure of a package's own that is installed there; `types` are those of what it
    /// captured.
    pub package: Option<crate::hir::DefId>,
}

/// Decide which async closures are local, mark them (`FnDef::shares_captures`), and report the
/// non-local ones that modify a captured variable.
pub(crate) fn infer_local_async(cx: &mut Ctx) {
    leftovers::std_then_program(cx, infer_local_async_walked);
}

/// [`infer_local_async`] over the std code the program has.
fn infer_local_async_walked(cx: &mut Ctx) {
    crate::body::lazy_std::prepare_walk(cx);
    cx.crossing_callbacks.clear();
    cx.value_installs.clear();
    cx.in_shared.clear();
    let mut g = graph::build(cx);
    // The classes below each class, for the heap rule's walk of crossing types.
    let below = types::subclass_map(cx);
    graph::finish_fn_fields(cx, &mut g, &below);
    let g = g;
    trace::begin();
    let mut p = Propagation::new(cx, &g);
    for (t, w) in &g.roots {
        trace::root(None, *t, w, || {
            "a value of unknown origin at the boundary".into()
        });
        if types::dynamic_root(cx, *t) {
            trace::dynamic(None, w, || {
                format!("a `{}` of unknown origin at the boundary", cx.display(*t))
            });
        }
    }
    for (f, t, w) in &g.generic_roots {
        let _ = (f, t, w);
    }
    p.error_ty = as_error::class(cx);
    for &(n, f, why) in &g.seeds {
        trace::next(None, || "goes straight to the boundary".into());
        p.set(n, f, why);
    }
    // The values that settle promises: each crosses once its `transfer` may run off its task.
    let openers = settles::openers(cx, &g);
    let mut settled = vec![false; g.settles.len()];
    let mut untyped = untyped_calls::Untyped::default();
    settles::open(&g, &openers, &mut settled, &mut p);
    let mut seen = FxHashMap::default();
    let mut fns: FxHashMap<TyId, Why> = FxHashMap::default();
    let mut rooted = 0;
    let mut resolved = 0;
    let mut dyn_done = 0;
    // The types a stored closure literal's type has in its function's instantiations, by the
    // function and the type.
    let mut lit_insts: FxHashMap<(DefId, TyId), Vec<TyId>> = FxHashMap::default();
    loop {
        p.run(cx, &g);
        resolve_hits(cx, &g, &mut p, &mut resolved);
        let mut dynamic = types::Dynamic::with_fn_fields();
        let roots = &p.roots[rooted..];
        types::crossing_fns(cx, roots, &below, &mut seen, &mut fns, &mut dynamic);
        rooted = p.roots.len();
        let mut changed = p.cross_fn_fields(cx, &g, &mut fns, &mut dynamic);
        changed |= p.cross_fields(cx, &g, &below, dynamic);
        for (n, node) in g.nodes.iter().enumerate() {
            let Node::Lit(c) = *node else { continue };
            let known = p.why[n].filter(|_| p.flags[n] & CROSSES != 0);
            // A sync closure is matched the same strict way as a wrapper (below): `resolve`'s
            // `(T) => void` stands for no sync callback the user stores.
            let sync = matches!(&cx.defs[c.0 as usize], Some(Def::Fn(f)) if !f.is_async);
            if !Why::sought(known, p.flags[n] & STORED != 0, sync) {
                continue;
            }
            // A callback wrapper of an async closure (`body/expr/callback.rs`) is matched by the
            // async closure's type, or by its own type only where nothing generic stands for it:
            // `input.onChange = async (v) => …` in a `(v: string) => void` field is not the
            // prelude's `resolve`, a `(T) => void`, but is any `(v: string) => void` that crosses.
            let wrapped = cx.callback_wrappers.get(&c).copied();
            // A closure of a generic function's type (std's `uncaughtGet`, a `() => V`) is what
            // that type is in the function's instantiations (`() => number` from a getter), which
            // a `() => void` can't hold; one still generic matches anything, as before.
            let lit = g.tys[n];
            // The crossing types the literal's own type matches. One of its instantiations can
            // match only these: a type parameter matches anything.
            let mut found: Vec<(TyId, Why)> = (fns.iter())
                .filter(|(t, w)| heap_reaches(cx, w, c) && lit_matches(cx, wrapped, sync, lit, **t))
                .map(|(t, w)| (*t, *w))
                .collect();
            // A literal of a generic function's type (std's `uncaughtGet`, a `() => V`) is what
            // that type is in the function's instantiations (`() => number` from a getter), which a
            // `() => void` can't hold. Looked up once per function and type, and only when its own
            // type matched something. A library function no call instantiates (a method reached
            // only through an interface) gives none, and its generic type matches as before.
            if !found.is_empty() && types::mentions_param(cx, lit) {
                let key = (outermost(&g, c), lit);
                if let std::collections::hash_map::Entry::Vacant(e) = lit_insts.entry(key) {
                    let mut insts = instances(cx, &g, c, lit);
                    if insts.is_empty() {
                        insts.push(lit);
                    }
                    e.insert(insts);
                }
                let lits = &lit_insts[&key];
                found.retain(|(t, _)| lits.iter().any(|l| lit_matches(cx, wrapped, sync, *l, *t)));
            }
            // Several crossing types may match: report one in user code, the earliest.
            // A crossing parameter of a generic type (`Graph::wild`) may carry any closure.
            let wild = p.wild.iter().filter(|w| heap_reaches(cx, w, c)).copied();
            let why = (found.into_iter().map(|(_, w)| w))
                .chain(wild)
                .min_by_key(|w| w.rank(cx));
            let better = |w: &Why| known.is_none_or(|old| w.replaces(&old));
            if let Some(w) = why.filter(better) {
                trace::by_type(cx, &w);
                p.set(n, CROSSES, Some(w));
                changed = true;
            }
        }
        changed |= call_sites::crossing_params(cx, &g, &mut p);
        changed |= untyped.crossing_args(cx, &g, &mut p, &below);
        changed |= settles::open(&g, &openers, &mut settled, &mut p);
        if changed {
            continue;
        }
        // Once nothing else changes: the untraced inputs of the conversions that cross
        // (`Propagation::untraced`), resolved by their types. After the program's flow, so that a
        // value it reaches by a direct path keeps that reason.
        if !p.untraced.is_empty() {
            let queued = std::mem::take(&mut p.untraced);
            p.hits.extend(queued);
            continue;
        }
        // Once nothing else changes: a crossing value of a dynamic type takes what was made
        // dynamic with it (#2865). Last, so that a value that crosses by a more direct path keeps
        // that reason (a node keeps the first one it gets).
        loop {
            let more = p.cross_made(cx, &g, &mut dyn_done);
            if !more {
                break;
            }
            changed = true;
            p.run(cx, &g);
            resolve_hits(cx, &g, &mut p, &mut resolved);
        }
        if !changed {
            break;
        }
    }
    trace::end(cx, &g, &p);
    record::record_closure_changes(cx, &g, &p.flags, !p.thrown.is_empty());
    let reported = callbacks::check_crossing_callbacks(cx, &g, &p.flags);
    for &c in &g.skipped {
        finish(cx, c, true, None);
    }
    for (n, node) in g.nodes.iter().enumerate() {
        let Node::Lit(c) = *node else { continue };
        let why = p.why[n];
        let local = p.flags[n] & CROSSES == 0;
        finish(cx, c, local, why);
        // A standard-library function that runs it on other threads: spawns it, from the user's
        // call (`serve`'s handler). A sync closure sent on a channel runs on the receiving task, on
        // a copy of what it captured, so a change it makes would be lost (#2772). One the program
        // spawns itself runs on its own copy, as documented; a promise it settles may be awaited on
        // its own task, where the change is kept, so settling isn't reported either.
        let sync =
            matches!(&cx.defs[c.0 as usize], Some(Def::Fn(f)) if !f.is_async && !f.is_generator);
        let handed = |w: &Why| w.hands_over() && (sync || w.boundary != Boundary::Channel);
        let to_std = (p.why[n]).filter(|w| p.flags[n] & CROSSES != 0 && handed(w));
        if let (Some(w), false) = (to_std, reported.contains(&c)) {
            crossing_sync(cx, c, Some(w));
        }
        // Followed to `shared(...)` by flow: every thread holding it calls it, each call on a copy of
        // what it captured, so a change would be lost. A match by function type alone isn't enough
        // to refuse a closure that may never get there: the many-threads check's strict walk panics
        // on the exact closure if it does. A `Mutex` around it runs the calls one at a time.
        let in_shared = p.shared[n].filter(|_| p.flags[n] & CROSSES != 0);
        if let Some(w) = in_shared {
            cx.in_shared.push(c);
            crossing_sync(cx, c, Some(w));
            if !cx.callback_wrappers.contains_key(&c)
                && !cx.try_fn(c).is_some_and(|i| cx.scopes[i.module].is_library)
            {
                let label = reaches(cx, &w);
                cx.crossing_callbacks.push(Crossing {
                    closure: c,
                    at: w.span,
                    label,
                    made_dyn: w.made_dyn.map(|(s, _)| s),
                    given: labels::given(cx, &w),
                    installed: false,
                    held: None,
                });
            }
        }
        if let Some(w) = to_std {
            // A library's spawn runs it on other threads, each with a copy: a captured resource
            // without `clone()` can't be copied. A channel or a promise hands one copy over, which
            // the transfer checks at run time.
            if (w.in_library && w.boundary == Boundary::Spawn) || w.boundary == Boundary::Install {
                let copied = match w.boundary {
                    Boundary::Install => {
                        crate::ownership::Copied::Installed(w.span, reaches(cx, &w))
                    }
                    _ => crate::ownership::Copied::Crossing(w.span, reaches(cx, &w)),
                };
                crate::ownership::check_copied_closure(cx, c, &copied);
            }
            // Changes through calls are known once mutation inference ran (`changes`).
            // A callback wrapper the compiler made around an async closure (`body/expr/callback.rs`)
            // is checked through that closure.
            let wrapper = cx.callback_wrappers.contains_key(&c);
            if !wrapper && !cx.try_fn(c).is_some_and(|i| cx.scopes[i.module].is_library) {
                let label = reaches(cx, &w);
                cx.crossing_callbacks.push(Crossing {
                    closure: c,
                    at: w.span,
                    label,
                    made_dyn: w.made_dyn.map(|(s, _)| s),
                    given: labels::given(cx, &w),
                    installed: w.boundary == Boundary::Install,
                    held: None,
                });
            }
        }
    }
    let (installs, values) = module_installs::named_installs(cx, &g, &p);
    cx.crossing_callbacks.extend(installs);
    cx.value_installs = values;
    let held = worker_held::held(cx, &g, &p.flags, &reported);
    cx.crossing_callbacks.extend(held);
}

/// May closure literal `l` (its type, or one of its instantiations) be a value of crossing function
/// type `t`? A callback wrapper of an async closure (`body/expr/callback.rs`) is matched by the
/// async closure's type `wrapped`, or by its own only where nothing generic stands for it; a sync
/// closure the same strict way (`resolve`'s `(T) => void` stands for no sync callback the user
/// stores).
fn lit_matches(cx: &Ctx, wrapped: Option<TyId>, sync: bool, l: TyId, t: TyId) -> bool {
    match wrapped {
        Some(inner) => {
            types::may_be(cx, inner, t)
                || (!types::mentions_param(cx, t) && types::may_be(cx, l, t))
        }
        None if sync => !types::mentions_param(cx, t) && types::may_be(cx, l, t),
        None => types::may_be(cx, l, t),
    }
}

/// The crossing values of a generic type found since `done` (`Graph::wild`, `Graph::generic_roots`):
/// each carries
/// what its type is in the instantiations of its function, a crossing type for the heap rule
/// (a closure in `Job[]` or `Box<Job>` too). The type in an instantiation that is unknown (no
/// call gives the type arguments) stays generic, and the parameter may carry any closure.
fn resolve_hits(cx: &mut Ctx, g: &Graph, p: &mut Propagation, done: &mut usize) {
    while let Some(&(f, ty, w)) = p.hits.get(*done) {
        *done += 1;
        // A method a dispatched call may reach has instantiations no direct call shows (a
        // `Runner<FnTask>` holding an `Sp<FnTask>`). Its class's type parameters are what every
        // `new` of the class, and every subclass's `extends`, gives them ([`class_insts`]); its own
        // type parameters (`run<U>`), which a dispatched call may give anything, and a class whose
        // objects come from nowhere the graph shows, let the value carry any closure.
        let owner = outermost(g, f);
        if g.dispatched.binary_search_by_key(&owner.0, |d| d.0).is_ok() {
            let insts = match method_class(cx, owner) {
                Some((_, own)) if types::mentions_param_from(cx, ty, own) => None,
                Some((class, _)) => class_insts(cx, g, class, 0),
                None => None,
            };
            match insts {
                Some(sites) => {
                    for (caller, targs) in sites {
                        let t = cx.subst(ty, &targs);
                        for t in instances(cx, g, caller, t) {
                            trace::instance(cx, f, ty, t, &w, true);
                            trace::instance(cx, f, ty, t, &w, false);
                            push_instance(cx, p, t, w);
                        }
                    }
                    continue;
                }
                None => p.push_wild(w),
            }
        }
        for t in instances(cx, g, f, ty) {
            if !types::mentions_param(cx, t) {
                if types::mentions_dynamic(cx, t) {
                    trace::instance(cx, f, ty, t, &w, true);
                }
                trace::instance(cx, f, ty, t, &w, false);
            }
            push_instance(cx, p, t, w);
        }
    }
}

/// What a crossing value of type `t` (an instantiation of a generic one) carries: `t` itself,
/// for the heap rule, any closure when `t` is still generic, and what the program made dynamic
/// when `t` mentions a dynamic type.
fn push_instance(cx: &Ctx, p: &mut Propagation, t: TyId, w: Why) {
    let Some(w) = as_error::at_type(cx, t, w) else {
        return;
    };
    if types::throws_dynamic(cx, t) {
        p.thrown.push(w);
    }
    // A type parameter may hold any closure; a dynamic type (`unknown`, `any`, `object`,
    // `Function`) what the program made dynamic (#2865: `keepAndSpawn<unknown>(job)`).
    if types::mentions_param(cx, t) {
        // Its type, a type parameter, says nothing to the reader: the label names the boundary.
        p.push_wild(w);
    } else if types::is_dynamic(cx, t) && matches!(w.made_dyn, Some((_, None))) {
        // Thrown again, what a `catch` took (std's report of an uncaught error): a value the
        // program threw.
        p.thrown.push(w);
    } else if types::mentions_dynamic(cx, t) {
        // A dynamic type holds what the program made dynamic (`Graph::dynamic`), not every type
        // and closure there is; the rest of the type (`Box<unknown>`) is as any other. A bare
        // `unknown` or `any` has no rest: as a heap root it would reach every type there is.
        p.dynamic.push(w);
        if !types::is_dynamic(cx, t) {
            p.roots.push((t, w));
        }
    } else {
        p.roots.push((t, w));
    }
}

/// The function that closure `c` is written in, outside every closure (`c` itself if it is no
/// closure).
fn outermost(g: &Graph, mut c: DefId) -> DefId {
    let mut hops = 0;
    while let (Some(&p), true) = (g.parent.get(&c), hops < 64) {
        c = p;
        hops += 1;
    }
    c
}

/// A sync closure handed to a standard-library function that runs it on other threads (a
/// server's handler: a copy on each connection's task) would change only those copies of what it
/// captured, out of sight, so modifying a capture is an error there, as for an async closure. A
/// closure the program hands to `spawn` itself is copied for the task with what it captures, as
/// https://veltlang.com/docs/reference/async/ says, and may change its copy. A library's closures (std's, a
/// package's) are not the program's to change.
fn crossing_sync(cx: &mut Ctx, c: DefId, why: Option<Why>) {
    let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] else {
        return;
    };
    if f.is_async || f.is_generator || cx.try_fn(c).is_some_and(|i| cx.scopes[i.module].is_library)
    {
        return;
    }
    count_through(cx, c, why);
    report_mutated(cx, c, why, "closure");
}

/// Counts what closure `c` changes through the closures it captured with what it changes itself,
/// at a boundary in the program. What a library runs on other threads has its own check, which
/// names the call (`callbacks`).
fn count_through(cx: &mut Ctx, c: DefId, why: Option<Why>) {
    if why.is_some_and(|w| !w.in_library) {
        let info = cx.fn_info_mut(c);
        let through = std::mem::take(&mut info.mutated_through);
        info.mutated_captures.extend(through);
    }
}

/// Record what was decided for async closure `c`.
fn finish(cx: &mut Ctx, c: DefId, local: bool, why: Option<Why>) {
    let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] else {
        return;
    };
    let (generator, ret, shares) = (f.is_generator, f.ret, f.shares_captures);
    if !f.is_async || generator {
        // A plain closure whose promise leaves its task (`const go = () => work(c)` with
        // `spawn(go())`): the promise holds what the closure passed on from its captures.
        if !local && !generator && matches!(cx.ty.kind(ret), TyKind::Promise(..)) {
            report_atomics(cx, c, why, true);
        }
        return;
    }
    if local {
        // Already set (std's closures, in a later unit): nothing to write.
        if !shares {
            if let Some(Def::Fn(f)) = &mut cx.defs[c.0 as usize] {
                f.shares_captures = true;
            }
        }
        return;
    }
    count_through(cx, c, why);
    report_mutated(cx, c, why, "async closure");
    report_generators(cx, c, why);
    report_atomics(cx, c, why, false);
}

/// In [`Propagation::work`]: a node that crosses already reaches `shared(...)` too.
const SHARED_WALK: u8 = 8;

/// Flags of every node, with why `CROSSES` was set, propagated from a
/// node to the nodes its values come from.
struct Propagation {
    flags: Vec<u8>,
    why: Vec<Option<Why>>,
    /// How a crossing node is followed by flow to a function in `shared(...)`, if it is, whichever
    /// boundary came first: a sync closure may change its copy when spawned, and not there.
    shared: Vec<Option<Why>>,
    work: Vec<(usize, u8)>,
    roots: Vec<(TyId, Why)>,
    /// Why a crossing local of a generic type, with no known instantiation, crosses: it may carry
    /// any closure (`Graph::wild`).
    wild: Vec<Why>,
    /// Crossing values of a generic type (`Graph::wild` locals, `Graph::generic_roots`): the
    /// function, the type and why, to resolve through the function's instantiations
    /// ([`resolve_hits`]).
    hits: Vec<(DefId, TyId, Why)>,
    /// The class `Error`, in a program that has it (`as_error`).
    error_ty: Option<TyId>,
    /// Why a crossing value of a dynamic type crosses: what the program made dynamic crosses with
    /// it (`Graph::dynamic`).
    dynamic: Vec<Why>,
    /// Why a value crosses whose type throws or rejects with a dynamic type: anything the program
    /// throws may cross with it, which the run time looks at (module docs).
    thrown: Vec<Why>,
    /// The untraced inputs of conversions that cross (`DynConv::untraced`), as `hits`, queued
    /// until the program's flow is done.
    untraced: Vec<(DefId, TyId, Why)>,
    /// How many times a node started to cross or got a shallower reason, and how many when
    /// `call_sites::crossing_params` last looked: it has nothing new to match while that stays.
    crossing: usize,
    params_seen: Option<usize>,
    /// For `call_sites::crossing_results`: the results and flags handled, each call's `Ret`
    /// targets, the call by its callee node, and the function values with their types.
    results_done: rustc_hash::FxHashSet<(usize, u8, bool)>,
    result_targets: FxHashMap<usize, Vec<usize>>,
    call_of: FxHashMap<usize, usize>,
    fn_values_all: Option<Vec<(DefId, TyId)>>,
    /// The value type of each closure with no literal node (`call_sites::crossing_params`).
    unseen_types: FxHashMap<DefId, TyId>,
    /// Each closure literal's `Ret`, types and reached callees (`call_sites::lit_targets`).
    lit_targets: Option<call_sites::LitTargets>,
    /// What the containers of dynamic values hold, and the local ones that cross (#4713).
    containers: Option<containers::Containers>,
    sent: Vec<(usize, Why)>,
    /// Crossing nodes that get an element of a container (`Graph::reads`).
    reads: Vec<(usize, Why)>,
    /// The arguments std passes to crossing parameters, by both nodes (`from_std`).
    passed: rustc_hash::FxHashSet<(usize, usize, bool)>,
}

impl Propagation {
    fn new(cx: &Ctx, g: &Graph) -> Self {
        // A value of unknown origin that crosses where it is read (`Graph::roots`) and is of a
        // dynamic type holds what was made dynamic.
        let dynamic = (g.roots.iter())
            .filter(|(t, _)| types::dynamic_root(cx, *t))
            .map(|&(_, w)| w)
            .collect();
        let thrown = (g.roots.iter())
            .filter(|(t, _)| types::throws_dynamic(cx, *t))
            .map(|&(_, w)| w)
            .collect();
        Propagation {
            flags: vec![0; g.nodes.len()],
            why: vec![None; g.nodes.len()],
            shared: vec![None; g.nodes.len()],
            work: vec![],
            roots: g.roots.clone(),
            wild: vec![],
            hits: g.generic_roots.clone(),
            error_ty: None,
            dynamic,
            thrown,
            untraced: vec![],
            crossing: 0,
            params_seen: None,
            results_done: Default::default(),
            result_targets: FxHashMap::default(),
            call_of: FxHashMap::default(),
            fn_values_all: None,
            unseen_types: FxHashMap::default(),
            lit_targets: None,
            containers: None,
            sent: vec![],
            reads: vec![],
            passed: Default::default(),
        }
    }

    /// Node `n` gets flag `f`, with all it holds.
    fn set(&mut self, n: usize, f: u8, why: Option<Why>) {
        self.put(n, f, why.map(|w| Why { error: false, ..w }));
    }

    /// [`Self::set`], or as an error alone (`Why::error`).
    fn put(&mut self, n: usize, f: u8, why: Option<Why>) {
        if let (CROSSES, Some(w), None) = (f, why, self.shared[n]) {
            if w.boundary == Boundary::Shared && w.via.is_none() && !w.in_value {
                self.shared[n] = Some(w);
                if self.flags[n] & CROSSES != 0 {
                    self.work.push((n, SHARED_WALK));
                }
            }
        }
        if self.flags[n] & f != 0 {
            // A path fewer calls deep inside a library replaces a deeper one: only a path at the
            // library's own level may leave it for the program (`Why::step`).
            if f != CROSSES {
                return;
            }
            if let (Some(old), Some(new)) = (self.why[n], why) {
                if new.error && !old.error {
                    return;
                }
                // So does one that hands the value over a reason that doesn't (`Why::hands_over`).
                let handed = new.replaces(&old);
                let whole = old.error && !new.error;
                if whole || handed || old.library && new.library && new.depth < old.depth {
                    self.why[n] = Some(new);
                    trace::put(n, Some(new));
                    self.work.push((n, f));
                    // A shallower reason may step out of the library where the deeper one
                    // didn't (`Why::step`): `call_sites::crossing_params` has something new.
                    self.crossing += 1;
                }
            }
            return;
        }
        self.flags[n] |= f;
        if f == CROSSES {
            self.why[n] = why;
            trace::put(n, why);
            self.crossing += 1;
        }
        self.work.push((n, f));
    }

    fn run(&mut self, cx: &Ctx, g: &Graph) {
        while let Some((n, f)) = self.work.pop() {
            let why = match f {
                CROSSES => self.why[n],
                SHARED_WALK => self.shared[n],
                _ => None,
            };
            // The walk for `shared(...)` goes where a crossing goes, with that reason.
            let f = match f {
                SHARED_WALK => CROSSES,
                f => f,
            };
            if let Some(w) = why {
                self.root(cx, g, n, f, w);
            }
            for &(m, site) in &g.srcs[n] {
                match why {
                    Some(w) => {
                        if let Some(w) = w.step(matches!(g.nodes[m], Node::Ret(_)), site) {
                            trace::next(Some(n), || match site {
                                Some((s, _)) => {
                                    format!("is passed by the call at {} to", trace::place(cx, s))
                                }
                                None => "flows into".into(),
                            });
                            match f {
                                CROSSES => {
                                    self.flow(cx, g, m, Some(n), w, site.is_some());
                                }
                                _ => self.set(m, f, Some(w)),
                            }
                        }
                    }
                    None => self.set(m, f, None),
                }
            }
            // A closure that leaves (or may) takes what it captured with it.
            if f != STORED {
                if let Some(caps) = g.captures.get(&n) {
                    for &i in caps {
                        trace::next(Some(n), || "is captured by the crossing".into());
                        self.set(i, f, why);
                    }
                }
            }
        }
    }

    /// A crossing node's value takes what it reaches with it: its type is a root of the
    /// type-based part. A function value of known origin is followed by the graph instead.
    fn root(&mut self, cx: &Ctx, g: &Graph, n: usize, f: u8, w: Why) {
        // An installed value is copied once for each worker, with what it reaches: no other
        // thread shares it, so the types it reaches stay where they are (#5224).
        if w.boundary == Boundary::Install {
            return;
        }
        let ty = g.tys[n];
        // One read from fields that hold only what the graph traces crosses with those (#6013).
        let by_field = f == CROSSES && !w.library && !g.fn_fields.open_node(n);
        if by_field && !w.error {
            self.cross_read_fields(g, n, w);
        }
        let known = |t| types::fn_like(cx, t) && (by_field || !g.unknown[n]);
        let rooted = f == CROSSES && !known(ty);
        // A value of a generic type the program passed straight into std (`Promise.resolve(gs[0])`)
        // is resolved through the program function's instantiations (#2768).
        if f == CROSSES {
            for &(d, t, site) in g.std_inflows.get(&n).into_iter().flatten() {
                // The program's call hands the value to std: the reason is that call's (#4687).
                if let Some(w) = w.step(false, site) {
                    trace::hit(n, d, t, &w);
                    self.hits.push((d, t, w));
                }
            }
        }
        // Only a value of unknown origin (a read, or what one fed) or fed by std (`Graph::std_fed`):
        // one the program's own flow feeds, such as a parameter of a function it calls, crosses
        // where its values come from instead.
        if let (true, Node::Local(d, _) | Node::Ret(d)) = (
            rooted
                && (g.unknown[n] || g.std_fed.binary_search(&n).is_ok())
                && g.wild.binary_search(&n).is_ok(),
            g.nodes[n],
        ) {
            trace::hit(n, d, ty, &w);
            self.hits.push((d, ty, w));
        }
        if rooted && !matches!(g.nodes[n], Node::Lit(_)) {
            trace::root(Some(n), ty, &w, || "held by".into());
            self.roots.push((ty, w));
        }
        if let (CROSSES, Node::Dyn(k)) = (f, g.nodes[n]) {
            let d = g.dynamic[k as usize];
            // What the graph can't trace into the conversion (`DynConv::untraced`) is resolved by
            // its type, as a generic value is: `KEPT.push(x)` with `x: T` in a generic closure
            // instantiated with `Job` carries a `Job`. Whatever the conversion crosses for, once
            // the program's flow is done (`Propagation::untraced`).
            if d.untraced {
                let w = match w.made_dyn {
                    Some(_) => w,
                    None => Why {
                        via: None,
                        made_dyn: Some((d.span, d.ty)),
                        ..w
                    },
                };
                trace::hit(n, d.owner, d.from, &w);
                self.untraced.push((d.owner, d.from, w));
            }
            // A dynamic value made from what a function value returned: the function crosses
            // with it.
            for &c in g.dyn_callee.get(&n).into_iter().flatten() {
                trace::next(Some(n), || "returned the crossing".into());
                self.set(c, CROSSES, Some(w));
            }
        }
        if f == CROSSES {
            self.cross_dynamic(cx, g, n, w);
        }
        // What flowed in from places the graph does not follow, with the types it had there:
        // a generic parameter's node gets its callers' concrete types.
        for &(t, site) in &g.inflows[n] {
            if let (true, Some(w)) = (f == CROSSES && t != ty, w.step(false, site)) {
                let Some(w) = as_error::at_type(cx, t, as_error::into(cx, ty, w)) else {
                    continue;
                };
                if !(by_field && types::fn_like(cx, t)) {
                    trace::root(Some(n), t, &w, || "flowed in, of unknown origin, to".into());
                    self.roots.push((t, w));
                }
                if types::dynamic_root(cx, t) {
                    trace::dynamic(Some(n), &w, || {
                        format!("a `{}` of unknown origin flows into", cx.display(t))
                    });
                    self.dynamic.push(w);
                }
                if types::throws_dynamic(cx, t) {
                    self.thrown.push(w);
                }
            }
        }
    }
}
