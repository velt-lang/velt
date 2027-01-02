//! Module state (#76): module-level `let`s become slots of one process-wide tuple
//! (hir_encodings.md "Module state"). Slots are numbered in Node's module evaluation order: a
//! depth-first walk over each module's imports in source order, a module after the modules it
//! imports, and its own declarations in source order. The state's initializer evaluates them
//! in that order, so an initializer that always reads a `let` whose initializer has not run yet
//! is an error, as Node throws a `ReferenceError` there (a read only some runs reach stops with
//! that error at run time).

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Diagnostic;

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{self, DefId, ExprKind as E, TyId, TyKind};
use crate::visit::Detached;

#[path = "module_state_reads.rs"]
mod always;
#[path = "module_state_any.rs"]
mod any_uses;
#[path = "module_state_facts.rs"]
mod facts;
#[path = "module_state_finer.rs"]
mod finer;
#[path = "locked_plain.rs"]
mod locked_plain;
#[path = "locked_props.rs"]
mod locked_props;
#[path = "module_state_made.rs"]
mod made;
#[path = "module_state_order.rs"]
mod order;
#[path = "module_state_reach.rs"]
mod reach;
#[path = "module_state_says.rs"]
mod says;

use crate::replaced_holders::implicit::{Implicit, Runs};
use facts::Facts;
pub(crate) use facts::StateFacts;
use reach::{propagate, vars_reached, via};
pub(crate) use says::{called_by_c, each_lock_fact, LockFact};

/// The reach graph's node for any generator body (`Facts::any_generator`): no definition has
/// this id.
const ANY_GENERATOR: DefId = DefId(u32::MAX);

/// The work `check_locked_access` has done in this process, for the tests that bound how it
/// grows (`tests/scaling.rs`): the edges of the reach graphs it built and the steps its walks
/// took.
static WORK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn count_work(n: usize) {
    WORK.fetch_add(n as u64, std::sync::atomic::Ordering::Relaxed);
}

/// See [`WORK`].
pub fn locked_access_work() -> u64 {
    WORK.load(std::sync::atomic::Ordering::Relaxed)
}

/// The constants of std's unit that are stored, as its own check listed them (`Summaries::slots`, which
/// leaves out the classes' values); `None` in a check without one.
fn stored_of_unit(cx: &Ctx) -> Option<rustc_hash::FxHashSet<DefId>> {
    if cx.units_stage != crate::units::Stage::App {
        return None;
    }
    let mut all = class_value_set(cx);
    all.extend(cx.unit_sums.slots.iter().copied());
    Some(all)
}

