//! Std modules added in the middle of a check (#2161 (a1), docs/internals/design/lazy-std.md
//! "Loading on demand"). When [`crate::body::lazy_std::reach`] finds a hook needed whose module the
//! program has not loaded ([`Ctx::demand_std`]), it asks the driver's load callback ([`LoadFn`]),
//! runs the source rewrites on what comes back ([`rewrite`]), and adds it to the check: declared,
//! collected ([`crate::collect::collect_added`]), its decorators checked and its eager bodies checked
//! ([`crate::body::check_added`]), as if it had been there from the start.
//!
//! The modules outlive every `Ctx` ([`StdLoads`]), and every check of the program: the driver's
//! rounds keep it too. A later round starts as the first did and demands again: it takes
//! the kept batches it asks for, each after those it needs ([`Batch::needs`]), without asking the
//! driver. One that only a dropped round asked for stays out: the executor, whose C functions are
//! live wherever it is loaded, was in programs that run nothing on it (#5909). A collected
//! definition keeps its `DefId` while the modules come in at the same points; a round that assumes
//! definitions demands some earlier, before closures that took numbers the last time, so there a
//! definition is found again by name (`Assumed::defs`), and a hint by `DefId` holds only where its
//! span matches (`throws/hints.rs`).
//!
//! The velt_loader rule (`std_index`) keeps what such a module adds local to it, so the rewrites
//! see the batch alone. `asserted_targets`, `global_this`, `defined_accessors` and `defined_props`
//! are not run: they rewrite only non-std modules. `module_chunks` is not either: the rule excludes top-level
//! statements.

use std::sync::{Mutex, OnceLock};

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::SourceModule;

/// What the driver's loader adds for a demand.
#[derive(Default)]
pub struct StdBatch {
    /// The modules, new to the load, in load order.
    pub modules: Vec<SourceModule>,
    /// Imports it resolved in modules loaded earlier (a re-export skipped until a name of it was
    /// asked for): module path, specifier, target path.
    pub imports: Vec<(String, String, String)>,
    /// Why the demand can't be served in place (velt_loader `LoadOptions::refuse_out_of_rule`):
    /// the driver loads it up front and checks again; empty when it was served.
    pub refused: Vec<String>,
}

/// How the driver loads during a check: given canonical std module paths, those modules and what
/// they import that its load has not loaded yet. `None`: nothing can be loaded (the reasons are
/// the driver's). Called on sema's thread, once per module for all the check's rounds.
pub type LoadFn<'a> = dyn Fn(&[String]) -> Option<StdBatch> + Sync + 'a;

/// Tells of a std module, by its path, whether it is as the table knows it ([`Loads::same`]).
pub type SameFn<'a> = dyn Fn(&str) -> bool + Sync + 'a;

/// The most batches one check adds: more than std has modules, and each batch holds one at least.
const SLOTS: usize = 1024;

/// A served batch, rewritten, with what the rewrites tell the checker.
pub(crate) struct Batch {
    modules: Vec<SourceModule>,
    imports: Vec<(String, String, String)>,
    diags: Vec<Diagnostic>,
    ns_private: Vec<crate::namespaces::Private>,
    local_fns: FxHashSet<Span>,
    all_fns: FxHashSet<Span>,
    unsafe_fns: FxHashSet<Span>,
    has_overloads: bool,
    sig_spans: FxHashMap<Span, Span>,
    methods: FxHashSet<String>,
    adapted: FxHashSet<crate::overload_adapter::Adapted>,
    blocked: crate::recursive_aliases::Blocked,
    kept: FxHashSet<Span>,
    groups: Vec<crate::nested_closures::ClosureGroup>,
    calls_throw: bool,
    /// The batches served before that this one can't be without: those of the modules its own
    /// import, and those that resolved an import in a module loaded earlier, which a name it
    /// asks for may come through.
    needs: Vec<usize>,
}

/// The batches served for a program, in order: they outlive every check of it. A driver that
/// checks once may make one per check.
pub struct StdLoads {
    slots: Vec<OnceLock<Box<Batch>>>,
    /// Per demanded or served module path: its batch, `None` when it could not be loaded; and how
    /// many batches there are.
    served: Mutex<(FxHashMap<String, Option<usize>>, usize)>,
    /// A demand was refused (`StdBatch::refused`): the driver throws this check away and checks
    /// again with the module up front, so the check stops where it is (`Ctx::load_refused`).
    refused: std::sync::atomic::AtomicBool,
    /// Modules the check refused after they were served (`refuse_served`): what the driver
    /// loads up front for the check again, besides the demands its loader refused.
    late: Mutex<Vec<String>>,
    /// A loop or a spread through `any` was checked without testing for an `IteratorHelper`,
    /// whose class was not loaded (`body/iter_helpers.rs`).
    helperless_walks: std::sync::atomic::AtomicBool,
}

