//! E1 (#5224): code that runs on the workers changes the app's module state. Each worker gets
//! its own copy of the program's module state when a value is installed on the workers
//! (velt/task `installOnWorkers`, which `serve` calls for its handler), so a change a request
//! handler makes to a module-level variable is made to its worker's copy: Node, with one copy
//! for the whole process, would see it on every request. Such a change is an error unless the
//! variable's module says where its state lives (`package.velt` `workers`: `process` keeps one
//! copy, `perWorker` accepts a copy per worker) or it holds a value made for threads.
//!
//! The code checked is every function the installed values may run: direct calls, closures and
//! functions they make as values, methods a call through a slot may pick, constructors, and the
//! program's function values a call through a function value may run (`targets`). In it, a
//! change is what [`super::changes`] finds for a captured value, with the app's module-level
//! variables as roots (a field or element written, a mutating call, a call of a function that
//! changes the argument), and an assignment to the variable itself. The app's variables are
//! those of the program's modules and of the dependencies `workers.checked` names
//! (`WorkerClass::App`).

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, FnDef, LocalDef, LocalId, TyId, TyKind, UseMode,
};
use crate::ownership::local_closures::walk::{self, Visit};
use crate::visit::VisitMut;
use crate::WorkerClass;

use super::changes::{changes, in_library, Memo, Root, Roots};
use super::reach::constructor;
use super::targets::{self, Literals, Read};
use super::Crossing;

/// Functions deeper than this in the call graph from an installed value are not followed.
const MAX_FNS: usize = 100_000;

/// One change found: where, and what it says.
struct Site {
    span: Span,
    text: String,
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
    let fns = isolate_code(cx, &lits, roots.into_iter());
    let mut found: FxHashMap<DefId, Vec<Site>> = FxHashMap::default();
    let mut order: Vec<DefId> = vec![];
    for d in fns {
        // Only the app's code names the app's variables; a library's may change one it is
        // given, which the walk of its caller finds by the modes of the library's parameters.
        let app = cx.try_fn(d).map(|i| i.module);
        if !app.is_some_and(|m| cx.modules[m].worker_class == WorkerClass::App) {
            continue;
        }
        let Some(Def::Fn(f)) = cx.defs[d.0 as usize].take() else {
            continue;
        };
        // One per body, as `check_crossing_changes` keeps one per callback.
        let mut memo = Memo {
            lits: lits.clone(),
            ..Memo::default()
        };
        let sites = slot_changes(cx, &f, &mut memo);
        cx.defs[d.0 as usize] = Some(Def::Fn(f));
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
    for slot in order {
        report(cx, slot, &found[&slot], first);
    }
}

/// The functions the installed values may run, the values themselves first.
fn isolate_code(cx: &mut Ctx, lits: &Literals, roots: impl Iterator<Item = DefId>) -> Vec<DefId> {
    let mut seen: FxHashSet<DefId> = FxHashSet::default();
    let mut out = vec![];
    let mut todo: Vec<DefId> = roots.collect();
    todo.reverse();
    while let Some(d) = todo.pop() {
        if !seen.insert(d) || out.len() >= MAX_FNS {
            continue;
        }
        out.push(d);
        let Some(Def::Fn(f)) = cx.defs[d.0 as usize].take() else {
            continue;
        };
        let mut calls = Calls::default();
        walk::block(&f.body.block, &mut calls);
        cx.defs[d.0 as usize] = Some(Def::Fn(f));
        let mut next: Vec<DefId> = calls.direct;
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
                next.extend(t.into_iter().map(|(g, _)| g));
            }
        }
        for class in calls.news {
            next.extend(constructor(cx, class));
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
}

impl Visit for Calls {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Call { callee, args } => match callee {
                Callee::Def(d, _) => self.direct.push(*d),
                Callee::Virtual { .. } | Callee::Dyn { .. } | Callee::ParamMethod { .. } => {
                    self.slots.push((callee.clone(), args.clone()))
                }
                Callee::Indirect(fv) => self
                    .values
                    .push((fv.ty, args.iter().map(|a| a.ty).collect())),
                _ => {}
            },
            E::Closure(k) | E::FnRef(k, _) => self.direct.push(*k),
            E::New { def, .. } => self.news.push(*def),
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

/// Is `d` a module-level variable of the app's (module docs)?
fn app_slot(cx: &Ctx, d: DefId) -> bool {
    cx.global(d).is_some_and(|g| {
        g.stored
            && g.name != velt_syntax::ast::IMPORT_META
            && (cx.modules.get(g.module)).is_some_and(|m| m.worker_class == WorkerClass::App)
    })
}

/// The changes body `f` makes to the app's module-level variables: an assignment to one, and
/// what [`changes`] finds with each standing for a root.
fn slot_changes(cx: &mut Ctx, f: &FnDef, memo: &mut Memo) -> Vec<(DefId, Site)> {
    let mut slots = Slots {
        cx,
        used: vec![],
        assigned: vec![],
    };
    walk::block(&f.body.block, &mut slots);
    let Slots { used, assigned, .. } = slots;
    let mut out: Vec<(DefId, Site)> = vec![];
    for (d, span) in assigned {
        let name = slot_name(cx, d);
        let text = format!("`{name}` is assigned here");
        out.push((d, Site { span, text }));
    }
    if used.is_empty() {
        return out;
    }
    // A copy of the body where each variable reads as a local of its own, a root.
    let mut copy = f.clone();
    let mut locals: FxHashMap<DefId, LocalId> = FxHashMap::default();
    let mut roots: Roots = FxHashMap::default();
    for &d in &used {
        let Some(g) = cx.global(d) else { continue };
        let local = LocalId(copy.body.locals.len() as u32);
        copy.body.locals.push(LocalDef {
            name: g.name.clone(),
            ty: g.ty,
            mutable: true,
            boxed: false,
            weak: false,
            span: g.src.span,
        });
        locals.insert(d, local);
        roots.insert(local, (Root { local, ty: g.ty }, true));
    }
    crate::visit::block(&mut copy.body.block, &mut AsLocals(&locals));
    let mut found = vec![];
    changes(
        cx,
        &copy,
        &roots,
        &FxHashMap::default(),
        0,
        memo,
        &mut found,
    );
    for (local, span, place, via, _) in found {
        let Some((&d, _)) = locals.iter().find(|(_, &l)| l == local) else {
            continue;
        };
        let text = match via {
            Some(via) => format!("`{via}` changes `{place}` here"),
            None => format!("`{place}` is written here"),
        };
        out.push((d, Site { span, text }));
    }
    out
}

/// The app's variables a body uses, and those it assigns.
struct Slots<'a, 'm> {
    cx: &'a Ctx<'m>,
    used: Vec<DefId>,
    assigned: Vec<(DefId, Span)>,
}

impl Visit for Slots<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Global(d) if app_slot(self.cx, *d) && !self.used.contains(d) => self.used.push(*d),
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                if let E::Global(d) = place.kind {
                    if app_slot(self.cx, d) {
                        self.assigned.push((d, e.span));
                    }
                }
            }
            _ => {}
        }
    }
}