/// The module-level `let`s in initialization order (empty when there are none); reports reads
/// of a `let` before its initializer runs.
pub(crate) fn order(cx: &mut Ctx) -> Vec<DefId> {
    crate::linked::keep_edges(cx);
    // In a check by units, std is held whole: a std module the program does not link has no
    // state when it runs (`crate::linked`).
    let linked = crate::linked::linked(cx);
    // Of std's unit, the stored constants of the linked modules (`lazy_std::defs_of_modules`): reading
    // the others would decode them.
    let in_linked = |m: usize| linked.get(m).copied().unwrap_or(true);
    let globals =
        crate::body::lazy_std::defs_of_modules(cx, crate::units::kind::GLOBAL, &in_linked);
    let stored = stored_of_unit(cx);
    let may_be = |i: usize| {
        let d = DefId(i as u32);
        d.0 >= cx.unit_base || stored.as_ref().is_none_or(|s| s.contains(&d))
    };
    let lets: Vec<(usize, u32, DefId)> = (globals.into_iter())
        .filter(|&i| may_be(i))
        .map(|i| (i, &cx.info[i]))
        .filter_map(|(i, d)| match d {
            // `import.meta` exists before the module's code runs (at its first use's position).
            DefInfo::Global(g) if g.stored => {
                let start = match g.name == velt_syntax::ast::IMPORT_META {
                    true => 0,
                    false => g.src.span.lo,
                };
                Some((g.module, start, DefId(i as u32)))
            }
            _ => None,
        })
        .filter(|(m, ..)| linked[*m] || !cx.modules[*m].is_std)
        .collect();
    if lets.is_empty() {
        return Vec::new();
    }
    let class_values = class_value_set(cx);
    // The classes' values exist before any of their module's code runs (they read nothing,
    // `body::expr::ctor_values`, `ctor_objects`): at its start, also when the root file's
    // slots are initialized among its statements (`defer_root`), which go by these positions.
    let lets: Vec<(usize, u32, DefId)> = lets
        .into_iter()
        .map(|(m, start, d)| (m, if class_values.contains(&d) { 0 } else { start }, d))
        .collect();
    // The modules whose slots module `m`'s initializers always read.
    let reads_of = |m: usize| {
        let mut read = Vec::new();
        for (_, _, d) in lets.iter().filter(|(of, ..)| *of == m) {
            let Some(init) = cx.global(*d).and_then(|g| g.init.as_ref()) else {
                continue;
            };
            always::reads(init, &mut |r, _| {
                if let Some(g) = cx.global(r).filter(|g| g.stored) {
                    read.push(g.module);
                }
            });
        }
        read
    };
    let (modules, evaluated, reached) = order::module_order(cx, &reads_of);
    let rank: FxHashMap<usize, usize> = modules.iter().enumerate().map(|(i, m)| (*m, i)).collect();
    // A module no value import reaches is never evaluated: its top-level statements don't run,
    // and neither do the initializers of a module imported only for its types. (A module no
    // import reaches, such as the standard library's, keeps its slots: code may use them.)
    let skipped: FxHashSet<DefId> = lets
        .iter()
        .filter(|(m, _, d)| {
            !evaluated[*m]
                && (crate::module_scripts::is_script(cx, *d)
                    || (reached[*m] && !cx.modules[*m].is_std))
        })
        .map(|(_, _, d)| *d)
        .collect();
    let skipped = unread_elsewhere(cx, skipped);
    let mut sorted: Vec<_> = lets
        .into_iter()
        .filter(|(_, _, d)| !skipped.contains(d))
        .collect();
    // The properties of `globalThis` exist before any module runs (`crate::global_this`), and
    // so do the classes' values, which read nothing (`body::expr::ctor_values`).
    sorted.sort_by_key(|(m, start, d)| {
        let rank = rank.get(m).copied().unwrap_or(usize::MAX);
        let first = cx.global_props.is_slot(*d) || class_values.contains(d);
        (!first, rank, *start)
    });
    let order: Vec<DefId> = sorted.into_iter().map(|(_, _, d)| d).collect();
    let pos: FxHashMap<DefId, usize> = order.iter().enumerate().map(|(i, d)| (*d, i)).collect();
    for (i, &d) in order.iter().enumerate() {
        let Some(g) = cx.global(d) else { continue };
        let Some(init) = g.init.as_ref() else {
            continue;
        };
        // `export default expr;` is the constant `default` (#1916).
        let shown = |n: String| match n.as_str() {
            "default" => "the default export".to_string(),
            _ => format!("`{n}`"),
        };
        let name = shown(g.name.clone());
        let mut early = Vec::new();
        // Only a read that always runs: any other stops at run time if it does run.
        always::reads(init, &mut |r, span| {
            if pos.get(&r).is_some_and(|&j| j >= i) {
                early.push((r, span));
            }
        });
        for (r, span) in early {
            // `export default x;` above `x`: `script_tdz` said so already.
            let said = |d: &Diagnostic| d.labels.first().is_some_and(|l| l.span == span);
            if cx.diags.iter().any(said) {
                continue;
            }
            let other = shown(cx.global(r).map(|g| g.name.clone()).unwrap_or_default());
            cx.error(
                Diagnostic::error(format!("{other} is read before its initializer runs"), span)
                    .with_note(format!(
                        "module state is initialized in order, and {name}'s initializer \
                         runs first (JavaScript throws a `ReferenceError` here)"
                    )),
            );
        }
    }
    order
}

