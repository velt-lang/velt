//! E1 (#5224): code that runs on the workers changes the app's module state. Each worker gets
//! its own copy of the program's module state when a value is installed on the workers
//! (velt/task `installOnWorkers`, which http-server's `serve` calls), so a change a
//! request handler makes to a module-level variable is made to its worker's copy: Node, with one
//! copy for the whole process, would see it on every request. Such a change is an error unless
//! the variable's module says where its state lives (`package.velt` `workers`: `process` keeps
//! one copy, `perWorker` accepts a copy per worker) or it holds a value made for threads.
//!
//! The code checked is every function the installed values may run: direct calls, closures and
//! functions they make as values, methods a call through a slot may pick, constructors with the
//! initializers of their class's fields, the hooks std and the language call (`toJSON`,
//! `[Symbol.dispose]()`, `super::worker_implicit`), and the program's function values a call
//! through a function value may run (`targets`). In it, a
//! change is what [`super::changes`] finds for a captured value, with the app's module-level
//! variables as roots (a field or element written, a mutating call, a call of a function that
//! changes the argument, `delete`), also through what a function returns (`getStore().items`,
//! `super::worker_roots`), and an assignment to the variable itself. A root's read has no use
//! mode, so a call given one is judged by what the callee does to that parameter, and a call
//! through a slot (an interface's method) follows every method it may run. The app's variables
//! are those of the program's modules and of the dependencies `workers.checked` names
//! (`WorkerClass::App`).

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, TyId, TyKind};
use crate::ownership::local_closures::walk::{self, Visit};
use crate::WorkerClass;

use super::changes::{changes, in_library};
use super::confined::Confined;
use super::gives::{gives, Given, To};
use super::holds::{library_fn, Holds};
use super::module_installs::initializer;
use super::reach::constructor;
use super::settled::Asking;
use super::targets::{self, Literals, Read};
use super::traced::{made_here, traced_installs};
use super::worker_implicit::{
    any_member, any_targets, classes_in, hook_fields, hook_methods, initializers, with_bases,
    Member,
};
use super::worker_line::{never_made, unmade};
use super::worker_roots::{app_fn, app_props, app_slot, rooted, Returns};
use super::worker_uses::{made, program_classes, Uses};
use super::Crossing;

/// Functions deeper than this in the call graph from an installed value are not followed.
const MAX_FNS: usize = 100_000;

/// One change found: where, and what it says.
pub(super) struct Site {
    pub(super) span: Span,
    pub(super) text: String,
    /// It keeps a view over what the variable holds, which may be written through at any time.
    pub(super) view: bool,
}

impl Site {
    /// What is said of an assignment to variable `name` itself.
    pub(super) fn assigned(name: &str) -> String {
        format!("`{name}` is assigned here")
    }

    /// A change of variable `name` that [`changes`] found: of the place written `place`, by the call
    /// `via`.
    pub(super) fn of(name: &str, span: Span, place: &str, via: Option<&str>) -> Site {
        let text = match via {
            // A place not written as such (a variable given as an `any`, `Reflect.set(stats, …)`)
            // is named by the variable it is reached from.
            Some(via) if place == "…" => {
                format!("`{via}` changes `{name}`, or a value it holds, here")
            }
            Some(via) => format!("`{via}` changes `{place}` here"),
            None => format!("`{place}` is written here"),
        };
        let view = via == Some(super::views::HELD_VIEW);
        Site { span, text, view }
    }
}

