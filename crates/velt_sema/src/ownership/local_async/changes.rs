//! Changes a callback that a library runs on other threads makes to what it captured (#854). A
//! server's handler runs as a copy on each connection's task, each call with its own copy of
//! what the handler captured ([`super`]), so a change it makes to a captured object is made to
//! that copy and lost: Node would see `1 2 3 4 5` where Velt answered `1 1 1 1 1`. [`super`]
//! reports a write to a captured variable's own place (`c.count++`); this pass, which runs once
//! mutation inference has decided which calls change their arguments (`super::super::infer`),
//! reports the rest, erring toward an error over a silent copy:
//!
//! - **What is reached from a capture**: a local bound to a value computed from it (`const u =
//!   users.get(id)!`, `const a = t`, an `any` holding it, a `for…of` or destructuring binding, an
//!   optional chain or a conditional over it), and the result of a call given it (`m.get(k)!`,
//!   `xs.find(…)`), but not values that cannot hold a reference (numbers, strings, booleans).
//! - **New values** given a captured one only *hold* it: `new Ctx(app)`, an object or array
//!   literal, a spread object, a library copy (`slice`, `map`, `clone`, …) and a call of a
//!   function that returns new values (`crate::fresh_returns`). Their own fields are the
//!   request's (`ctx.depth++`); a part of one may be the captured value when its type can hold
//!   it (`ctx.app`, `copy[0]`), and is then reached.
//! - **A change**: a write into a place whose base is reached (`users.get("a")!.visits++`), a
//!   call that takes a reached value mutably (a library's method or an intrinsic, by the mode
//!   mutation inference gave the argument, as for `m.set(k, v)` or `xs.push(x)`; an overridden or
//!   interface method, by its joined mode), and a call of a function of the program whose body
//!   changes that parameter (followed the same way, an `async` one too), and a closure the
//!   callback makes, whose captures and, when it is passed to a call with a reached argument
//!   (`users.forEach((u) => …)`), whose parameters stand for what the callback reached, and a
//!   constructor of the program (also an inherited one) that changes what it is given.
//!
//! The error names the field written, and suggests sharing the object. Not reported: what a
//! `shared` value, an `Atomic` or a `Mutex` holds (changed in place for every thread); a captured
//! resource without `clone()` (the call shares it with the callback); a few library methods that
//! take their receiver mutably only to fill a cache while reading or to keep a cursor that each
//! copy may keep for itself (`readers.rs`: `Headers.get`, `RegExp.test`, …); a call through a
//! function value (its callee is not known here: a callback stored in a captured object that
//! assigns what *it* captured is reported by `super::callbacks`); and a parameter the callee
//! assigns before changing it (`o = o.clone(); o.n++`).

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, PassMode, TyId, TyKind,
    UseMode,
};
use crate::ownership::local_closures::walk::{self, Visit};

use super::change_messages::{report, text, written_call};
use super::events::{Event, Events};
use super::reach::{constructor, plain, reached_locals, reaches, sharing};
use super::readers::reader;
use super::record::writer;
use super::settled::{any_change, asking, body, give_back};
use super::targets::{any_apply_skip, Read};
use super::worker_callbacks::{named_fn_in, only_stores};
use super::worker_uses::shared;

/// Bodies deeper than this are not followed.
const MAX_DEPTH: u32 = 48;