/// The slots of `skipped` that no code that may run reads: none of another module's code,
/// and no interface's default method (which an object of another module may run).
fn unread_elsewhere(cx: &mut Ctx, mut skipped: FxHashSet<DefId>) -> FxHashSet<DefId> {
    if skipped.is_empty() {
        return skipped;
    }
    let module_of = |cx: &Ctx, d: DefId| cx.global(d).map(|g| g.module);
    let mut read: Vec<(DefId, usize, bool)> = vec![];
    for i in 0..cx.info.len() {
        let (module, iface_default, e) = match (&cx.info[i], cx.defs.get(i)) {
            (DefInfo::Fn(f), Some(Some(hir::Def::Fn(def)))) => (
                f.module,
                f.kind == crate::defs::FnKind::IfaceDefault,
                hir::Expr {
                    kind: E::Block(def.body.block.clone()),
                    ty: cx.ty.unit,
                    span: velt_common::Span::DUMMY,
                },
            ),
            (DefInfo::Global(g), _) => match &g.init {
                Some(init) => (g.module, false, init.clone()),
                None => continue,
            },
            _ => continue,
        };
        reads(&e, &mut |r, _| {
            if skipped.contains(&r) {
                read.push((r, module, iface_default));
            }
        });
    }
    for (r, module, iface_default) in read {
        if iface_default || module_of(cx, r) != Some(module) {
            skipped.remove(&r);
        }
    }
    skipped
}

/// A module's imports in evaluation order: specifier, path, whether the import evaluates the
/// module.
pub(crate) type Imports<'a> = Vec<(&'a str, &'a str, bool)>;

/// Module `m`'s imports in evaluation order: specifier, path, and whether the import evaluates the
/// module ([`evaluates`]). First its JSX runtime, whose import TypeScript writes above the module's
/// own; then those in source order. A stub of a std module (`units::disk`: no items, no imports of
/// its own) has those std's unit had (`Ctx::unit_imports`).
pub(crate) fn module_imports<'a>(cx: &'a Ctx, m: usize) -> Imports<'a> {
    let module = &cx.modules[m];
    match cx.unit_imports.get(m) {
        Some(unit) if module.is_std && module.imports.is_empty() && !unit.is_empty() => {
            unit.clone()
        }
        _ => {
            let runtime = module.jsx_runtime.as_deref().map(|path| (path, path, true));
            let own = (module.imports.iter())
                .map(|(spec, path)| (spec.as_str(), path.as_str(), evaluates(module, spec)));
            runtime.into_iter().chain(own).collect()
        }
    }
}

/// Does `module` import `spec` for more than its types: an import or re-export of `spec` that
/// TypeScript keeps (not `import type { … }`, nor one whose every name is `type`), or a
/// side-effect `import "spec"`?
pub(crate) fn evaluates(module: &crate::SourceModule, spec: &str) -> bool {
    module.ast.items.iter().any(|it| match &it.kind {
        velt_syntax::ast::ItemKind::Import(imp) if imp.from == spec => {
            !imp.type_only && imp.namespace.is_some()
                || imp.all
                || (imp.names.is_empty() && !imp.type_only)
                || imp.names.iter().any(|n| !n.type_only)
        }
        _ => false,
    })
}

/// Does `e` read a module `let` directly?
pub(crate) fn reads_state(cx: &Ctx, e: &hir::Expr) -> bool {
    let mut found = false;
    reads(e, &mut |d, _| {
        found |= cx.global(d).is_some_and(|g| g.mutable);
    });
    found
}

/// Every module global `e` reads directly.
fn reads(e: &hir::Expr, f: &mut dyn FnMut(DefId, velt_common::Span)) {
    let mut e = e.clone();
    struct V<'a>(&'a mut dyn FnMut(DefId, velt_common::Span));
    impl crate::visit::VisitMut for V<'_> {
        fn expr(&mut self, e: &mut hir::Expr) {
            if let E::Global(d) = e.kind {
                (self.0)(d, e.span);
            }
        }
    }
    crate::visit::expr(&mut e, &mut V(f));
}