/// Report E1 for the values installed on the workers among `list` (module docs).
/// Of the closures kept where that code may find them, those it may run stay in `list`
/// (`super::worker_held`).
pub(super) fn check_worker_writes(cx: &mut Ctx, list: &mut Vec<Crossing>) {
    let mut values = std::mem::take(&mut cx.value_installs);
    let at = |x: &Crossing| (x.held.is_none() && x.installed).then_some(x.at);
    let all: Vec<Span> = (list.iter().filter_map(at))
        .chain(values.iter().map(|x| x.at))
        .collect();
    if all.is_empty() {
        return;
    }
    if nothing_changes(cx, (list, &values)) {
        return;
    }
    let lits = super::WholeProgram::literals(cx);
    let uses = Uses::scan(cx, &lits);
    let never = never_made(cx, &uses, &all);
    list.retain(|x| at(x).is_none_or(|s| !never.contains(&s)));
    values.retain(|x| !never.contains(&x.at));
    if !never.is_empty() && values.is_empty() && !list.iter().any(|x| at(x).is_some()) {
        // No worker finds what was kept for one.
        list.retain(|x| x.held.is_none());
    }
    let known: Vec<Crossing> = list.iter().filter(|x| x.held.is_none()).cloned().collect();
    let installed: Vec<&Crossing> = known.iter().filter(|x| x.installed).collect();
    let objects = values.iter().filter(|x| x.object).map(|x| x.at);
    let spans: Vec<Span> = (installed.iter().map(|x| x.at)).chain(objects).collect();
    let spans = made_here(cx, spans);
    let Some(&first) = spans.first() else {
        return;
    };
    for x in list.iter_mut().filter(|x| never.contains(&x.at)) {
        x.at = first;
    }
    let of_types: FxHashSet<DefId> = installed.iter().map(|x| x.closure).collect();
    let mut roots: Vec<DefId> = installed.iter().map(|x| x.closure).collect();
    // A library's own calls run what it installed: the methods of an object it was given.
    let spawned = spawn_on_runs(cx, &lits, values.iter().any(|x| x.object));
    let installed: FxHashSet<DefId> = roots.iter().copied().collect();
    let only_spawned: FxHashSet<DefId> = (spawned.iter().copied())
        .filter(|f| !installed.contains(f))
        .collect();
    roots.extend(spawned);
    roots.extend(values.iter().filter_map(|x| x.package));
    // Every install of the program says which functions it installs, and with what captured.
    let given = || values.iter().filter(|x| x.package.is_none());
    let traced = traced_installs(cx, (&lits, &uses), given());
    let at: FxHashSet<Span> = match &traced {
        Some(_) => given().map(|x| x.at).collect(),
        None => FxHashSet::default(),
    };
    let fns = traced.as_deref().unwrap_or_default();
    let confined = Confined::new(cx, lits.clone(), &spans);
    let unmade = unmade(cx, &uses, &confined.parents);
    let mut holds = Holds::new(cx, &lits, (&at, fns), (confined, unmade));
    for x in &values {
        if traced.is_some() && x.package.is_none() {
            continue;
        }
        for &t in &x.types {
            match x.package {
                Some(_) => holds.add_global(cx, t, false),
                None => holds.add_installed(cx, t),
            }
        }
    }
    let traced_none = traced.is_none();
    for t in traced.into_iter().flatten() {
        holds.add_traced(cx, t);
    }
    // What the flow finds by a function's type alone may never get there.
    roots.retain(|f| !of_types.contains(f) || holds.may_get_there(cx, *f));
    // A value whose functions aren't known one by one may be any of its type that gets there.
    if traced_none {
        for &t in values
            .iter()
            .filter(|x| x.package.is_none())
            .flat_map(|x| &x.types)
        {
            let TyKind::FnPtr { params, ret, .. } = cx.ty.kind(t).clone() else {
                continue;
            };
            for f in targets::program_values(cx, &lits, &params, Read::Typed) {
                let may_be = targets::returns_as(cx, f, ret) && holds.on_worker(cx, f);
                if may_be && !roots.contains(&f) && !library_fn(cx, f) {
                    roots.push(f);
                    // The flow didn't find it: what it assigns is checked with the closures kept.
                    if app_props(cx, f) && !list.iter().any(|x| x.closure == f) {
                        list.push(Crossing::kept(f, first));
                    }
                }
            }
        }
    }
    (roots.iter()).for_each(|&f| holds.add_root(cx, f, only_spawned.contains(&f)));
    let from = roots.iter().copied();
    let none = FxHashSet::default();
    let isolate = isolate_from(cx, &lits, &uses, from, &none, Some(&mut holds));
    let app = super::worker_held::check_held(cx, list, (&isolate, &roots), &holds, (&lits, &uses));
    let mut found: FxHashMap<DefId, Vec<Site>> = FxHashMap::default();
    let mut order: Vec<DefId> = vec![];
    let mut rets = Returns::default();
    let mut ask = Asking::new(&lits);
    let fns = isolate.fns.iter().map(|&d| (d, false));
    for (d, fields) in fns.chain(isolate.classes.iter().map(|&c| (c, true))) {
        // Only the app's code names the app's variables; a library's may change one it is
        // given, which the walk of its caller finds by the modes of the library's parameters.
        let f = match fields {
            true => initializers(cx, d),
            false if !app_fn(cx, d) => None,
            false => match &cx.defs[d.0 as usize] {
                Some(Def::Fn(f)) => Some(f.clone()),
                _ => None,
            },
        };
        let Some(f) = f else { continue };
        let sites = slot_changes(cx, &f, &mut rets, (&lits, &mut ask), false);
        for (slot, site) in sites {
            let list = found.entry(slot).or_default();
            if list.is_empty() {
                order.push(slot);
            }
            if !list.iter().any(|s| s.span == site.span) {
                list.push(site);
            }
        }
    }
    for &slot in &order {
        report(cx, slot, &found[&slot], first);
    }
    let e1: FxHashSet<DefId> = order.into_iter().collect();
    // One the workers' code makes itself is of a call there, unless it is known to be installed.
    let ran: FxHashSet<DefId> = isolate.fns.iter().copied().collect();
    let made_there = |d: &DefId| holds.parents().get(d).is_some_and(|p| ran.contains(p));
    let copied: Vec<DefId> = (isolate.fns.iter().copied())
        .filter(|d| !made_there(d) || roots.contains(d) || holds.installed(*d))
        .collect();
    let copied = holds.copied(cx, copied);
    let told: FxHashSet<DefId> = (roots.iter().copied())
        .chain(list.iter().map(|x| x.closure))
        .collect();
    let installed = super::worker_late::Installed {
        copied: &copied,
        confined: holds.confined(),
        isolate: &isolate,
        app: app.as_ref(),
        roots: &roots,
        told: &told,
        values: &values,
        spans: &spans,
    };
    let walks = (&lits, Rc::new(uses), &mut ask);
    super::worker_late::check_late_writes(cx, installed, walks, &mut rets, &e1);
}