/// Report the changes the recorded crossing callbacks make to what they captured (module
/// docs). Runs after `infer_modes`.
pub(crate) fn check_crossing_changes(cx: &mut Ctx) {
    let t0 = std::time::Instant::now();
    crate::body::lazy_std::prepare_walk(cx);
    let mut list = std::mem::take(&mut cx.crossing_callbacks);
    let t1 = std::time::Instant::now();
    let installs = (
        list.iter().filter(|x| x.installed).count(),
        cx.value_installs.len(),
    );
    super::worker_writes::check_worker_writes(cx, &mut list);
    let t2 = std::time::Instant::now();
    if list.is_empty() {
        if std::env::var_os("VELT_SEMA_TIMINGS").is_some() {
            eprintln!(
                "velt-crossing: none; std {:?}, workers {:?}",
                t1 - t0,
                t2 - t1
            );
        }
        return;
    }
    // A callback that captures nothing of the program's (`async () => new Response(…)`) has
    // nothing to change: the scans below are skipped when no callback captures anything.
    let captures = list.iter().any(|x| match &cx.defs[x.closure.0 as usize] {
        Some(Def::Fn(f)) => {
            (f.captures.iter()).any(|c| !f.body.locals[c.inner.0 as usize].name.starts_with('#'))
        }
        _ => false,
    });
    if !captures {
        return;
    }
    // Before any body is taken out of `cx.defs` below, so that every store is seen.
    let lits = std::rc::Rc::new(super::targets::Literals::scan(cx));
    let roots: Vec<DefId> = list.iter().map(|x| x.closure).collect();
    let keyed = super::keyed::keyed_fields(cx, &lits, &roots);
    let fed = std::rc::Rc::new(super::fed::fed_fields(cx, keyed.keys().copied().collect()));
    let fed_sites = std::rc::Rc::new(keyed);
    let mut reported: FxHashSet<(DefId, String)> = FxHashSet::default();
    // Asked of each callback first, with answers kept from one to the next: a program's callbacks
    // call into the same functions, and few change anything. One that does is walked for the
    // message.
    let mut ask = asking(&lits);
    (ask.fed, ask.fed_sites) = (fed.clone(), fed_sites.clone());
    let t3 = std::time::Instant::now();
    let (all, mut asked, mut captured, mut changed) = (list.len(), 0, 0, 0);
    let (mut asking_for, mut walking) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
    let mut labels: FxHashMap<String, usize> = FxHashMap::default();
    let mut types: FxHashSet<TyId> = FxHashSet::default();
    for x in list {
        let label = format!(
            "{} (dynamic: {}, held: {})",
            x.label,
            x.made_dyn.is_some(),
            x.held.is_some()
        );
        *labels.entry(label).or_default() += 1;
        super::cost::phase(0);
        let Some(f) = super::cost::timed(2, || body(cx, x.closure, &ask)) else {
            continue;
        };
        let span = f.span;
        // What [`super`] reported already (a write in the handler itself) is not reported again.
        let roots: Roots = (f.captures.iter())
            .filter(|c| {
                let name = &f.body.locals[c.inner.0 as usize].name;
                // `#…`: a value the compiler captured, not the program's.
                !name.starts_with('#')
                    && !x.held.as_ref().is_some_and(|own| own.contains(&c.inner))
                    && !cx
                        .reported_captures
                        .iter()
                        .any(|(n, s)| n == name && *s == span)
            })
            .map(|c| {
                let ty = f.body.locals[c.inner.0 as usize].ty;
                (c.inner, (Root { local: c.inner, ty }, true))
            })
            .collect();
        asked += 1;
        captured += usize::from(!roots.is_empty());
        types.extend(roots.values().map(|r| r.0.ty));
        let at = std::time::Instant::now();
        super::cost::phase(0);
        let any = any_change(cx, &f, &roots, &mut ask);
        asking_for += at.elapsed();
        if !any {
            continue;
        }
        changed += 1;
        super::cost::phase(1);
        let at = std::time::Instant::now();
        cx.defs[x.closure.0 as usize] = None;
        // One per callback: an answer found while another body was being walked (a recursive
        // call) is not reused for the next callback. What the question settled is: that a function
        // changes nothing holds wherever it is asked.
        let mut memo = Memo {
            fed: fed.clone(),
            fed_sites: fed_sites.clone(),
            lits: lits.clone(),
            types: ask.types.clone(),
            before: ask.settled.take(),
            held: true,
            ..Memo::default()
        };
        let mut found = vec![];
        changes(
            cx,
            &f,
            &roots,
            &FxHashMap::default(),
            0,
            &mut memo,
            &mut found,
        );
        ask.settled = memo.before.take();
        walking += at.elapsed();
        let what = if f.is_async {
            "async closure"
        } else {
            "closure"
        };
        for (cap, at, place, via, site) in found {
            let local = &f.body.locals[cap.0 as usize];
            let (name, ty) = (local.name.clone(), local.ty);
            if !reported.insert((x.closure, name.clone())) {
                continue;
            }
            report(
                cx,
                what,
                &name,
                ty,
                at,
                (&place, via.as_deref(), site.as_ref()),
                &x,
            );
        }
        cx.defs[x.closure.0 as usize] = Some(Def::Fn(f));
    }
    if std::env::var_os("VELT_SEMA_TIMINGS").is_some() {
        let mut labels: Vec<(String, usize)> = labels.into_iter().collect();
        labels.sort_by_key(|l| std::cmp::Reverse(l.1));
        labels.truncate(6);
        eprintln!(
            "velt-crossing: {all} callbacks ({installs:?} installed), {asked} asked, {captured} capture \
             something of {} types, {changed} change it; std {:?}, workers {:?}, scans {:?}, asking \
             {asking_for:?}, walks for messages {walking:?}; types held {}, pairs {}; by: {labels:?}\n{}",
            types.len(), t1 - t0, t2 - t1, t3 - t2, ask.types.counts().0, ask.types.counts().1, super::cost::take()
        );
    }
}