/// In a build by units: the live constants of std's modules, those made for the program too (a class's
/// object), that are kept in module state and have no slot there, as the program doesn't link their
/// module (`crate::linked`). Nothing should read one, and each use would evaluate it again and find
/// another object: lowering refuses one it meets (`hir::Program::unchecked`), and the program is
/// built whole.
pub(crate) fn without_slot(cx: &mut Ctx) -> Vec<DefId> {
    if !cx.units || cx.units_stage != crate::units::Stage::App {
        return vec![];
    }
    let live = crate::body::lazy_std::units_live_set(cx);
    let slots: FxHashSet<DefId> = cx.module_slots.iter().copied().collect();
    let kept = |d: DefId| {
        cx.global(d)
            .is_some_and(|g| g.stored && cx.modules[g.module].is_std)
    };
    let own = (cx.unit_base..cx.info.len() as u32).map(DefId);
    (live.set().iter().copied().filter(|d| d.0 < cx.unit_base))
        .chain(own)
        .filter(|&d| !slots.contains(&d) && kept(d))
        .collect()
}

/// The program's module state, with each slot's global marked (`GlobalDef::is_slot`); the root
/// file's slots are initialized by its top-level statements (`entry`, [`defer_root`]).
pub(crate) fn build(cx: &mut Ctx, entry: Option<DefId>) -> Option<hir::ModuleState> {
    if cx.module_slots.is_empty() {
        return None;
    }
    let mut slots = cx.module_slots.clone();
    // In a check by units, std's slots that the program's code reaches (the code lazy std
    // would have checked, `units_live_set`): the program links more std modules than run
    // (`crate::linked`), and initializing their state would run, and build, std code no program
    // code reaches, and demand hooks that code demands (a module's `performance.now()`).
    if cx.units && cx.units_stage == crate::units::Stage::App {
        let live = crate::body::lazy_std::units_live_set(cx);
        let base = cx.unit_base;
        slots.retain(|d| d.0 >= base || live.contains(d));
        cx.module_slots = slots.clone();
        if slots.is_empty() {
            return None;
        }
    }
    let mut tys = Vec::with_capacity(slots.len());
    for &d in &slots {
        let Some(Some(hir::Def::Global(g))) = cx.defs.get_mut(d.0 as usize) else {
            panic!("ICE: module state slot is not a global");
        };
        g.is_slot = true;
        tys.push(g.ty);
    }
    let ty = cx.ty.intern(TyKind::Tuple(tys));
    let deferred = defer_root(cx, entry, &slots);
    let process = (slots.iter().enumerate())
        .filter(|(_, &d)| {
            let m = cx.global(d).map(|g| g.module);
            m.and_then(|m| cx.modules.get(m))
                .is_some_and(|m| m.worker_class == crate::WorkerClass::Process)
        })
        .map(|(i, _)| i as u32)
        .collect();
    let mut fns: Vec<DefId> = (cx.unit_fns().into_iter())
        .filter(|&d| crate::ownership::app_props(cx, d))
        .collect();
    fns.sort_unstable_by_key(|d| d.0);
    Some(hir::ModuleState {
        ty,
        slots,
        keys: vec![],
        gone: vec![],
        deferred,
        process,
        fns,
    })
}