/// Has the app nothing that differs between the workers' copies: no module variable, no function
/// whose value is taken, which may be given properties, and no closure that captured and no
/// installed object that holds what can change? Most small servers are so, and nothing more is
/// asked about them.
fn nothing_changes(cx: &mut Ctx, (list, values): (&[Crossing], &[super::ValueInstall])) -> bool {
    let slot = |i: usize| app_slot(cx, DefId(i as u32));
    if list.iter().any(|x| x.held.is_some()) || cx.unit_defs().into_iter().any(slot) {
        return false;
    }
    // An object that is installed may change its own fields.
    let mut held: FxHashSet<TyId> = (values.iter().flat_map(|x| x.types.iter().copied())).collect();
    let fields: Vec<FnDef> = (program_classes(cx).into_iter())
        .filter_map(|c| initializers(cx, c))
        .collect();
    let mut taken = Taken { cx, found: false };
    for d in cx.unit_fns() {
        if !app_props(cx, d) {
            continue;
        }
        let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            continue;
        };
        walk::block(&f.body.block, &mut taken);
        if f.captures.is_empty() || !app_fn(cx, d) {
            continue;
        }
        let i = cx.fn_info(d);
        if !i.mutated_captures.is_empty() || !i.mutated_through.is_empty() {
            return false;
        }
        held.extend(super::holds::captured(f));
    }
    for i in cx.unit_defs() {
        let of_app = |g: &crate::defs::GlobalInfo| {
            let class = cx.modules.get(g.module).map(|m| m.worker_class);
            matches!(class, Some(WorkerClass::App | WorkerClass::Process))
        };
        let d = DefId(i as u32);
        if cx.global(d).is_some_and(of_app) {
            if let Some(e) = initializer(cx, d) {
                walk::expr(e, &mut taken);
            }
        }
    }
    for f in &fields {
        walk::block(&f.body.block, &mut taken);
    }
    if taken.found {
        return false;
    }
    // What a captured function captured is asked of itself.
    !held
        .into_iter()
        .any(|t| !super::types::fn_like(cx, t) && super::reach::changeable(cx, t))
}