/// Locals reaching a root: the root, and whether the local may hold the captured value itself
/// (`false`: a new value that may only hold it, see [`reaches`]).
pub(super) type Roots = FxHashMap<LocalId, (Root, bool)>;

/// A root: the local standing for a captured value in the body it belongs to, and its type
/// (what a new value's parts must be able to hold to hold it).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Root {
    pub local: LocalId,
    pub ty: TyId,
}

/// What the walks of one callback remember: whether a function changes its parameter (given
/// whether the argument may be the captured value itself), and whether one returns new values.
#[derive(Default)]
pub(super) struct Memo {
    pub(super) calls: FxHashMap<(DefId, usize, bool, TyId), Option<String>>,
    pub fresh: FxHashMap<DefId, bool>,
    /// What the values of a type may hold, one for all the walks of a pass.
    pub(super) types: std::rc::Rc<super::held_types::HeldTypes>,
    /// Answers kept from one callback to the next (`super::settled`), for a check that only asks
    /// whether there is a change; `None`: each callback's walks are its own.
    pub settled: Option<super::settled::Settled>,
    /// For a walk that makes a message: what was settled before it. Where that is no change, the
    /// walk needn't look.
    pub(super) before: Option<super::settled::Settled>,
    /// The fields some code stores a value that is not new in (fed.rs), found once per check;
    /// `None`: any field may be.
    pub fed: std::rc::Rc<Option<FxHashSet<super::fed::Field>>>,
    /// The functions object literals store in their fields (targets.rs), found once per check.
    pub lits: std::rc::Rc<super::targets::Literals>,
    /// Where each field fed by key was first fed (keyed.rs), for the error.
    pub fed_sites: std::rc::Rc<FxHashMap<super::fed::Field, super::keyed::Site>>,
    /// The site of the field fed by key that the last [`super::reach::reaches`] went through.
    pub via_site: Option<super::keyed::Site>,
    /// Roots of the outermost body whose reads carry no use mode: module-level variables read
    /// as locals (`super::worker_roots`). A call given one is judged by what its callee does to
    /// that parameter, as mutation inference gave no mode at the call.
    pub modeless: FxHashSet<LocalId>,
    /// A container a reached value is stored in (`out.push(x)`, `box.f = x`) is reached too: the
    /// checks that report an error do so, conservatively; the answers that change code
    /// generation (`super::record`) don't.
    pub held: bool,
    /// Only a change that is known counts (`super::spawned`): a part of a type that may be anything
    /// (`any`, a type parameter) is not taken to hold the root.
    pub exact: bool,
    /// Of those, the module constants that hold a function.
    pub fns: FxHashMap<LocalId, DefId>,
    /// How many closures the walk is in to see what they return ([`super::reach`]).
    pub closures: u8,
    /// Every change of a root is wanted, not only the first (`super::worker_late`).
    pub every: bool,
}

/// One change in a body: (root, where, the place written, the call, where a field fed by key got it).
pub(super) type Found = (
    LocalId,
    Span,
    String,
    Option<String>,
    Option<super::keyed::Site>,
);