impl StdLoads {
    /// Notes a loop or a spread through `any` checked without a test for an `IteratorHelper`.
    pub(crate) fn note_helperless_walk(&self) {
        (self.helperless_walks).store(true, std::sync::atomic::Ordering::Relaxed);
    }

    /// Was a loop or a spread through `any` checked without a test for an `IteratorHelper`?
    pub(crate) fn had_helperless_walk(&self) -> bool {
        (self.helperless_walks).load(std::sync::atomic::Ordering::Relaxed)
    }

    /// What tells one `StdLoads` from another, also after it moves: the address of its slots.
    pub(crate) fn id(&self) -> usize {
        self.slots.as_ptr() as usize
    }

    /// Takes back what refused the last check on these loads: a reload of a kept check begins, which
    /// refuses for itself. A module that wasn't served then is asked for again.
    pub(crate) fn begin_again(&self) {
        (self.refused).store(false, std::sync::atomic::Ordering::Relaxed);
        self.take_late_refused();
        if let Ok(mut served) = self.served.lock() {
            served.0.retain(|_, batch| batch.is_some());
        }
    }

    /// The batch that holds module `path`, if one was served.
    fn known(&self, path: &str) -> Option<usize> {
        *self.served.lock().ok()?.0.get(path)?
    }

    fn batch(&self, i: usize) -> &Batch {
        (self.slots[i].get()).expect("ICE: a std batch used before it was served")
    }

    /// Refuses module `path` after it was served: a std block it adds would change code checked
    /// before it (`collect::vector_extends`). The check stops, as for a refused demand, and the
    /// driver checks again with `path` up front ([`StdLoads::take_late_refused`]).
    pub(crate) fn refuse_served(&self, path: &str) {
        self.refused
            .store(true, std::sync::atomic::Ordering::Relaxed);
        if let Ok(mut late) = self.late.lock() {
            if !late.iter().any(|p| p == path) {
                late.push(path.to_string());
            }
        }
    }

    /// The modules [`StdLoads::refuse_served`] refused, for the driver to load up front.
    pub fn take_late_refused(&self) -> Vec<String> {
        self.late
            .lock()
            .map(|mut l| std::mem::take(&mut *l))
            .unwrap_or_default()
    }

    /// Was a demand of a check on these loads refused?
    pub fn refused(&self) -> bool {
        self.refused.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// The address and length of each served batch's modules.
    pub(crate) fn module_places(&self) -> Vec<(usize, usize)> {
        (self.slots.iter())
            .filter_map(|s| s.get())
            .map(|b| (b.modules.as_ptr() as usize, b.modules.len()))
            .collect()
    }
}

impl Default for StdLoads {
    fn default() -> Self {
        StdLoads {
            slots: (0..SLOTS).map(|_| OnceLock::new()).collect(),
            served: Default::default(),
            refused: Default::default(),
            late: Default::default(),
            helperless_walks: Default::default(),
        }
    }
}

/// Whether the build links the object of a prebuilt hook's module (velt_common
/// `std_hooks/prebuilt.rs`), by the hook's index in `HOOKS`: then a `hookCall` of it is a call
/// of the declared function `prebuilt::symbol`, and its module is not loaded. Called on sema's
/// thread when a check first meets a `hookCall` of such a hook whose module isn't loaded; the
/// driver answers the same for every check of one program.
pub type PrebuiltFn<'a> = dyn Fn(usize) -> bool + Sync + 'a;

/// Whether the build links an object that defines the plain function of std of this qualified name
/// (velt_common `std_hooks/prebuilt.rs` "Entries", `crate::entries`): `Some(sites)` with whether
/// its callers pass it their call site. Then its body is not checked, and lowering declares it.
pub type EntryFn<'a> = dyn Fn(&str) -> Option<bool> + Sync + 'a;

/// How a check loads what it demands: the driver's callback, and what it served so far.
#[derive(Clone, Copy)]
pub struct Loads<'a> {
    pub run: &'a LoadFn<'a>,
    pub kept: &'a StdLoads,
    /// Whether `run` serves modules. A check by units has every std module, and nothing serves it
    /// more: its loads only tell the objects the build links.
    pub serves: bool,
    /// Which prebuilt hooks the build calls in their objects (`None`: none).
    pub prebuilt: Option<&'a PrebuiltFn<'a>>,
    /// Which plain functions of std the build calls in its objects (`None`: none).
    pub entries: Option<&'a EntryFn<'a>>,
    /// The facts of a program (`noteStdUse`) the code of that object notes, asked with the first
    /// entry taken.
    pub entry_facts: Option<&'a (dyn Fn() -> Vec<String> + Sync + 'a)>,
    /// What std's functions throw, found once for every program (`crate::std_known`), when each
    /// std module of this check, those `run` gives too, is the one the table was made from.
    pub known: Option<&'a crate::std_known::StdKnown>,
    /// Is a std module, with all it imports, still the one `known` was made from? Asked of
    /// modules the check has not loaded; `None`: not known of any.
    pub same: Option<&'a SameFn<'a>>,
    /// The parts of std (`stdUsed`) the running versions of the program used, in a check for `velt dev`:
    /// lowering builds their code for this version too.
    pub std_before: &'a [String],
}