/// In Node the root file's declarations are evaluated in source order with its top-level
/// statements (#1438): `g.x = 6; class C { static readonly Y = g.x }` gives `C.Y` 6. So when the
/// entry `main` holds the root file's statements, its slots (the last ones: the root module is
/// evaluated last) are initialized there, each run of them before the first statement that
/// follows it ([`hir::Intrinsic::InitSlots`]); a statement reaching a slot that is not
/// initialized yet stops with Node's `ReferenceError`, as any read before initialization does.
/// The first deferred slot (`slots.len()` when none is). A slot whose initializer awaits is evaluated by `main`
/// itself, which is `async` then (#1450): its `InitSlots` has the value.
fn defer_root(cx: &mut Ctx, entry: Option<DefId>, slots: &[DefId]) -> u32 {
    let none = slots.len() as u32;
    let Some(main) = entry.filter(|_| crate::module_scripts::is_root_script(cx, cx.root)) else {
        return none;
    };
    let is_root = |d: DefId| {
        cx.global(d)
            .is_some_and(|g| g.module == cx.root && g.name != velt_syntax::ast::IMPORT_META)
            && !cx.global_props.is_slot(d)
    };
    let Some(from) = slots.iter().position(|&d| is_root(d)) else {
        return none;
    };
    if !slots[from..].iter().all(|&d| is_root(d)) {
        return none;
    }
    let class_values = class_value_set(cx);
    let starts: Vec<u32> = slots[from..]
        .iter()
        .map(|&d| match class_values.contains(&d) {
            // Before the file's first statement (`order`).
            true => 0,
            false => cx.global(d).map_or(0, |g| g.src.span.lo),
        })
        .collect();
    // Those that await are evaluated here, in `main` itself, each on its own.
    let mut awaited: Vec<Option<(hir::Expr, Vec<Detached>)>> = (slots[from..].iter())
        .map(|&d| {
            let g = cx
                .global(d)
                .filter(|g| crate::module_scripts::awaits(cx, g))?;
            let mut init = g.init.clone()?;
            let locals = crate::visit::detached_locals(&mut init);
            Some((init, locals))
        })
        .collect();
    let (unit, unknown) = (cx.ty.unit, cx.ty.error);
    let Some(Some(hir::Def::Fn(f))) = cx.defs.get_mut(main.0 as usize) else {
        return none;
    };
    let stmts = std::mem::take(&mut f.body.block.stmts);
    let locals = &mut f.body.locals;
    let mut out = Vec::with_capacity(stmts.len() + 2);
    let mut next = 0;
    let mut init_to = |out: &mut Vec<hir::Stmt>, next: &mut usize, upto: Option<u32>| {
        let before = |i: usize| i < starts.len() && upto.is_none_or(|lo| starts[i] < lo);
        while before(*next) {
            let start = *next;
            *next += 1;
            let args = match awaited[start].take() {
                Some((init, own)) => vec![in_body(locals, init, own, unknown)],
                None => {
                    while before(*next) && awaited[*next].is_none() {
                        *next += 1;
                    }
                    vec![]
                }
            };
            let (a, b) = ((from + start) as u32, (from + *next) as u32);
            let span = velt_common::Span::DUMMY;
            let call = hir::Expr {
                kind: E::Call {
                    callee: hir::Callee::Intrinsic(hir::Intrinsic::InitSlots(a, b)),
                    args,
                },
                ty: unit,
                span,
            };
            out.push(hir::Stmt {
                kind: hir::StmtKind::Expr(call),
                span,
            });
        }
    };
    for s in stmts {
        // Statements the checker adds have no position of their own.
        if s.span.lo != s.span.hi || s.span.lo != 0 {
            init_to(&mut out, &mut next, Some(s.span.lo));
        }
        out.push(s);
    }
    init_to(&mut out, &mut next, None);
    f.body.block.stmts = out;
    from as u32
}

/// `e`, an initializer checked outside any body with the temporaries `own`, in a body with `locals`, which
/// get them.
fn in_body(
    locals: &mut Vec<hir::LocalDef>,
    mut e: hir::Expr,
    own: Vec<Detached>,
    unknown: TyId,
) -> hir::Expr {
    let base = locals.len() as u32;
    let map: Vec<hir::LocalId> = (base..).take(own.len()).map(hir::LocalId).collect();
    locals.extend(own.iter().map(|d| hir::LocalDef {
        name: d.name().into(),
        ty: d.ty.unwrap_or(unknown),
        mutable: d.mutable,
        boxed: false,
        weak: false,
        cursor: false,
        span: e.span,
    }));
    if !map.is_empty() {
        crate::visit::remap_expr_locals(&mut e, &map);
    }
    e
}