/// Is the value of a declared function of the app's taken?
struct Taken<'a, 'm> {
    cx: &'a Ctx<'m>,
    found: bool,
}

impl Visit for Taken<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        self.found |= matches!(e.kind, E::FnRef(d, _) if app_props(self.cx, d));
    }
}

/// The code the installed values may run.
pub(super) struct Isolate {
    /// Its functions, the values themselves first.
    pub(super) fns: Vec<DefId>,
    /// The program's classes it makes, whose fields' initializers it runs.
    pub(super) classes: Vec<DefId>,
}

/// What the functions `roots` may run, themselves first. A call through a function value runs no
/// function that `uses` shows to be only named (`Uses::only_named`). Beside the calls written, a `new` runs the
/// initializers of the class's fields, and the hooks (`super::worker_implicit`) of each class
/// whose values the code makes, gets from a call, gives to std or replaces may run.
///
/// Not going into the functions of `stop`. `holds`: for the workers' code, a call
/// through a function value runs only those of the program's functions it says (`super::holds`).
pub(super) fn isolate_from(
    cx: &mut Ctx,
    lits: &Literals,
    uses: &Uses,
    roots: impl Iterator<Item = DefId>,
    stop: &FxHashSet<DefId>,
    mut holds: Option<&mut Holds>,
) -> Isolate {
    let by_name = targets::ByName::default();
    let defs = cx.defs.len();
    let is_std = |cx: &Ctx, m: usize| cx.modules[m].is_std;
    let mut seen: FxHashSet<DefId> = stop.clone();
    let mut types: FxHashSet<TyId> = FxHashSet::default();
    let mut out = Isolate {
        fns: vec![],
        classes: vec![],
    };
    let mut todo: Vec<DefId> = roots.collect();
    todo.reverse();
    // A function value of the program, no method: it runs where what the workers hold may hold it.
    let kept = |cx: &Ctx, g: DefId| match &cx.defs[g.0 as usize] {
        Some(Def::Fn(f)) => (f.self_ty.is_none() || !f.captures.is_empty()) && !library_fn(cx, g),
        _ => false,
    };
    let known = holds.is_some();
    // Function values a call may run if they get to the workers, and whether a library calls.
    let mut waiting: Vec<(DefId, bool)> = vec![];
    loop {
        let Some(d) = todo.pop() else {
            // What the workers hold is known once the code found so far was read.
            let Some(h) = &mut holds else { break };
            h.follow_captures(cx);
            waiting.retain(|(g, _)| !seen.contains(g));
            let (got, rest): (Vec<_>, _) =
                (waiting.into_iter()).partition(|&(g, library)| h.may_run(cx, g, library));
            if got.is_empty() {
                break;
            }
            (todo, waiting) = (got.into_iter().map(|(g, _)| g).collect(), rest);
            continue;
        };
        if !seen.insert(d) || out.fns.len() >= MAX_FNS {
            continue;
        }
        out.fns.push(d);
        debug_assert_eq!(
            cx.defs.len(),
            defs,
            "ICE: a definition made after its methods were listed by name"
        );
        let library = library_fn(cx, d);
        let std = cx.try_fn(d).is_none_or(|i| is_std(cx, i.module));
        let mut calls = Calls {
            gifts: known && !library,
            values_made: !std,
            ..Calls::default()
        };
        if let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] {
            walk::block(&f.body.block, &mut calls);
        }
        // The initializers of the classes made, and of those they make.
        let mut k = 0;
        while let Some(&class) = calls.news.get(k) {
            k += 1;
            calls.direct.extend(constructor(cx, class));
            for c in with_bases(cx, class) {
                let std = cx.adt(c).is_none_or(|a| is_std(cx, a.module));
                if std || out.classes.contains(&c) {
                    continue;
                }
                out.classes.push(c);
                if let Some(f) = initializers(cx, c) {
                    walk::block(&f.body.block, &mut calls);
                }
            }
        }
        if let Some(h) = &mut holds {
            held_by(cx, lits, (d, library), &calls, h);
        }
        let mut next: Vec<DefId> = calls.direct;
        next.extend(calls.globals.iter().filter_map(|&g| uses.held_by(g)));
        for (callee, args) in calls.slots {
            let recv = args.first().map(|a| a.ty);
            let t = targets::method_targets(cx, lits, &callee, &args);
            if t.is_none() {
                next.extend(targets::class_methods(cx, &callee, recv));
            }
            let t = t.or_else(|| targets::targets_by_name(cx, (lits, &by_name), &callee, recv));
            // A function value an object keeps in a field of that name gets there with the object.
            let t = t.into_iter().flatten().map(|(g, _)| g);
            let (values, methods): (Vec<_>, Vec<_>) = t.partition(|&g| known && kept(cx, g));
            next.extend(methods);
            waiting.extend(values.into_iter().map(|g| (g, library)));
        }
        for (fv, args) in calls.values {
            let (want, read, ret) = match cx.ty.kind(fv) {
                TyKind::FnPtr { params, ret, .. } => (params.clone(), Read::Typed, Some(*ret)),
                _ => (args, Read::Untyped, None),
            };
            // Those the program makes, whatever one made outside it does.
            let t = targets::program_values(cx, lits, &want, read);
            let gives = |cx: &Ctx, g| ret.is_none_or(|r| targets::returns(cx, g, r));
            let t = (t.into_iter()).filter(|&g| !uses.only_named(g) && gives(cx, g));
            let (ours, theirs): (Vec<_>, Vec<_>) =
                t.partition(|&g| holds.is_some() && !library_fn(cx, g));
            next.extend(theirs);
            waiting.extend(ours.into_iter().map(|g| (g, library)));
        }
        for member in calls.members {
            let t = any_targets(cx, lits, &member).into_iter();
            let (values, methods): (Vec<_>, Vec<_>) = t.partition(|&g| known && kept(cx, g));
            next.extend(methods);
            waiting.extend(values.into_iter().map(|g| (g, library)));
        }
        // std's own code is generic: its caller names the types of the values it gets.
        if !std {
            for (callee, tys) in calls.given {
                if callee.is_some_and(|g| cx.try_fn(g).is_some_and(|i| !is_std(cx, i.module))) {
                    continue;
                }
                calls.made.extend(tys);
            }
            for t in calls.made {
                for c in classes_in(cx, lits, t, &mut types) {
                    if cx.adt(c).is_some_and(|a| !is_std(cx, a.module)) {
                        next.extend(hook_methods(cx, c));
                        let fields = hook_fields(cx, lits, c);
                        let (ours, theirs): (Vec<_>, Vec<_>) = (fields.into_iter())
                            .partition(|&g| holds.is_some() && !library_fn(cx, g));
                        next.extend(theirs);
                        waiting.extend(ours.into_iter().map(|g| (g, false)));
                    }
                }
            }
        }
        next.retain(|g| !seen.contains(g));
        next.reverse();
        todo.extend(next);
    }
    out
}