impl<'a> Loads<'a> {
    /// The batch that holds module `path`, asking the driver the first time.
    fn serve(&self, path: &str) -> Option<usize> {
        let mut served = self.kept.served.lock().ok()?;
        if let Some(known) = served.0.get(path) {
            return *known;
        }
        let batch = (self.run)(&[path.to_string()]);
        if batch.as_ref().is_some_and(|b| !b.refused.is_empty()) {
            self.kept
                .refused
                .store(true, std::sync::atomic::Ordering::Relaxed);
            served.0.insert(path.to_string(), None);
            return None;
        }
        let batch = batch.filter(|b| !b.modules.is_empty() || !b.imports.is_empty());
        let Some(batch) = batch else {
            served.0.insert(path.to_string(), None);
            return None;
        };
        let i = served.1;
        let mut batch = Box::new(rewrite(batch));
        batch.needs = self.needs(&batch, &served.0, i);
        for m in &batch.modules {
            served.0.insert(m.path.clone(), Some(i));
        }
        let holds = batch.modules.iter().any(|m| m.path == path);
        let kept = self.kept.slots.get(i).is_some_and(|s| s.set(batch).is_ok());
        assert!(
            kept,
            "ICE: more than {SLOTS} batches of std modules in a check"
        );
        served.1 = i + 1;
        if !holds {
            served.0.insert(path.to_string(), None);
            return None;
        }
        Some(i)
    }

    fn batch(&self, i: usize) -> &'a Batch {
        self.kept.batch(i)
    }

    /// [`Batch::needs`] of `batch`, about to be served as the `i`th, `served` the batch of each
    /// module.
    fn needs(
        &self,
        batch: &Batch,
        served: &FxHashMap<String, Option<usize>>,
        i: usize,
    ) -> Vec<usize> {
        let of = |path: &String| served.get(path).copied().flatten();
        let imports = (batch.modules.iter()).flat_map(|m| m.imports.iter().map(|(_, p)| p));
        let resolved = (batch.imports.iter()).flat_map(|(m, _, p)| [m, p]);
        let mut needs: Vec<usize> = imports.chain(resolved).filter_map(of).collect();
        needs.extend((0..i).filter(|&b| !self.batch(b).imports.is_empty()));
        needs.sort_unstable();
        needs.dedup();
        needs.retain(|&b| b != i);
        needs
    }
}

/// The rewrites `check_timed` runs on a program, on batch `b` alone (module docs).
fn rewrite(b: StdBatch) -> Batch {
    let StdBatch {
        mut modules,
        imports,
        refused: _,
    } = b;
    let mut diags = vec![];
    let looks = crate::to_rewrite::Looks::default();
    diags.extend(crate::call_sigs::check(&modules, &looks));
    let (flat, ns_private, d) = crate::namespaces::flatten(&modules);
    diags.extend(d);
    modules = flat.unwrap_or(modules);
    let (merged, d) = crate::interface_merge::rewrite(&modules);
    diags.extend(d);
    modules = merged.unwrap_or(modules);
    let (callable, d) = crate::call_sigs::rewrite(&modules, None);
    diags.extend(d);
    modules = callable.unwrap_or(modules);
    let (mut local_fns, mut all_fns, mut unsafe_fns) = Default::default();
    if let Some(l) = crate::generic_arrows::lift(&modules, &looks) {
        (local_fns, all_fns, unsafe_fns) = (l.local_fns, l.all_fns, l.unsafe_fns);
        modules = l.modules;
    }
    let overloaded = crate::overloads::rewrite(&modules);
    let has_overloads = overloaded.is_some();
    let (mut sig_spans, mut methods, mut adapted) = Default::default();
    if let Some(o) = overloaded {
        (sig_spans, methods, adapted) = (o.found.sig_spans, o.found.methods, o.found.adapted);
        modules = o.modules;
    }
    let (aliased, blocked) = crate::recursive_aliases::rewrite(&modules);
    modules = aliased.unwrap_or(modules);
    let (mut kept, mut groups) = Default::default();
    if let Some(c) = crate::nested_closures::rewrite(&modules, &looks) {
        diags.extend(c.diags);
        (kept, groups) = (c.kept, c.groups);
        modules = c.modules;
    }
    let calls_throw = crate::ts_protocol::calls_throw(&modules);
    Batch {
        modules,
        imports,
        diags,
        ns_private,
        local_fns,
        all_fns,
        unsafe_fns,
        has_overloads,
        sig_spans,
        methods,
        adapted,
        blocked,
        kept,
        groups,
        calls_throw,
        needs: vec![],
    }
}