impl crate::body::FnCx<'_, '_> {
    /// `x = v` where `x` names a module-level `let` (or a kept `const`, which `require_mutable`
    /// rejects): its slot, or `Some(None)` after an error; `None` for any other name.
    pub(crate) fn module_let_target(
        &mut self,
        item: Option<crate::ctx::Item>,
        id: &velt_syntax::ast::Ident,
    ) -> Option<Option<hir::Expr>> {
        let Some(crate::ctx::Item::Def(d)) = item else {
            return None;
        };
        // A C variable is assigned in C memory (`c_global_write` says whether it may be).
        if !self
            .cx
            .global(d)
            .is_some_and(|g| g.stored || g.src.c_global.is_some())
        {
            return None;
        }
        // `export default expr;` is the constant `default`, a name the source doesn't have.
        if self.cx.global(d).is_some_and(|g| g.name == "default") {
            self.cx.err(
                format!("cannot assign to `{}`, an import", id.name),
                id.span,
            );
            return Some(None);
        }
        // A `weak` module `let` is assigned in its slot, which lowering swaps (body/weak_globals.rs),
        // where it may be assigned at all (not as an import).
        if let Some(ty) = self.cx.global(d).filter(|g| g.weak).map(|g| g.ty) {
            let place = self.mk(hir::ExprKind::Global(d), ty, id.span);
            return Some(self.require_mutable(&place, "assign to").then_some(place));
        }
        let place = self.global_read(d, crate::body::Want::BorrowMut, id.span);
        Some(self.require_mutable(&place, "assign to").then_some(place))
    }
}

/// Does the program have module state? By units, std's slots of the code it reaches, as
/// [`build`] keeps them: it links more std modules than run (`crate::linked`).
fn has_state(cx: &Ctx) -> bool {
    (cx.module_slots.iter()).any(|&d| crate::body::lazy_std::walks(cx, d))
}

/// A `Mutex` is locked by blocking the thread, while a task holds the module lock for its whole
/// step: a `with` callback that reaches module state could wait for the module lock while holding
/// the `Mutex` another thread waits for, holding the module lock. So module state is not
/// reachable from a `with` callback: not directly, not through the functions it calls, not
/// through the code that runs without a call (field and constant initializers, and the
/// `[Symbol.dispose]()`, `toString()`, `toJSON()`, `[INSPECT]()` and `clone()` hooks that drops
/// and glue run: `replaced_holders::implicit` lists them), and not through a function value whose
/// body is not known (rt_abi.md "Module state"; the runtime stops with an `ICE:` otherwise).
/// Every variable a refused callback reaches is recorded (`script_locals`; through a function
/// value it calls, those of the closures the code around it makes: `reach::vars_reached`).
pub(crate) fn check_locked_access(cx: &mut Ctx) {
    // By units, the std slots of the code the program reaches, as `build` keeps them: the
    // program links more std modules than run, whose state no code of it can use under a lock.
    let linked = match cx.units && cx.units_stage == crate::units::Stage::App {
        true => {
            let live = crate::body::lazy_std::units_live_set(cx);
            let base = cx.unit_base;
            let all = cx.module_slots.clone();
            cx.module_slots.retain(|d| d.0 >= base || live.contains(d));
            Some(all)
        }
        false => None,
    };
    check_locked_access_of(cx);
    if let Some(all) = linked {
        cx.module_slots = all;
    }
}

/// May C call a function of the program?
fn c_calls(cx: &Ctx) -> bool {
    // Std's own exports are the executor's and the checking allocator's, which use none.
    let own = |d: DefId| cx.try_fn(d).is_some_and(|f| !cx.modules[f.module].is_std);
    let exported = cx.c_exports.iter().any(|e| own(e.def));
    exported || !cx.c_thunks.is_empty() || !cx.any_thread_callbacks.is_empty()
}