/// Adds to `holds` what function `d` of the workers' code (`library`: a library's) finds in the
/// module variables it reads, and what it lets a library find: what the program's code gives one
/// or returns.
fn held_by(
    cx: &mut Ctx,
    lits: &Literals,
    (d, library): (DefId, bool),
    calls: &Calls,
    holds: &mut Holds,
) {
    let mut found: Vec<TyId> = vec![];
    for &g in &calls.globals {
        let Some((ty, module)) = (cx.global(g).filter(|v| v.stored)).map(|v| (v.ty, v.module))
        else {
            continue;
        };
        let app = cx.modules[module].worker_class == WorkerClass::App;
        match cx.scopes[module].is_library && !app {
            true => holds.add_library_variable(cx, ty, cx.scopes[module].is_std),
            false => holds.add_variable(cx, ty),
        }
    }
    if !library {
        found.extend(cx.try_fn(d).map(|i| i.ret));
        for (to, x) in &calls.gives {
            if let To::Thrown = to {
                x.types.iter().for_each(|&t| holds.add_thrown(cx, t));
            }
            if to.library(cx, lits) {
                found.extend(&x.types);
            }
        }
    }
    found.into_iter().for_each(|t| holds.add(cx, t));
}

/// The calls of a body, by kind (see [`isolate_from`]).
#[derive(Default)]
struct Calls {
    direct: Vec<DefId>,
    slots: Vec<(Callee, Vec<Expr>)>,
    /// A call through a function value: its type, and the arguments' types.
    values: Vec<(TyId, Vec<TyId>)>,
    news: Vec<DefId>,
    /// The module variables and constants it names.
    globals: Vec<DefId>,
    /// The members called by name on an `any`, or read or written there when the name is known.
    members: Vec<Member>,
    /// The types of the values it makes, gets from a call or replaces.
    made: Vec<TyId>,
    /// The types of the arguments of a direct call (its callee) or an intrinsic.
    given: Vec<(Option<DefId>, Vec<TyId>)>,
    /// What it gives away, by whom to (`super::holds`).
    gives: Vec<(To, Given)>,
    /// Whether `gives` is asked for: of the program's own code.
    gifts: bool,
    /// Whether `made` and `given` are: of code that isn't std's.
    values_made: bool,
}