/// The changes body `f` makes to what the locals of `roots` (each standing for a root of the
/// callback being checked) reach, first one per root. `params`: closures whose parameters stand
/// for a root (a closure passed to a call with a reached argument).
pub(super) fn changes(
    cx: &mut Ctx,
    f: &FnDef,
    roots: &Roots,
    params: &FxHashMap<DefId, Root>,
    depth: u32,
    memo: &mut Memo,
    out: &mut Vec<Found>,
) {
    if roots.is_empty() {
        return;
    }
    let taint = super::cost::timed(0, || reached_locals(cx, f, roots, memo));
    super::cost::timed(1, || {
        super::views::held_views(cx, f, &taint, depth == 0, memo, out)
    });
    let mut events = vec![];
    walk::block(&f.body.block, &mut Events(&mut events));
    let names: Vec<String> = f.body.locals.iter().map(|l| l.name.clone()).collect();
    // Closures passed to a call with a reached argument: their parameters are reached.
    let mut passed: FxHashMap<DefId, Root> = params.clone();
    // The functions the body's constants hold, once an argument names one.
    let mut constants = None;
    let wanted: FxHashSet<LocalId> = roots.values().map(|r| r.0.local).collect();
    for ev in events {
        // The first change is what is asked for; in the closure itself that of each root, so that the
        // walk for the message finds the functions without one answered.
        if memo.settled.is_some() && depth > 0 && !out.is_empty() {
            break;
        }
        if !memo.every && wanted.iter().all(|&l| out.iter().any(|x| x.0 == l)) {
            break;
        }
        match ev {
            Event::Write(place, span) => {
                let base = match &place.kind {
                    E::Field { base, .. }
                    | E::Index { base, .. }
                    | E::UnwrapSome(base, _)
                    | E::Downcast(base) => base,
                    _ => continue,
                };
                // Only a write into a captured object (or one reached from it) is lost; a new
                // object's own fields are the request's (`ctx.depth++` on `new Ctx(app)`).
                memo.via_site = None;
                let Some((r, true)) = reaches(cx, base, &taint, memo) else {
                    continue;
                };
                let site = memo.via_site.take();
                if !has(out, r.local, span, memo) {
                    out.push((r.local, span, text(cx, &names, &place), None, site));
                }
            }
            Event::Call(callee, args, span) => {
                let mut reached: Vec<(usize, Root, bool, Option<super::keyed::Site>)> = vec![];
                for (i, a) in args.iter().enumerate() {
                    memo.via_site = None;
                    if let Some((r, direct)) = reaches(cx, a, &taint, memo) {
                        reached.push((i, r, direct, memo.via_site.take()));
                    }
                }
                // A closure given to a call with a reached argument may be handed what that
                // argument holds (`users.forEach((u) => …)`), but not by one that only stores it
                // (`hooks.push((u) => …)`).
                let runs = !only_stores(cx, &callee);
                // What a `shared` value's method hands the closure (`hall.with((h) => …)`) is what
                // every thread shares: not what the closure itself returns of what it captured.
                let shares = args.first().is_some_and(|a| sharing(cx, a.ty));
                for (i, a) in args.iter().enumerate() {
                    let E::Closure(k) = a.kind else { continue };
                    let from = reached.iter().find(|x| x.0 != i || !shares);
                    if let (true, Some(&(_, r, _, _))) = (runs, from) {
                        passed.entry(k).or_insert(r);
                    }
                }
                // A function named there is run with what the promise or the collection holds
                // (`p.then(fill)`), by a library: one of the program's is looked into.
                let library = match &callee {
                    Callee::Def(d, _) => in_library(cx, *d),
                    Callee::Intrinsic(_) => true,
                    _ => false,
                };
                if let (true, true, Some(&(_, r, _, _))) = (runs, library, reached.first()) {
                    for a in &args {
                        let held = match shared(a).kind {
                            E::Local(l, _) if depth == 0 => memo.fns.get(&l).copied(),
                            _ => None,
                        };
                        let Some(k) =
                            held.or_else(|| named_fn_in(cx, &f.body.block, a, &mut constants))
                        else {
                            continue;
                        };
                        let n = match &cx.defs[k.0 as usize] {
                            Some(Def::Fn(kf)) => kf.params.len() - kf.captures.len(),
                            _ => 0,
                        };
                        let written = (0..n).find_map(|i| {
                            let direct = param_is_part(cx, k, i, r.ty, memo);
                            callee_changes(cx, k, i, (direct, r.ty), depth + 1, memo)
                        });
                        if written.is_some() && !has(out, r.local, span, memo) {
                            // An arrow function by the `const` that holds it.
                            let name = match shared(a).kind {
                                E::FnRef(..) => callee_name(cx, k).unwrap_or_default().0,
                                _ => text(cx, &names, shared(a)),
                            };
                            let via = Some(format!("{name}(…)"));
                            out.push((r.local, span, "…".to_string(), via, None));
                        }
                    }
                }
                for (i, r, direct, site) in reached {
                    let a = &args[i];
                    // A loop's own iterator advancing (`for (const x of m)`): its position is
                    // the loop's, not what it walks.
                    let cursor = matches!(a.kind, E::Local(l, _) if names[l.0 as usize].starts_with("<iterator"));
                    if has(out, r.local, span, memo) || cursor {
                        continue;
                    }
                    let base = text(cx, &names, a);
                    let Some((place, via)) =
                        call_changes(cx, (&callee, &args, i), (direct, r.ty), &base, depth, memo)
                    else {
                        continue;
                    };
                    out.push((r.local, span, place, Some(via), site));
                }
            }
            Event::New(class, args, span) => {
                // A constructor of the program that changes what it is given (`t.n++` in
                // `constructor(t: T)`), followed like a function.
                let Some(ctor) = constructor(cx, class) else {
                    continue;
                };
                if in_library(cx, ctor) {
                    continue;
                }
                for (i, a) in args.iter().enumerate() {
                    memo.via_site = None;
                    let Some((r, direct)) = reaches(cx, a, &taint, memo) else {
                        continue;
                    };
                    let site = memo.via_site.take();
                    if has(out, r.local, span, memo) {
                        continue;
                    }
                    let Some(written) =
                        callee_changes(cx, ctor, i + 1, (direct, r.ty), depth + 1, memo)
                    else {
                        continue;
                    };
                    let base = text(cx, &names, a);
                    let place = match written.split_once('.') {
                        Some((_, rest)) => format!("{base}.{rest}"),
                        None => base.clone(),
                    };
                    let name = cx.adt(class).map(|a| a.name.clone()).unwrap_or_default();
                    out.push((r.local, span, place, Some(format!("new {name}(…)")), site));
                }
            }
            Event::Closure(k) => {
                if depth > MAX_DEPTH {
                    // Not looked into: no "none" that is kept may come of it.
                    if let Some(s) = &mut memo.settled {
                        s.cut();
                    }
                    continue;
                }
                let Some(kf) = super::cost::timed(2, || body(cx, k, memo)) else {
                    continue;
                };
                let mut kroots: Roots = (kf.captures.iter())
                    .filter_map(|c| taint.get(&c.outer).map(|&r| (c.inner, r)))
                    .collect();
                if let Some(&r) = passed.get(&k) {
                    for p in kf.params.iter().skip(kf.captures.len()) {
                        let t = kf.body.locals[p.local.0 as usize].ty;
                        let direct = super::reach::is_part(cx, t, r.ty, memo);
                        kroots.entry(p.local).or_insert((r, direct));
                    }
                }
                let mut inner = vec![];
                changes(cx, &kf, &kroots, &passed, depth + 1, memo, &mut inner);
                give_back(cx, k, kf, memo);
                for x in inner {
                    if !has(out, x.0, x.1, memo) {
                        out.push(x);
                    }
                }
            }
        }
    }
}

