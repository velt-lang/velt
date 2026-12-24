//! E1 (#5224): code that runs on the workers changes the app's module state. Each worker gets
//! its own copy of the program's module state when a value is installed on the workers
//! (velt/task `installOnWorkers`; `serve`'s handlers are not installed yet), so a change a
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

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, TyId, TyKind};
use crate::ownership::local_closures::walk::{self, Visit};

use super::changes::{changes, in_library, Memo};
use super::module_installs::initializer;
use super::reach::constructor;
use super::targets::{self, Literals, Read};
use super::worker_implicit::{
    any_member, any_targets, classes_in, hook_methods, initializers, with_bases, Member,
};
use super::worker_roots::{app_fn, app_slot, rooted, Returns};
use super::worker_uses::{made, Uses};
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

/// Report E1 for the values installed on the workers among `list` (module docs).
pub(super) fn check_worker_writes(cx: &mut Ctx, list: &[Crossing]) {
    let installed: Vec<&Crossing> = list.iter().filter(|x| x.installed).collect();
    let Some(&first) = installed.first() else {
        return;
    };
    let lits = std::rc::Rc::new(Literals::scan(cx));
    let mut roots: Vec<DefId> = installed.iter().map(|x| x.closure).collect();
    roots.extend(spawn_on_runs(cx));
    let uses = Uses::scan(cx, &lits);
    let isolate = isolate_code(cx, &lits, &uses, roots.into_iter());
    let mut found: FxHashMap<DefId, Vec<Site>> = FxHashMap::default();
    let mut order: Vec<DefId> = vec![];
    let mut rets = Returns::default();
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
        // One per body, as `check_crossing_changes` keeps one per callback.
        let mut memo = Memo {
            lits: lits.clone(),
            held: true,
            ..Memo::default()
        };
        let sites = slot_changes(cx, &f, &mut rets, &mut memo);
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
    super::worker_late::check_late_writes(cx, &isolate, (&lits, uses), &mut rets, &e1, &installed);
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
pub(super) fn isolate_code(
    cx: &mut Ctx,
    lits: &Literals,
    uses: &Uses,
    roots: impl Iterator<Item = DefId>,
) -> Isolate {
    let is_std = |cx: &Ctx, m: usize| cx.modules[m].is_std;
    let mut seen: FxHashSet<DefId> = FxHashSet::default();
    let mut types: FxHashSet<TyId> = FxHashSet::default();
    let mut out = Isolate {
        fns: vec![],
        classes: vec![],
    };
    let mut todo: Vec<DefId> = roots.collect();
    todo.reverse();
    while let Some(d) = todo.pop() {
        if !seen.insert(d) || out.fns.len() >= MAX_FNS {
            continue;
        }
        out.fns.push(d);
        let mut calls = Calls::default();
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
        let mut next: Vec<DefId> = calls.direct;
        next.extend(calls.globals.iter().filter_map(|&g| uses.held_by(g)));
        for (callee, args) in calls.slots {
            if let Some(t) = targets::method_targets(cx, lits, &callee, &args) {
                next.extend(t.into_iter().map(|(g, _)| g));
            }
        }
        for (fv, args) in calls.values {
            let (want, read) = match cx.ty.kind(fv) {
                TyKind::FnPtr { params, .. } => (params.clone(), Read::Typed),
                _ => (args, Read::Untyped),
            };
            if let Some(t) = targets::value_targets(cx, lits, &want, read, 0) {
                next.extend(
                    t.into_iter()
                        .map(|(g, _)| g)
                        .filter(|&g| !uses.only_named(g)),
                );
            }
        }
        for member in calls.members {
            next.extend(any_targets(cx, lits, &member));
        }
        // std's own code is generic: its caller names the types of the values it gets.
        if cx.try_fn(d).is_some_and(|i| !is_std(cx, i.module)) {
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

/// The calls of a body, by kind (see [`isolate_code`]).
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
}

impl Visit for Calls {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Call { callee, args } => {
                self.made.push(e.ty);
                let tys = || args.iter().map(|a| a.ty).collect::<Vec<_>>();
                match callee {
                    Callee::Def(d, _) => {
                        self.direct.push(*d);
                        self.given.push((Some(*d), tys()));
                    }
                    Callee::Virtual { .. } | Callee::Dyn { .. } | Callee::ParamMethod { .. } => {
                        self.slots.push((callee.clone(), args.clone()))
                    }
                    Callee::Indirect(fv) => self.values.push((fv.ty, tys())),
                    Callee::Intrinsic(i) => {
                        self.given.push((None, tys()));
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
                self.made.push(e.ty);
            }
            E::Global(g) => self.globals.push(*g),
            E::Assign { place, .. } => self.made.push(place.ty),
            E::ToDyn { expr, .. } => self.made.push(expr.ty),
            _ => {}
        }
    }
}

/// The functions the program gives `Installed.spawnOn` (velt/task) to run: each runs in a
/// worker's isolate, with its copy of module state.
fn spawn_on_runs(cx: &mut Ctx) -> Vec<DefId> {
    let mut out = vec![];
    for d in cx.unit_fns() {
        if in_library(cx, d) {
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

/// The functions a body gives `Installed.spawnOn`.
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
        let spawn_on = self.cx.try_fn(*m).is_some_and(|i| {
            i.name == "std/task/install::Installed.spawnOn" && self.cx.modules[i.module].is_std
        });
        if let (true, Some(E::Closure(k) | E::FnRef(k, _))) =
            (spawn_on, args.get(2).map(|a| &a.kind))
        {
            self.out.push(*k);
        }
    }
}

/// The changes body `f` makes to the app's module-level variables: an assignment to one, and
/// what [`changes`] finds with each standing for a root (`worker_roots`).
pub(super) fn slot_changes(
    cx: &mut Ctx,
    f: &FnDef,
    rets: &mut Returns,
    memo: &mut Memo,
) -> Vec<(DefId, Site)> {
    let mut assigned = Assigned { cx, out: vec![] };
    walk::block(&f.body.block, &mut assigned);
    let mut out: Vec<(DefId, Site)> = vec![];
    for (d, span) in assigned.out {
        let name = slot_name(cx, d);
        let text = format!("`{name}` is assigned here");
        let view = false;
        out.push((d, Site { span, text, view }));
    }
    let lits = memo.lits.clone();
    let r = rooted(cx, f, &lits, rets);
    if r.roots.is_empty() {
        return out;
    }
    // The roots' reads carry no use mode (a module-level variable's read has none).
    memo.modeless = r.roots.keys().copied().collect();
    let held = |&(d, l): &(DefId, _)| Some((l, made(initializer(cx, d)?)?));
    memo.fns = r.slots.iter().filter_map(held).collect();
    let mut found = vec![];
    changes(
        cx,
        &r.copy,
        &r.roots,
        &FxHashMap::default(),
        0,
        memo,
        &mut found,
    );
    for (local, span, place, via, _) in found {
        let Some(&(d, _)) = r.slots.iter().find(|s| s.1 == local) else {
            continue;
        };
        // A place not written as such (a variable given as an `any`, `Reflect.set(stats, …)`)
        // is named by the variable it is reached from.
        let name = &r.copy.body.locals[local.0 as usize].name;
        let view = via.as_deref() == Some(super::views::HELD_VIEW);
        let text = match via {
            Some(via) if place == "…" => {
                format!("`{via}` changes `{name}`, or a value it holds, here")
            }
            Some(via) => format!("`{via}` changes `{place}` here"),
            None => format!("`{place}` is written here"),
        };
        out.push((d, Site { span, text, view }));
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

/// The package of dependency module path `path` (`pkg/sub`, `@scope/pkg/sub`).
fn package_of(path: &str) -> String {
    let n = if path.starts_with('@') { 2 } else { 1 };
    path.split('/').take(n).collect::<Vec<_>>().join("/")
}

pub(super) fn slot_name(cx: &Ctx, d: DefId) -> String {
    let name = cx.global(d).map(|g| g.name.as_str()).unwrap_or("?");
    name.rsplit("::").next().unwrap_or(name).to_string()
}

/// The error for variable `slot` and the changes found (`at`: an install of the values).
fn report(cx: &mut Ctx, slot: DefId, sites: &[Site], at: &Crossing) {
    let name = slot_name(cx, slot);
    let declared = cx.global(slot).map(|g| g.src.span);
    let mut d = Diagnostic::error(
        format!("request handlers change `{name}`, but each worker would have its own copy of it"),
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
        .with_label(at.at, "the handler is installed on the workers here")
        .with_note("Node keeps one copy for the whole process: a change made on one worker would not be seen on the others");
    let d = help_notes(cx, slot, &name, d);
    cx.error(d);
}

/// E1's and E2's ways out for variable `slot`, named `name`, added to `d`.
pub(super) fn help_notes(cx: &Ctx, slot: DefId, name: &str, d: Diagnostic) -> Diagnostic {
    // A dependency `workers.checked` names: `process` and `perWorker` take the package's own
    // modules.
    let package = (cx.global(slot).and_then(|g| cx.modules.get(g.module)))
        .filter(|m| m.is_dependency())
        .map(|m| package_of(&m.path));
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