impl Calls {
    fn make(&mut self, t: TyId) {
        if self.values_made {
            self.made.push(t);
        }
    }

    fn give(&mut self, to: Option<DefId>, args: &[Expr]) {
        if self.values_made {
            self.given.push((to, args.iter().map(|a| a.ty).collect()));
        }
    }
}

impl Visit for Calls {
    fn expr(&mut self, e: &Expr) {
        if self.gifts {
            self.gives.extend(gives(e));
        }
        match &e.kind {
            E::Call { callee, args } => {
                self.make(e.ty);
                match callee {
                    Callee::Def(d, _) => {
                        self.direct.push(*d);
                        self.give(Some(*d), args);
                    }
                    Callee::Virtual { .. } | Callee::Dyn { .. } | Callee::ParamMethod { .. } => {
                        self.slots.push((callee.clone(), args.clone()))
                    }
                    Callee::Indirect(fv) => {
                        (self.values).push((fv.ty, args.iter().map(|a| a.ty).collect()))
                    }
                    Callee::Intrinsic(i) => {
                        self.give(None, args);
                        let called = matches!(i, Intrinsic::AnyCall);
                        let member = any_member(callee, args);
                        self.members
                            .extend(member.filter(|m| called || m.is_some()));
                    }
                }
            }
            E::Closure(k) | E::FnRef(k, _) => self.direct.push(*k),
            E::New { def, .. } => {
                self.news.push(*def);
                self.make(e.ty);
            }
            E::Global(g) => self.globals.push(*g),
            E::Assign { place, .. } => self.make(place.ty),
            E::ToDyn { expr, .. } => self.make(expr.ty),
            _ => {}
        }
    }
}