impl Ctx<'_> {
    /// Was a demand of this check refused (`StdLoads::refused`)? Then nothing it finds counts:
    /// the bodies' check and the rounds stop.
    pub(crate) fn load_refused(&self) -> bool {
        self.loads.is_some_and(|l| l.kept.refused())
    }

    /// Was `d` made by a collection, the program's or that of added modules, rather than by a
    /// body's check? A next round can find such a definition again (`Assumed::defs`).
    pub(crate) fn collected(&self, d: crate::hir::DefId) -> bool {
        (d.0 as usize) < self.collected_defs
            || self.added_defs.iter().any(|&(a, b)| (a..b).contains(&d.0))
    }
}

impl<'m> Ctx<'m> {
    /// Does this check load the std modules it demands? So does a kept check's reload, which has them
    /// loaded or refuses (`std_missed`): a body checked again takes the way its first check took.
    pub(crate) fn loads_std(&self) -> bool {
        self.loads.is_some() || self.body_records.is_some()
    }

    /// A hook of std module `path` is needed: add the module to the check unless it is loaded.
    /// Without a load callback, or when it cannot be loaded, the module stays missing, and the
    /// hook's lookup (`Ctx::std_def`) finds nothing.
    pub(crate) fn demand_std(&mut self, path: &str) {
        if crate::collect::exports::std_module(self, path).is_some() {
            return;
        }
        // The passes after the bodies' check have run: they would not see what this adds.
        if self.lazy.finishing() {
            self.err(
                format!(
                    "ICE: std module `{path}` was demanded after the passes that follow the check"
                ),
                Span::DUMMY,
            );
            return;
        }
        let (kept, batch) = match self.loads {
            Some(loads) => (loads.kept, loads.serve(path)),
            None => {
                let of = &self.for_reload;
                let served = of.served.filter(|_| of.past_bodies);
                let known = served.and_then(|s| Some((s, s.known(path)?)));
                let Some((served, batch)) = known else {
                    self.std_missed = true;
                    return;
                };
                (served, Some(batch))
            }
        };
        let Some(batch) = batch else {
            return;
        };
        add_needed(
            self,
            |cx| &mut cx.loads_added,
            &|i| kept.batch(i).needs.clone(),
            batch,
            &|cx, i| cx.add_batch(kept.batch(i)),
        );
    }

    fn add_batch(&mut self, b: &'m Batch) {
        self.diags.extend(b.diags.iter().cloned());
        self.generic_arrow_fns.extend(b.local_fns.iter().copied());
        self.generic_arrow_all.extend(b.all_fns.iter().copied());
        self.unsafe_arrow_fns.extend(b.unsafe_fns.iter().copied());
        self.has_overloads |= b.has_overloads;
        self.overloaded_methods.extend(b.methods.iter().cloned());
        self.alias_blocked
            .extend(b.blocked.iter().map(|(k, v)| (*k, v.clone())));
        self.kept_nested.extend(b.kept.iter().copied());
        self.add_closure_groups(&b.groups);
        self.gen_throw |= b.calls_throw;
        let first = self.modules.len();
        if b.ns_private.iter().any(|p| !p.is_empty()) {
            self.ns_private.resize_with(first, Default::default);
            self.ns_private.extend(b.ns_private.iter().cloned());
        }
        for m in &b.modules {
            self.modules.push(m);
            self.scopes.push(crate::ctx::ModuleScope {
                is_std: m.is_std,
                is_library: m.is_std || m.is_dependency(),
                ..Default::default()
            });
            self.import_targets.push(Default::default());
        }
        for (i, m) in b.modules.iter().enumerate() {
            for (spec, path) in &m.imports {
                if let Some(t) = crate::collect::exports::std_module(self, path) {
                    self.import_targets[first + i].entry(spec).or_insert(t);
                }
            }
        }
        for (module, spec, path) in &b.imports {
            let module = crate::collect::exports::std_module(self, module);
            let target = crate::collect::exports::std_module(self, path);
            if let (Some(m), Some(t)) = (module, target) {
                self.import_targets[m].entry(spec).or_insert(t);
            }
        }
        if !b.imports.is_empty() {
            self.export_memo.borrow_mut().changed();
        }
        let ms: Vec<usize> = (first..self.modules.len()).collect();
        let from = crate::collect::collect_added(self, &ms);
        crate::body::iface_defaults(self, from.defs);
        crate::decorators::check(self, from.defs);
        crate::std_known::refuse_proxy(self);
        crate::body::lazy_std::plan_added(self, &ms, from.defs);
        crate::object_view_demand::load_proxy(self);
        crate::body::check_added(self, from);
    }
}