/// May parameter `i` of `k`, given what a root of type `root` holds, be a part of it
/// ([`super::reach::is_part`])?
fn param_is_part(cx: &mut Ctx, k: DefId, i: usize, root: TyId, memo: &mut Memo) -> bool {
    let ty = match &cx.defs[k.0 as usize] {
        Some(Def::Fn(f)) => {
            (f.params.get(f.captures.len() + i)).map(|p| f.body.locals[p.local.0 as usize].ty)
        }
        _ => None,
    };
    ty.is_none_or(|t| super::reach::is_part(cx, t, root, memo))
}

/// Is a change of root `l` found already (the one at `span`, when every one is wanted)?
fn has(out: &[Found], l: LocalId, span: Span, memo: &Memo) -> bool {
    out.iter().any(|x| x.0 == l && (!memo.every || x.1 == span))
}

/// Does the call of `callee` change its argument `i` (`a`, written `base`, reached from a
/// root of type `root_ty`; `direct`: it may be the captured value itself)? The place it changes
/// as the caller sees it, and the call as written.
#[allow(clippy::too_many_arguments)]
fn call_changes(
    cx: &mut Ctx,
    (callee, args, i): (&Callee, &[Expr], usize),
    (direct, root_ty): (bool, TyId),
    base: &str,
    depth: u32,
    memo: &mut Memo,
) -> Option<(String, String)> {
    if super::reach::reads_buffer(cx, callee, args) {
        return None;
    }
    let a = &args[i];
    // A module-level variable's read (E1) has no mode: the callee's own facts decide, and a
    // call through a slot follows every method it may run.
    let modeless = depth == 0 && matches!(a.kind, E::Local(l, _) if memo.modeless.contains(&l));
    let mode = if modeless { None } else { top_mode(a) };
    let mutable = mode == Some(UseMode::BorrowMut);
    match callee {
        Callee::Def(d, _) => {
            let d = *d;
            let (name, method) = callee_name(cx, d).unwrap_or_default();
            let via = written_call(cx, d, (&name, method && i == 0), base);
            if in_library(cx, d) {
                // A new value (`slice()`'s array, `new Map(…)`) changed by the library is the
                // request's: only what it holds may be captured.
                if !direct {
                    return None;
                }
                // A library's body is not looked into: the mode the parameter (or the
                // argument) got says whether the call changes it, unless it only reads.
                let param = match &cx.defs[d.0 as usize] {
                    Some(Def::Fn(f)) => f.params.get(f.captures.len() + i).map(|p| p.mode),
                    _ => None,
                };
                let through =
                    modeless && (i >= 64 || cx.fn_info(d).modified_params & (1 << i) != 0);
                let changes =
                    mutable || through || param == Some(PassMode::BorrowMut) || writer(cx, d, i);
                if !changes || reader(cx, d) {
                    return None;
                }
                return Some((base.to_string(), via));
            }
            // A method of an object type runs the function its literals store in the field
            // (a call through an interface it alone implements calls it directly).
            let lits = memo.lits.clone();
            if let Some(targets) = super::targets::forwarded(cx, &lits, d) {
                let Some(targets) = targets.filter(|t| !t.iter().any(|&(g, _)| in_library(cx, g)))
                else {
                    // Functions not all known here may change it, whatever the mode.
                    return (!memo.exact).then(|| (base.to_string(), via));
                };
                return follow(cx, &targets, (i, direct, root_ty), (base, via), depth, memo);
            }
            let written = callee_changes(cx, d, i, (direct, root_ty), depth + 1, memo)?;
            // The place the callee writes, as the caller sees it (`this.count` of
            // `c.handle()` is `c.count`).
            let place = match written.split_once('.') {
                Some((_, rest)) => format!("{base}.{rest}"),
                None => base.to_string(),
            };
            Some((place, via))
        }
        // A write or a method call through `any` (`a.n = 5` on a captured `any`): the
        // receiver may change.
        Callee::Intrinsic(
            Intrinsic::AnySet | Intrinsic::AnySetIndex | Intrinsic::AnyDelete | Intrinsic::AnyCall,
        ) if i == 0 && direct => {
            // What the method does is not known.
            let known = !matches!(callee, Callee::Intrinsic(Intrinsic::AnyCall));
            (known || !memo.exact).then(|| (base.to_string(), format!("{base}.… = …")))
        }
        // A member call passing its object as `this` (`o[k](x)`, this_fn_call.rs): the function
        // may change it.
        Callee::Intrinsic(Intrinsic::AnyApplyThis) if i == 1 && direct && !memo.exact => {
            Some((base.to_string(), format!("{base}[…](…)")))
        }
        // A call through a function value (`hooks[0](ctx)`, `plugin.server?.setup?.(ctx)`), or
        // of a function read from an `any` (`f(ctx)` of `f = plugin[hook]`): any of the
        // program's function values that accept the arguments may run, each followed; one made
        // outside the program (a host's, a native package's) may change anything it is given,
        // the captured value or a new value holding it (write-effects.md "Function values").
        Callee::Indirect(fv) => {
            let via = format!("…({base})");
            let (want, read): (Vec<TyId>, Read) = match cx.ty.kind(fv.ty) {
                TyKind::FnPtr { params, .. } => (params.clone(), Read::Typed),
                _ => (args.iter().map(|a| a.ty).collect(), Read::Untyped),
            };
            let lits = memo.lits.clone();
            match super::cost::timed(6, || {
                super::targets::value_targets(cx, &lits, &want, read, 0)
            }) {
                None => (!memo.exact).then(|| (base.to_string(), via)),
                Some(t) => follow(cx, &t, (i, direct, root_ty), (base, via), depth, memo),
            }
        }
        Callee::Intrinsic(c @ (Intrinsic::AnyApply | Intrinsic::AnyApplyThis))
            if i >= any_apply_skip(*c) =>
        {
            let skip = any_apply_skip(*c);
            let via = format!("…({base})");
            let want: Vec<TyId> = args[skip..].iter().map(|a| unconverted(a).ty).collect();
            let lits = memo.lits.clone();
            match super::cost::timed(6, || {
                super::targets::value_targets(cx, &lits, &want, Read::FromAny, skip)
            }) {
                None => (!memo.exact).then(|| (base.to_string(), via)),
                Some(t) => follow(cx, &t, (i, direct, root_ty), (base, via), depth, memo),
            }
        }
        // `(xs as string[]).push(x)`, `xs!.push(x)`, `u.items.push(x)` of a union `u`: a receiver
        // computed from the value is no place, so it has no mode, and the array still changes.
        // The other intrinsics that change an array are std's own, whose bodies are not followed.
        Callee::Intrinsic(Intrinsic::ArrayPush | Intrinsic::ArrayPop)
            if i == 0 && direct && mode.is_none() =>
        {
            Some((base.to_string(), format!("{base}.…(…)")))
        }
        // An operation of the compiler's on a new value (`out.push(x)`) changes only it.
        Callee::Intrinsic(_) if mutable && direct => {
            Some((base.to_string(), format!("{base}.…(…)")))
        }
        // An overridden or interface method, or a method of a type parameter's bound: the mode
        // joined over what may be called. A new value (`plugin.render(ctx)` of `new Ctx(app)`)
        // is changed only where one of the methods the call may run changes what it may hold,
        // followed like a function whatever the mode (`c.app.n++` borrows `c` only to read
        // `app`); the library's are not looked into, and a call whose methods are not all known
        // here changes it.
        Callee::Virtual { .. } | Callee::Dyn { .. } | Callee::ParamMethod { .. }
            if mutable || !direct || mode.is_none() =>
        {
            let via = format!("{base}.…(…)");
            let lits = memo.lits.clone();
            // A receiver computed from the value has no mode to go by: followed too.
            let computed = direct && !mutable;
            let all = (!direct || computed)
                .then(|| {
                    super::cost::timed(6, || {
                        super::targets::method_targets(cx, &lits, callee, args)
                    })
                })
                .flatten();
            // A new value changed only by the library's methods is the request's, as with a
            // direct call into the library: only what it holds may be captured (an encoder that
            // `encoding.encoder()` made, written by its `write`, #2893).
            if !direct
                && all
                    .as_ref()
                    .is_some_and(|t| !t.is_empty() && t.iter().all(|&(g, _)| in_library(cx, g)))
            {
                return None;
            }
            let targets = all.filter(|t| !t.iter().any(|&(g, _)| in_library(cx, g)));
            // Methods not all known here may change what a new value holds whatever the mode
            // (`c.app.n++` borrows `c` only to read `app`); the captured value itself, when the
            // mode says so.
            let Some(targets) = targets else {
                return (!memo.exact || mutable && direct).then(|| (base.to_string(), via));
            };
            follow(
                cx,
                &targets,
                (i, computed, root_ty),
                (base, via),
                depth,
                memo,
            )
        }
        _ => None,
    }
}