/// The functions the program gives `Installed.spawnOn` and `spawnWith` (velt/task) to run: each runs in a
/// worker's isolate, with its copy of module state. `libraries`: those a library gives it too.
fn spawn_on_runs(cx: &mut Ctx, lits: &Literals, libraries: bool) -> Vec<DefId> {
    const OF: &str = "std/task/install::";
    let named = |d: DefId| cx.try_fn(d).is_some_and(|i| i.name.starts_with(OF));
    let mut callers: Vec<DefId> = (lits.calls.iter())
        .filter(|(_, to)| named(*to))
        .map(|(from, _)| *from)
        .chain(cx.unit_fns().into_iter().filter(|&d| named(d)))
        .collect();
    callers.sort_unstable_by_key(|d| d.0);
    callers.dedup();
    let mut out = vec![];
    for d in callers {
        if !libraries && in_library(cx, d) {
            continue;
        }
        let Some(Def::Fn(f)) = cx.defs[d.0 as usize].take() else {
            continue;
        };
        walk::block(&f.body.block, &mut SpawnOn { cx, out: &mut out });
        cx.defs[d.0 as usize] = Some(Def::Fn(f));
    }
    out
}

/// The functions a body gives `Installed.spawnOn` and `spawnWith`.
struct SpawnOn<'a, 'm> {
    cx: &'a Ctx<'m>,
    out: &'a mut Vec<DefId>,
}

impl Visit for SpawnOn<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        let E::Call {
            callee: Callee::Def(m, _),
            args,
        } = &e.kind
        else {
            return;
        };
        let installed = self
            .cx
            .try_fn(*m)
            .filter(|i| self.cx.modules[i.module].is_std);
        // The function comes after the object, the worker and `spawnWith`'s argument.
        let run = match installed.map(|i| i.name.as_str()) {
            Some("std/task/install::Installed.spawnOn") => args.get(2),
            Some("std/task/install::Installed.spawnWith") => args.get(3),
            _ => None,
        };
        if let Some(E::Closure(k) | E::FnRef(k, _)) = run.map(|a| &a.kind) {
            self.out.push(*k);
        }
    }
}

/// The changes body `f` makes to the app's module-level variables: an assignment to one, and
/// what [`changes`] finds with each standing for a root (`worker_roots`): of each, `every` one, or
/// the first.
pub(super) fn slot_changes(
    cx: &mut Ctx,
    f: &FnDef,
    rets: &mut Returns,
    (lits, ask): (&Rc<Literals>, &mut Asking),
    every: bool,
) -> Vec<(DefId, Site)> {
    let mut assigned = Assigned { cx, out: vec![] };
    walk::block(&f.body.block, &mut assigned);
    let mut out: Vec<(DefId, Site)> = vec![];
    for (d, span) in assigned.out {
        let name = slot_name(cx, d);
        let text = Site::assigned(&name);
        let view = false;
        out.push((d, Site { span, text, view }));
    }
    let r = rooted(cx, f, lits, rets);
    if r.roots.is_empty() {
        return out;
    }
    // The roots' reads carry no use mode (a module-level variable's read has none).
    let modeless = r.roots.keys().copied().collect();
    let held = |&(d, l): &(DefId, _)| match cx.try_fn(d) {
        Some(_) => Some((l, d)),
        None => Some((l, made(initializer(cx, d)?)?)),
    };
    let fns = r.slots.iter().filter_map(held).collect();
    if !ask.changes(cx, &r.copy, &r.roots, (&modeless, &fns)) {
        return out;
    }
    // One per body, as `check_crossing_changes` keeps one per callback.
    let mut memo = ask.memo(every);
    let mut found = vec![];
    changes(
        cx,
        &r.copy,
        &r.roots,
        &FxHashMap::default(),
        0,
        &mut memo,
        &mut found,
    );
    for (local, span, place, via, _) in found {
        let Some(&(d, _)) = r.slots.iter().find(|s| s.1 == local) else {
            continue;
        };
        let name = &r.copy.body.locals[local.0 as usize].name;
        out.push((d, Site::of(name, span, &place, via.as_deref())));
    }
    out
}