/// Makes each variable of the map a read of its local.
struct AsLocals<'a>(&'a FxHashMap<DefId, LocalId>);

impl VisitMut for AsLocals<'_> {
    fn expr(&mut self, e: &mut Expr) {
        if let E::Global(d) = e.kind {
            if let Some(&l) = self.0.get(&d) {
                e.kind = E::Local(l, UseMode::Borrow);
            }
        }
    }
}

/// The package of dependency module path `path` (`pkg/sub`, `@scope/pkg/sub`).
fn package_of(path: &str) -> String {
    let n = if path.starts_with('@') { 2 } else { 1 };
    path.split('/').take(n).collect::<Vec<_>>().join("/")
}

fn slot_name(cx: &Ctx, d: DefId) -> String {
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
    // A dependency `workers.checked` names: `process` and `perWorker` take the package's own
    // modules.
    let package = (cx.global(slot).and_then(|g| cx.modules.get(g.module)))
        .filter(|m| m.is_dependency)
        .map(|m| package_of(&m.path));
    d = match package {
        Some(p) => d
            .with_note(format!("help: hold it in a value made for threads: `shared(new Mutex(...))` around what `{name}` holds"))
            .with_note(format!("help: or, if each worker may keep its own, leave `{p}` out of `workers.checked` in package.velt")),
        None => d
            .with_note(format!("help: keep one copy for the process, as Node does: list the file of `{name}` in `workers.process` in package.velt (requests take turns on it)"))
            .with_note(format!("help: or hold it in a value made for threads: `shared(new Mutex(...))` around what `{name}` holds"))
            .with_note("help: or, if each worker may keep its own (a cache), list the file in `workers.perWorker` in package.velt"),
    };
    cx.error(d);
}