/// The value `a` was before it was converted to an `any` for a call through one.
pub(super) fn unconverted(a: &Expr) -> &Expr {
    match &a.kind {
        E::ToDyn { expr, .. } => unconverted(expr),
        _ => a,
    }
}

/// Does one of the methods a call may run (`targets`, from targets.rs) change its argument `i`
/// (written `base`; `direct`: it may be the captured value itself, else a new value that may
/// hold it)? The place as the caller sees it, and the call as written (`via`).
fn follow(
    cx: &mut Ctx,
    targets: &[super::targets::Target],
    (i, direct, root_ty): (usize, bool, TyId),
    (base, via): (&str, String),
    depth: u32,
    memo: &mut Memo,
) -> Option<(String, String)> {
    // For a change that is known, every one of them must make one: one that doesn't may be the one
    // that runs.
    let every = memo.exact;
    let mut first = None;
    for &(g, skip) in targets {
        // A literal's function takes no `this`: the receiver is not one of its parameters.
        let Some(k) = i.checked_sub(skip) else {
            if every {
                return None;
            }
            continue;
        };
        // A package's function (a value from its code in a route table) is judged as a direct
        // call of it is: by whether it changes that parameter, itself (as a value it has no
        // `BorrowMut` one: its flag says it) or through a part (`FnInfo::modified_params`).
        if in_library(cx, g) {
            let Some(Def::Fn(f)) = &cx.defs[g.0 as usize] else {
                continue;
            };
            let through = k >= 64 || cx.fn_info(g).modified_params & (1 << k) != 0;
            let changed = (f.params.get(f.captures.len() + k)).is_some_and(|p| {
                let own =
                    p.mode == PassMode::BorrowMut || f.body.locals[p.local.0 as usize].mutable;
                through || own
            });
            if changed && direct && !every {
                return Some((base.to_string(), via));
            }
            if changed && direct {
                first.get_or_insert((base.to_string(), via.clone()));
            } else if every {
                return None;
            }
            continue;
        }
        if let Some(written) = callee_changes(cx, g, k, (direct, root_ty), depth + 1, memo) {
            let place = match written.split_once('.') {
                Some((_, rest)) => format!("{base}.{rest}"),
                None => base.to_string(),
            };
            if !every {
                return Some((place, via));
            }
            first.get_or_insert((place, via.clone()));
        } else if every {
            return None;
        }
    }
    first
}