/// The app's variables a body assigns.
struct Assigned<'a, 'm> {
    cx: &'a Ctx<'m>,
    out: Vec<(DefId, Span)>,
}

impl Visit for Assigned<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        if let E::Assign { place, .. } | E::CompoundAssign { place, .. } = &e.kind {
            if let E::Global(d) = place.kind {
                if app_slot(self.cx, d) {
                    self.out.push((d, e.span));
                }
            }
        }
    }
}

pub(super) fn slot_name(cx: &Ctx, d: DefId) -> String {
    let name = (cx.global(d).map(|g| g.name.as_str()))
        .or_else(|| cx.try_fn(d).map(|i| i.name.as_str()))
        .unwrap_or("?");
    name.rsplit("::").next().unwrap_or(name).to_string()
}

/// The error for variable `slot` and the changes found (`at`: an install of the values).
fn report(cx: &mut Ctx, slot: DefId, sites: &[Site], at: Span) {
    let name = slot_name(cx, slot);
    let declared = declared(cx, slot);
    let what = changed(cx, slot, &name);
    let mut d = Diagnostic::error(
        format!("request handlers change {what}, but each worker would have its own copy of it"),
        sites[0].span,
    );
    if let Some(span) = declared {
        d = d.with_label(span, format!("`{name}` is declared here"));
    }
    for s in sites {
        d = d.with_label(
            s.span,
            format!("{}, in code that runs on every worker", s.text),
        );
    }
    d = d
        .with_label(at, "the handler is installed on the workers here")
        .with_note("Node keeps one copy for the whole process: a change made on one worker would not be seen on the others");
    let d = help_notes(cx, slot, &name, d);
    cx.error(d);
}

/// Where variable or function `slot` is declared.
pub(super) fn declared(cx: &Ctx, slot: DefId) -> Option<Span> {
    match cx.try_fn(slot) {
        Some(i) => Some(i.name_span),
        None => cx.global(slot).map(|g| g.src.span),
    }
}

/// What changes of `slot`, named `name`: of a function, a property.
pub(super) fn changed(cx: &Ctx, slot: DefId, name: &str) -> String {
    match cx.try_fn(slot) {
        Some(_) => format!("a property of the function `{name}`"),
        None => format!("`{name}`"),
    }
}

/// E1's and E2's ways out for variable `slot`, named `name`, added to `d`.
pub(super) fn help_notes(cx: &Ctx, slot: DefId, name: &str, d: Diagnostic) -> Diagnostic {
    // A dependency `workers.checked` names: `process` and `perWorker` take the package's own
    // modules.
    let function = cx.try_fn(slot);
    let module = (function.map(|i| i.module)).or_else(|| cx.global(slot).map(|g| g.module));
    let package = (module.and_then(|m| cx.modules.get(m))).and_then(|m| m.package.clone());
    // A function's properties have no process-wide copy (`workers.process` is for variables).
    if function.is_some() {
        let d = d.with_note("help: keep it in a module variable instead of on the function, in a file that `workers.process` in package.velt lists, or in a `shared(new Mutex(...))`");
        return match package {
            Some(p) => d.with_note(format!("help: or, if each worker may keep its own, leave `{p}` out of `workers.checked` in package.velt")),
            None => d.with_note("help: or, if each worker may keep its own (a cache), list the function's file in `workers.perWorker` in package.velt"),
        };
    }
    match package {
        Some(p) => d
            .with_note(format!("help: hold it in a value made for threads: `shared(new Mutex(...))` around what `{name}` holds"))
            .with_note(format!("help: or, if each worker may keep its own, leave `{p}` out of `workers.checked` in package.velt")),
        None => d
            .with_note(format!("help: keep one copy for the process, as Node does: list the file of `{name}` in `workers.process` in package.velt (requests take turns on it)"))
            .with_note(format!("help: or hold it in a value made for threads: `shared(new Mutex(...))` around what `{name}` holds"))
            .with_note("help: or, if each worker may keep its own (a cache), list the file in `workers.perWorker` in package.velt"),
    }
}