/// [`check_locked_access`] against `cx.module_slots`.
fn check_locked_access_of(cx: &mut Ctx) {
    // Without `any`, no function has properties (locked_props.rs). The callbacks found free of
    // them are lowering's (`hir::Program::lock_free_callbacks`): a check nothing lowers needs
    // none. By units std's stage converts to `any`, whatever the program reaches.
    let props = !cx.lazy.check_only && cx.any.is_some_and(|a| a.imp.is_some());
    // std's stage reads its bodies' facts for the app's check, whatever its own needs
    // (`facts::scan`).
    let for_later = cx.makes_unit();
    // std modules a program links by units have state it doesn't have ([`has_state`]).
    crate::body::lazy_std::prepare_walk(cx);
    let state = has_state(cx);
    if !state && !props && !for_later {
        return;
    }
    // Most programs hold no lock: there is nothing to follow then. (A unit's own calls are in its facts.)
    let over_unit = cx.units_stage == crate::units::Stage::App;
    if !cx.locks_held && !over_unit && !for_later && !c_calls(cx) {
        return;
    }
    locked_props::reset();
    // By units, the std classes the program has (`Dispatch::new`).
    crate::body::lazy_std::prepare_walk(cx);
    let Some((scanned, dispatch)) = facts::scan(cx) else {
        return;
    };
    let facts::Scanned {
        mut facts,
        withs,
        callbacks,
        proxies,
        mut seen_as,
    } = scanned;
    if !state && !props {
        return;
    }
    if withs.is_empty() && callbacks.is_empty() && !c_calls(cx) {
        return;
    }
    // The hooks the values a body handles may run when dropped, formatted or serialised, and
    // the generator bodies a resume may run.
    let weak = crate::replaced_holders::implicit::weak_entries(cx);
    let im = Implicit::new(cx, weak);
    // Nearly always nothing a callback runs uses module state, which following the callbacks
    // alone tells: the graph of every body, which the messages name a path of, is not built then.
    let keeps = cx.rules.keeps_checks();
    if !props && !keeps && reach::none_reaches(cx, &facts, &im, withs.iter().map(|w| &w.0)) {
        return;
    }
    add_unnamed(cx, &im, &mut facts);
    if keeps {
        let named = withs.iter().filter_map(|w| match w.0.kind {
            E::Closure(c) | E::FnRef(c, _) => Some(c),
            _ => None,
        });
        let all: Vec<DefId> = callbacks.iter().copied().chain(named).collect();
        cx.rules
            .note_below_locks(says::below_locks(cx, &facts, &dispatch, &all));
    }
    if props {
        let bodies = (facts.values_mut()).map(|f| (&f.tys, &mut f.props));
        proxies.reach(cx, bodies);
        let bodies = (facts.values_mut()).map(|f| (&f.tys, &f.given, &mut f.props));
        proxies.reach_views(cx, bodies);
        let graph = (facts.iter())
            .map(|(&d, f)| (d, (f.props, &f.edges[..], &f.slots[..])))
            .collect();
        cx.lock_free_callbacks = locked_props::lock_free(cx, &dispatch, &graph, &callbacks);
        cx.viewless_callbacks = locked_plain::viewless(cx, &callbacks, proxies.targets());
    }
    if !state {
        return;
    }
    let mut reach = propagate(&facts);
    if reach::refuses(cx, &reach, withs.iter().map(|w| &w.0)) {
        (facts, seen_as) = finer::facts(cx, false);
        reach = propagate(&facts);
    }
    // Nearly no program comes here: one that is refused, and not before it is.
    let literals = (reach::refuses(cx, &reach, withs.iter().map(|w| &w.0)) && !seen_as.is_empty())
        .then(|| propagate(&finer::facts(cx, true).0));
    let taken_back = |c: &DefId| literals.as_ref().is_some_and(|r| !r.contains_key(c));
    reach::refuse_in_exports(cx, &reach);
    let mut refused = vec![];
    for (cb, span, method) in withs {
        if matches!(&cb.kind, E::Closure(c) | E::FnRef(c, _) if taken_back(c)) {
            continue;
        }
        // What it reaches, and the calls that lead there.
        let found = match &cb.kind {
            E::Closure(c) => reach.get(c).map(|r| (r.what.clone(), via(&reach, *c))),
            E::FnRef(c, _) => reach.get(c).map(|r| {
                let mut path = via(&reach, *c);
                path.insert(0, *c);
                (r.what.clone(), path)
            }),
            _ => Some((
                "is a function value whose body is not known here".into(),
                vec![],
            )),
        };
        let Some((what, path)) = found else { continue };
        if let E::Closure(c) | E::FnRef(c, _) = &cb.kind {
            refused.push(*c);
        }
        // Where the way to it leaves the code by name: at an object of a type an `any` is seen as.
        let own = match &cb.kind {
            E::Closure(c) | E::FnRef(c, _) => vec![*c],
            _ => vec![],
        };
        let way = [own, path.clone()].concat();
        let seen_as = (way.windows(2))
            .find(|w| seen_as.contains_key(&w[0]) && any_uses::runs_unsaid(cx, w[1]))
            .and_then(|w| seen_as.get(&w[0]).copied());
        let what = match path.is_empty() {
            true => what,
            false => {
                let chain: Vec<String> = path.iter().map(|&f| node_name(cx, f)).collect();
                format!("{} (through {})", what, chain.join(" -> "))
            }
        };
        let error = Diagnostic::error(
            format!("the function passed to `{method}` may use module state: it {what}"),
            span,
        )
        .with_note(format!("`{method}` blocks the thread while it waits for the lock, so module-level `let`s and kept constants cannot be used under it: two tasks could wait for each other"));
        let error = match seen_as {
            Some((t, at)) => {
                let shown = cx.display(t);
                error
                    .with_label(at, format!("an `any` is converted to `{shown}` here, so a value of that type may be an object of any class"))
                    .with_note("make an object of your own there in place of converting it whole: `{ a: x.a as string, b: x.b as number }`")
            }
            None => error.with_note(format!("read what you need before `{method}` and pass it in, and store what it returns after")),
        };
        cx.error(error);
    }
    cx.state_refused.extend(vars_reached(&facts, refused));
}