/// Does the function `d` change what its parameter `i` (`this` first) reaches, given an argument
/// reached from a root of type `root_ty` (`direct`: the argument may be the captured value
/// itself)? The place it writes, as written there (`this.count`).
pub(super) fn callee_changes(
    cx: &mut Ctx,
    d: DefId,
    i: usize,
    (direct, root_ty): (bool, TyId),
    depth: u32,
    memo: &mut Memo,
) -> Option<String> {
    let key = (d, i, direct, root_ty);
    if let Some(s) = &mut memo.settled {
        if let Some(r) = s.known(&key) {
            return r;
        }
        if depth > MAX_DEPTH {
            s.cut();
            return None;
        }
        s.enter(key);
        let r = param_changes(cx, key, depth, memo);
        if let Some(s) = &mut memo.settled {
            s.leave(r.clone());
        }
        return r;
    }
    if memo.before.as_ref().is_some_and(|s| s.unchanged(&key)) {
        return None;
    }
    if let Some(r) = memo.calls.get(&key) {
        return r.clone();
    }
    if depth > MAX_DEPTH {
        return None;
    }
    memo.calls.insert(key, None);
    let r = param_changes(cx, key, depth, memo);
    memo.calls.insert(key, r.clone());
    r
}

/// [`callee_changes`], not remembered.
fn param_changes(
    cx: &mut Ctx,
    (d, i, direct, root_ty): super::settled::Key,
    depth: u32,
    memo: &mut Memo,
) -> Option<String> {
    crate::check_work::add_change_walk();
    // A body being walked further up (a recursive call) finds no change here; the walk up
    // there finds it.
    let f = super::cost::timed(2, || body(cx, d, memo))?;
    let mut found = vec![];
    // A closure's leading params are its captures.
    if let Some(p) = f.params.get(f.captures.len() + i) {
        let ty = f.body.locals[p.local.0 as usize].ty;
        // A parameter the body assigns may hold another object when it is changed
        // (`o = o.clone(); o.n++`): not followed.
        if !plain(cx, ty) && !reassigns(&f, p.local) {
            // The parameter stands for the caller's root: what a new value holds is judged by
            // the captured value's type, not the parameter's.
            let root = Root {
                local: p.local,
                ty: root_ty,
            };
            let roots = FxHashMap::from_iter([(p.local, (root, direct))]);
            changes(
                cx,
                &f,
                &roots,
                &FxHashMap::default(),
                depth,
                memo,
                &mut found,
            );
        }
    }
    give_back(cx, d, f, memo);
    found.into_iter().next().map(|x| x.2)
}