/// Adds batch `batch` after those it `needs`, in order and each once. A batch is noted in `added`
/// before `add` adds it: adding a batch checks its bodies, which can demand another, and that
/// demand, re-entering here, must not add it again (#2856).
fn add_needed<C>(
    cx: &mut C,
    added: impl Fn(&mut C) -> &mut Vec<usize> + Copy,
    needs: &impl Fn(usize) -> Vec<usize>,
    batch: usize,
    add: &impl Fn(&mut C, usize),
) {
    if added(cx).contains(&batch) {
        return;
    }
    for n in needs(batch) {
        add_needed(cx, added, needs, n, add);
    }
    // One of those may have demanded it.
    if !added(cx).contains(&batch) {
        added(cx).push(batch);
        add(cx, batch);
    }
}

/// What the rewrites of the added modules left to report once a `Ctx` is checked, as `check_timed`
/// does for the program's own.
pub(crate) fn report_added(cx: &mut Ctx) {
    cx.report_missing_hooks();
    let Some(loads) = cx.loads else {
        return;
    };
    for i in cx.loads_added.clone() {
        let b = loads.batch(i);
        if b.has_overloads {
            crate::overloads::report_misfits(&mut cx.diags, &b.sig_spans, &Default::default());
            crate::overload_adapter::check_identity(cx, &b.adapted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::add_needed;

    /// A check adding batches: the ones added, in order, and per batch the batches it needs and
    /// those its bodies demand while it is added.
    #[derive(Default)]
    struct Adding {
        added: Vec<usize>,
        log: Vec<usize>,
        needs: Vec<Vec<usize>>,
        demands: Vec<Vec<usize>>,
    }

    fn demand(cx: &mut Adding, batch: usize) {
        let needs = cx.needs.clone();
        let needs = |i: usize| needs.get(i).cloned().unwrap_or_default();
        add_needed(cx, |cx| &mut cx.added, &needs, batch, &|cx, i| {
            cx.log.push(i);
            for d in cx.demands.get(i).cloned().unwrap_or_default() {
                demand(cx, d);
            }
        });
    }

    #[test]
    fn a_batch_whose_bodies_demand_a_later_one_is_added_once() {
        // Batch 0's bodies demand batch 1 (#2856: search's demanded slice); then batch 2.
        let mut cx = Adding {
            demands: vec![vec![1]],
            ..Default::default()
        };
        demand(&mut cx, 0);
        assert_eq!(cx.log, [0, 1]);
        demand(&mut cx, 2);
        assert_eq!(cx.log, [0, 1, 2]);
        demand(&mut cx, 1);
        assert_eq!(cx.log, [0, 1, 2]);
    }

    #[test]
    fn a_batch_is_added_after_those_it_needs_and_without_the_others() {
        // Batch 1 was an earlier check's alone.
        let mut cx = Adding {
            needs: vec![vec![], vec![], vec![0], vec![2]],
            ..Default::default()
        };
        demand(&mut cx, 3);
        assert_eq!(cx.log, [0, 2, 3]);
        demand(&mut cx, 1);
        assert_eq!(cx.log, [0, 2, 3, 1]);
    }

    #[test]
    fn a_batch_one_it_needs_demands_is_added_once() {
        let mut cx = Adding {
            needs: vec![vec![], vec![0]],
            demands: vec![vec![1]],
            ..Default::default()
        };
        demand(&mut cx, 1);
        assert_eq!(cx.log, [0, 1]);
    }
}