/// Adds to the edges of `facts` the code their bodies run without naming it.
fn add_unnamed(cx: &Ctx, im: &Implicit, facts: &mut FxHashMap<DefId, Facts>) {
    // A body that resumes a generator may run any generator's body: one edge to the node
    // standing for them all, which has one to each (#4046), not one to each from every body.
    let mut resumed = false;
    for f in facts.values_mut() {
        let mut hooks: Vec<DefId> = vec![];
        // Most types reach none, and all with a type parameter reach the same.
        let mut lists: Vec<Rc<[DefId]>> = vec![];
        let used = f.tys.iter().map(|t| (*t, Runs::InUse));
        for (t, runs) in used.chain(f.ends.iter().map(|t| (*t, Runs::AtEnd))) {
            let of = im.hooks_reached(cx, t, runs);
            if !of.is_empty() && !lists.iter().any(|l| Rc::ptr_eq(l, &of)) {
                hooks.extend(of.iter());
                lists.push(of);
            }
        }
        if f.resumes {
            hooks.push(ANY_GENERATOR);
            resumed = true;
        }
        hooks.sort();
        hooks.dedup();
        f.edges.extend(hooks);
        count_work(f.edges.len());
    }
    if resumed {
        count_work(im.generators.len());
        facts.insert(ANY_GENERATOR, Facts::any_generator(im.generators.clone()));
    }
}

/// The functions, and the types and constants by their initializers, whose code may use module
/// state: what [`check_locked_access`] finds of the bodies this check has, by the same steps.
pub(crate) fn reaching(cx: &mut Ctx) -> FxHashSet<DefId> {
    locked_props::reset();
    let mut facts = facts::scan_all(cx).facts;
    let weak = crate::replaced_holders::implicit::weak_entries(cx);
    let im = Implicit::new(cx, weak);
    add_unnamed(cx, &im, &mut facts);
    propagate(&facts).into_keys().collect()
}

/// How a diagnostic names a node of the reach graph: a function, an object type's field
/// initializers or a constant's initializer.
pub(super) fn node_name(cx: &Ctx, d: DefId) -> String {
    let last = |n: &str| n.rsplit("::").next().unwrap_or(n).to_string();
    match cx.info.get(d.0 as usize) {
        Some(DefInfo::Fn(f)) => format!("`{}`", last(&f.name)),
        Some(DefInfo::Adt(a)) => format!("the field initializers of `{}`", a.name),
        Some(DefInfo::Global(g)) => format!("the initializer of `{}`", g.name),
        _ => "code that runs without a call".into(),
    }
}

/// The constants holding classes' values (`body::expr::ctor_values`, `ctor_objects`).
fn class_value_set(cx: &Ctx) -> FxHashSet<DefId> {
    cx.objects.class_values.iter().map(|(_, g)| *g).collect()
}