/// Does body `f` assign local `l` as a whole?
fn reassigns(f: &FnDef, l: LocalId) -> bool {
    struct Assigns(LocalId, bool);
    impl Visit for Assigns {
        fn expr(&mut self, e: &Expr) {
            if let E::Assign { place, .. } | E::CompoundAssign { place, .. } = &e.kind {
                if matches!(place.kind, E::Local(x, _) if x == self.0) {
                    self.1 = true;
                }
            }
        }
    }
    let mut v = Assigns(l, false);
    walk::block(&f.body.block, &mut v);
    v.1
}

pub(super) fn in_library(cx: &Ctx, d: DefId) -> bool {
    cx.try_fn(d).is_some_and(|i| cx.scopes[i.module].is_library)
}

/// The use mode of place `e`'s outermost node.
fn top_mode(e: &Expr) -> Option<UseMode> {
    match &e.kind {
        E::Local(_, m) | E::Field { mode: m, .. } | E::Index { mode: m, .. } => Some(*m),
        E::UnwrapSome(_, m) => Some(*m),
        _ => None,
    }
}

/// Function `d`'s name with its class for a static method (`Reflect.set`).
pub(super) fn qualified_name(cx: &Ctx, d: DefId) -> Option<String> {
    let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
        return None;
    };
    Some(f.name.rsplit("::").next().unwrap_or(&f.name).to_string())
}

/// The name of function `d` (`handle` of `C.handle`), and whether it is a method.
pub(super) fn callee_name(cx: &Ctx, d: DefId) -> Option<(String, bool)> {
    let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
        return None;
    };
    let name = f.name.rsplit("::").next().unwrap_or(&f.name);
    let short = name.rsplit('.').next().unwrap_or(name).to_string();
    let method = cx.try_fn(d).is_some_and(|i| i.this.is_some());
    Some((short, method))
}
