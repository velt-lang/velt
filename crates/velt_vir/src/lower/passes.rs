//! The lowering passes over a whole program: lowering repeats until the counted types stop
//! growing (boxing/), and the last pass is the program.

use super::*;

/// Most lowering passes the counted-type fixpoint may take (boxing/): each pass adds types,
/// and the closure computed after a pass already contains everything its facts imply (the
/// proxiable types close over the fields read on them, proxy_close.rs). What the `any` glue of
/// a newly proxiable class converts is found by the next pass, so a program that proxies a
/// `Map` and serves HTTP still takes 5 (#5218), the sigx program of #5218 6.
const MAX_BOXING_PASSES: usize = 8;
/// Passes `lower_program` may take: the fixpoint's, and one more without the `await` steps.
const MAX_PASSES: usize = MAX_BOXING_PASSES + 1;

/// Lower a whole checked program (see [`crate::lower`]). Lowering repeats while a pass finds
/// shares of types that were not counted yet (boxing/); the type table carries over, so type
/// ids in the counted set stay valid.
///
/// The passes until the counted types stop growing only find them (`Cx::facts_only`): their
/// functions leave out the versions of view loops, which find no shares and were most of a
/// pass's time in large programs with array views. Once a pass meets a type to count it can't be
/// the last, and what it builds from there on is its calls alone (`Cx::sketches`). The pass that
/// finds no more is the program: the functions it left unversioned are versioned then
/// (deferred_versions.rs), each as its own `finish` would have.
pub(crate) fn lower_program(
    hir: &hir::Program,
    opts: &LowerOptions,
) -> (vir::Program, Vec<velt_common::Diagnostic>) {
    let (program, diags, _) = lower_program_seeded(hir, opts, false);
    (program, diags)
}

/// [`lower_program`], also returning the cycle-capable entries of the final pass
/// (boxing/cycles_lint.rs; `opts.cycle_sites` set, so every pass records their facts).
pub(crate) fn lower_program_cycle_sites(
    hir: &hir::Program,
    opts: &LowerOptions,
) -> (
    vir::Program,
    Vec<velt_common::Diagnostic>,
    Vec<crate::CycleSite>,
) {
    let (p, d, _, cx) = lower_program_kept(hir, opts, false, true);
    let sites = cx.map_or_else(Vec::new, |mut cx| cx.cycle_sites());
    (p, d, sites)
}

/// What a pass of [`lower_program_kept`] hands on to the next: the answers it computed from the
/// HIR and the source map alone, which don't change between passes (the counted types and
/// the functions built do). Each one walks every body of the program, or every source file.
/// (`tracked` stays per pass: an answer inside a recursion depends on which function was asked
/// first, so it is only as stable as the pass's order of asking.)
#[derive(Default)]
struct Handed {
    locs: Option<std::rc::Rc<srcloc::LocMap>>,
    value_params: Option<std::rc::Rc<velt_sema::value_params::ValueParams>>,
    field_writes: Option<std::rc::Rc<super::replaceable::FieldWrites>>,
    known_calls: Option<std::rc::Rc<super::known_calls::KnownCalls>>,
    assigned_fields: Option<super::index_order::AssignedFields>,
    captured_types: Option<rustc_hash::FxHashSet<hir::TyId>>,
    reassigned_slots: Option<super::module_state::Reassigned>,
    fn_writes: Option<super::write_effects::FnWrites>,
    can_throw: Option<std::rc::Rc<super::can_throw::CanThrow>>,
    calm: Option<Option<Box<super::can_throw::Calm>>>,
    counted_missed: std::collections::BTreeSet<hir::DefId>,
    /// In `velt dev`, whose later passes leave out code (`Cx::slot_lists`).
    slot_lists: Vec<(super::glue::SlotKey, Vec<Vec<hir::TyId>>)>,
}

impl Handed {
    /// Take the answers out of the pass that computed them.
    fn take(cx: &mut Cx) -> Handed {
        Handed {
            locs: cx.locs.take(),
            value_params: cx.value_params.take(),
            field_writes: cx.field_writes.take(),
            known_calls: cx.known_calls.take(),
            assigned_fields: cx.assigned_fields.take(),
            captured_types: cx.captured_types.take(),
            reassigned_slots: cx.reassigned_slots.take(),
            fn_writes: cx.fn_writes.take(),
            can_throw: cx.can_throw.take(),
            calm: cx.calm.take(),
            counted_missed: std::mem::take(&mut cx.counted_missed),
            slot_lists: cx.slot_lists(),
        }
    }

    /// Give the answers to the next pass; the source locations are returned, for the pass to
    /// set with its other options.
    fn give(self, cx: &mut Cx) -> Option<std::rc::Rc<srcloc::LocMap>> {
        cx.calm = self.calm;
        cx.value_params = self.value_params;
        cx.field_writes = self.field_writes;
        cx.known_calls = self.known_calls;
        cx.assigned_fields = self.assigned_fields;
        cx.captured_types = self.captured_types;
        cx.reassigned_slots = self.reassigned_slots;
        cx.fn_writes = self.fn_writes;
        cx.take_slot_lists(self.slot_lists);
        self.locs
    }
}

/// What [`lower_program_kept`] gives: the program, its diagnostics, its counted types, and the
/// final pass's context.
pub(super) type Kept<'h> = (
    vir::Program,
    Vec<velt_common::Diagnostic>,
    Seeds,
    Option<Cx<'h>>,
);

/// The counted types a lowering ended with, for those that ask for them ([`Want`]).
#[derive(Default)]
pub(super) struct Seeds {
    /// For the next version of the running program.
    pub(super) version: Option<CountedSeed>,
    /// For the next build or start of the program. `None` where that is to start from nothing.
    pub(super) start: Option<CountedSeed>,
}

/// [`lower_program`], starting from `opts.counted_seed` and returning the final counted types
/// as a seed when `want_seed` (boxing/seed.rs).
pub(crate) fn lower_program_seeded(
    hir: &hir::Program,
    opts: &LowerOptions,
    want_seed: bool,
) -> (
    vir::Program,
    Vec<velt_common::Diagnostic>,
    Option<CountedSeed>,
) {
    let (p, d, s, _) = lower_program_kept(hir, opts, want_seed, false);
    (p, d, s.version)
}

/// [`lower_program`] from the counted types of the last build ([`crate::lower_started`]), also
/// returning this program's.
pub(crate) fn lower_program_started(
    hir: &hir::Program,
    opts: &LowerOptions,
) -> (
    vir::Program,
    Vec<velt_common::Diagnostic>,
    Option<super::CountedSeed>,
) {
    let (program, diags, seeds, _) = lower_passes(hir, opts, Want::Start, false);
    (program, diags, seeds.start)
}

/// What a lowering gives beside the program.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Want {
    Program,
    /// The counted types, for the next version of a running program (`velt dev`), which stay
    /// counted in it, and for its next start.
    Seed,
    /// The counted types, for the next build to start from.
    Start,
}

/// What the next build or start of the program begins with, after a lowering that ended with `next`
/// and began with `last`. `None` where it is to begin with nothing.
fn start_after(
    cx: &mut Cx,
    next: &boxing::Boxing,
    last: Option<&CountedSeed>,
) -> Option<CountedSeed> {
    // The next one would have to go without.
    if cx.excludes_by_facts(next) {
        return None;
    }
    let asks = cx.asks();
    if last.is_some_and(|s| boxing::outgrown(&s.asks, &asks)) {
        if std::env::var_os("VELT_LOWER_PROFILE").is_some() {
            eprintln!("velt-lower: the next build starts from nothing");
        }
        return None;
    }
    let borrowed = last.is_some_and(|s| s.borrowed);
    let mut start = match borrowed {
        // Not what only the other programs count (starter.rs).
        true => {
            let needs = cx.needed();
            cx.start(&needs)
        }
        false => cx.start(next),
    };
    (start.started, start.for_build) = (boxing::Started(last.is_some() && !borrowed), true);
    start.asks = asks;
    start.note_glue(cx.traces.made);
    Some(start)
}

/// [`lower_program_seeded`], also returning the final pass's context when `keep` (kept.rs: a
/// `velt dev` reload lowers edited functions into it). Only a reload asks for both the
/// seed and the context, so only then can the context give up its bodies.
pub(super) fn lower_program_kept<'h>(
    hir: &'h hir::Program,
    opts: &LowerOptions,
    want_seed: bool,
    keep: bool,
) -> Kept<'h> {
    let want = match want_seed {
        true => Want::Seed,
        false => Want::Program,
    };
    lower_passes(hir, opts, want, keep)
}

pub(super) fn lower_passes<'h>(
    hir: &'h hir::Program,
    opts: &LowerOptions,
    want: Want,
    keep: bool,
) -> Kept<'h> {
    let want_seed = want == Want::Seed;
    let mut types = hir.types.for_lowering();
    super::module_state::trial::from_env();
    let trial = super::module_state::trial::mine();
    if let Some((t, _)) = &trial {
        super::module_state::trial::turn(trial.as_ref().map_or(0, |t| t.1));
        let r = super::module_state::trial::rss();
        types = t.0.types.clone();
        eprintln!(
            "TRIAL   types: {r} -> {} MB",
            super::module_state::trial::rss()
        );
    }
    let endless = velt_sema::expansive_types::unused_endless(hir);
    let mut counted = boxing::Boxing::initial(Whole::new(hir));
    let mut no_await_steps = opts.counted_seed.is_some_and(|s| s.no_await_steps);
    let mut entry_no_steps = false;
    // Whether `no_await_steps` was told by a pass that found more counted types, before the
    // program was complete (`Cx::steps_unobserved`): the last pass has to agree.
    let mut steps_guessed = no_await_steps;
    let mut may_guess_steps = true;
    let mut handed = Handed::default();
    let mut may_sketch = true;
    // Whether a pass leaves out the module constants nothing reads (module_state/unread.rs). In `velt dev`
    // not until one has found what they count: an edit that reads one for the first time would count
    // it then, which no running program can take in. A start from what an earlier one counted has that.
    let known = opts
        .counted_seed
        .is_some_and(|s| !s.is_empty() && !s.borrowed);
    let mut leaves_out = !opts.jit || known;
    // `VELT_LOWER_WHOLE`: every pass whole, as before facts-only passes (tests compare both).
    let facts_only = std::env::var_os("VELT_LOWER_WHOLE").is_none();
    let profile = std::env::var_os("VELT_LOWER_PROFILE").is_some();
    // `VELT_LOWER_LATE_INTERIOR`: no pass is told what the one before learned to be borrowed inside
    // counted objects, so the last one learns all of it itself (`Cx::kept_but_interior`; tests
    // compare the program).
    let mut untold = std::env::var_os("VELT_LOWER_LATE_INTERIOR").is_some();
    // One more pass when the `await` steps turn out to be unobservable (await_order.rs).
    // A pass that only finds more names called through `any` doesn't count (a finite set: the
    // string literals of the program).
    let mut next_pass = 0;
    // Says why a complete program is lowered again.
    let again = |pass: usize, why: &str| {
        if profile {
            eprintln!("velt-lower: pass {pass} again: {why}");
        }
    };
    let mut counted_passes = 0;
    let mut seeded = false;
    // What each function of the passes so far asked and told (`LowerOptions::asked`).
    let mut asked_before = vec![];
    while counted_passes < MAX_PASSES {
        let pass = next_pass;
        next_pass += 1;
        lower_profile::start_pass();
        let pass_start = std::time::Instant::now();
        let mut cx = Cx::new(Whole::new(hir), types, counted.clone());
        // Before anything asks what throws: instances that share a body have one answer.
        cx.shapes.wanted = shape::wanted(opts.shapes);
        cx.packs_after = opts.packs_after.filter(|_| opts.asked.is_none());
        // Types are asked for from here on, which depend on what throws.
        cx.counted_missed = std::mem::take(&mut handed.counted_missed);
        let seed = opts.counted_seed.filter(|_| pass == 0);
        let standing = seed.map(|s| cx.seeded_standing(s));
        let can_throw = handed.can_throw.take();
        let locs = std::mem::take(&mut handed).give(&mut cx);
        // (What throws goes by which files are edited, which these say.)
        cx.locs = locs.or_else(|| {
            opts.source_map
                .map(|sm| srcloc::LocMap::new(sm, opts).into())
        });
        cx.take_can_throw(can_throw, standing);
        cx.check_can_throw();
        cx.find_rejecting();
        cx.lay.endless = Some(endless.clone());
        cx.open_answered_shapes();
        cx.proxy_loaded = cx.find_proxy_class().is_some();
        cx.cell_checks = opts.cell_checks;
        cx.heap_hooks = opts.heap_hooks;
        cx.heap_checks = opts.heap_hooks && opts.heap_checks;
        cx.target = opts
            .target
            .map_or_else(crate::c_abi::host_triple, str::to_string);
        cx.executor_object = opts.executor_object || super::c_call::wasm32(&cx.target);
        cx.entries = opts.entries;
        cx.cpu_checks.no_extensions = opts.no_cpu_extensions;
        cx.native_threads = opts.native_threads.to_vec();
        cx.jit = opts.jit;
        cx.unwinding.always = opts.pads;
        cx.no_await_steps = no_await_steps;
        cx.entry_no_steps = entry_no_steps;
        cx.facts_only = facts_only;
        cx.may_sketch = facts_only && may_sketch;
        // Not where the pass's context or its types are kept for a later version.
        cx.traces.on = !keep && !want_seed;
        let by_glue = |seed: &super::CountedSeed| seed.glue_makes_traced();
        cx.traces.keeps = pass > 0 || opts.counted_seed.is_some_and(by_glue);
        cx.late.on = facts_only;
        // The collector's lowering reads the cycle-capable set (`Cx::tracked_class`): a program
        // that has it computes the set on every pass (`ClosedCycles`).
        cx.report_sites = opts.cycle_sites || (opts.debug_report && debug_counted());
        cx.cycle_facts = cx.report_sites || cx.collects_cycles();
        cx.glue_slots.keep_all = want_seed || glue::demand_off();
        cx.finds_keys_in_tables = opts.shapes;
        cx.shapes.on = cx.shapes.wanted;
        cx.debug = (opts.debug_info && cx.locs.is_some()).then(Default::default);
        cx.debug_std = opts.debug_std;
        if let (0, Some(seed)) = (pass, opts.counted_seed) {
            seeded = !seed.is_empty();
            cx.borrowed_start = seeded && seed.borrowed;
            counted = cx.with_seed(counted, seed);
            cx.check_tables(&counted);
            cx.boxing = counted.clone();
        }
        // Not where the pass computes which types can form cycles: what a record's glue shares while
        // that isn't known would be counted, and is not once it is.
        let from_literals = pass == 0 && opts.counted_seed.is_none() && !cx.cycle_facts;
        let shaped = match from_literals {
            true => cx.shaped_literals(),
            false => vec![],
        };
        if !shaped.is_empty() {
            counted.record_shaped.extend(shaped.iter().copied());
            cx.boxing = counted.clone();
        }
        match opts.asked {
            Some(_) => record::start((cx.boxing.fields().into_iter()).chain(cx.facts.fields())),
            // One before this that was given up in the middle (`crate::refusing`) may still note.
            None => record::off(),
        }
        // `VELT_LOWER_ALL_SLOTS`: constants nothing reads stay in too (tests compare both).
        let leaves = (!keep || cx.jit) && std::env::var_os("VELT_LOWER_ALL_SLOTS").is_none();
        match leaves_out {
            _ if !leaves => {}
            true => {
                cx.find_silent_slots(pass > 0 || known);
                if let Some(seed) = opts.counted_seed {
                    cx.need_slots(&seed.slots);
                }
            }
            false => cx.note_read_slots(),
        }
        if let Some((t, i)) = &trial {
            assert_eq!(pass, 0);
            super::module_state::trial::work(&mut cx, &t.0, *i);
        }
        super::module_state::trial::begin();
        cx.seed_functions();
        SETUP.set(pass_start.elapsed().as_secs_f64() * 1e3);
        cx.drain(false);
        cx.build_iface_glues();
        cx.seed_c_exports();
        cx.seed_calls_out();
        // `velt_main` last: what it sets up depends on everything else, module state's slots,
        // whether the program reaches tasks (`reaches_tasks`) and the static atomics' release
        // (`Cx::drain`).
        cx.func(Work::Main);
        cx.drain(true);
        while cx.build_iface_glues() {
            cx.drain(true);
        }
        cx.seed_trap_flush();
        cx.traces.last = true;
        cx.drain(true);
        while cx.build_iface_glues() || cx.traces_again() {
            cx.drain(true);
        }
        cx.build_fn_tables();
        if profile {
            eprintln!("velt-lower: pass split: set up {:.0} ms, queue {:.0} ms, of it other works {:.0} ms; {} MB at most", SETUP.get(), super::module_state::trial::DRAIN.take(), super::module_state::trial::OTHER.take(), super::module_state::trial::hwm());
        }
        lower_profile::end_pass(pass, pass_start.elapsed());
        if profile {
            super::module_state::waves::WAVES.with_borrow_mut(|w| w.say());
        }
        cx.shapes_close();
        if !cx.shaped_found(&shaped) {
            // Nothing the pass found of the types it started from is the program's.
            again(pass, "a record type taken for a shaped one is none");
            record::stop();
            counted = boxing::Boxing::initial(Whole::new(hir));
            handed = Handed::take(&mut cx);
            types = cx.types;
            continue;
        }
        let mut next = cx.close_boxing();
        let too_early = cx.with_traced(&mut counted, &next);
        // Not where the pass's context or its types are kept for a later version.
        // What a build after an edit starts from has them all but for the edit's.
        if next != counted && !keep && !want_seed && (!seeded || cx.borrowed_start) {
            if let Some(complete) = cx.kept_but_interior(&next) {
                if profile {
                    let n = cx.late.again;
                    eprintln!("velt-lower: pass {pass} kept: {n} functions lowered again for what is borrowed inside counted objects");
                }
                (next, counted) = (complete.clone(), complete);
            } else if counted.same_but_interior(&next) {
                untold = false;
            }
            if let Some(why) = cx.late.not_kept.take().filter(|_| profile) {
                eprintln!("velt-lower: pass {pass} not kept: {why}");
            }
        }
        if cx.late.on && next != counted {
            next = cx.again_late(next);
            if profile {
                let n = cx.late.again;
                eprintln!("velt-lower: pass {pass}: {n} functions lowered again for a late answer");
            }
        }
        if next == counted && seeded && cx.seed_outlived(&next) {
            again(
                pass,
                "without the seed: a lock or the proxies may follow it",
            );
            return lower_passes(hir, &boxing::without_seed(opts), want, keep);
        }
        if opts.asked.is_some() && (next != counted || cx.sketches()) {
            let asked = record::stop();
            keep::report(&mut cx, &asked);
            asked_before.push(cx.said_by_functions(asked));
        }
        if next == counted && leaves && !leaves_out && cx.may_leave_out() {
            leaves_out = true;
            again(pass, "without the constants nothing reads");
            record::stop();
            handed = Handed::take(&mut cx);
            types = cx.types;
            continue;
        }
        leaves_out = true;
        if next == counted && cx.sketches() {
            // Only a lock shared by value, an error, is never counted: the pass again, whole.
            may_sketch = false;
            again(pass, "a lock shared by value is never counted");
            handed = Handed::take(&mut cx);
            types = cx.types;
            continue;
        }
        if let (true, Some(e)) = (next == counted, too_early) {
            again(
                pass,
                &format!("asked before the program's closures were known: {e:?}"),
            );
            record::stop();
            handed = Handed::take(&mut cx);
            types = cx.types;
            continue;
        }
        if next == counted && cx.stands_otherwise(&next) {
            again(pass, "a proxy may stand in for others than the seed said");
            record::stop();
            handed = Handed::take(&mut cx);
            types = cx.types;
            continue;
        }
        if next == counted {
            // The counted types are complete: this pass's functions are the program's, once
            // those left unversioned are versioned.
            cx.version_deferred();
            cx.check_set_kinds(&next);
            if let Some(k) = super::module_state::trial::wanted()
                .filter(|_| !cx.count_missed() && cx.funcs.len() > 3_000)
            {
                eprintln!(
                    "TRIAL after pass {pass}: {} functions, {} MB",
                    cx.funcs.len(),
                    super::module_state::trial::rss()
                );
                let t = super::module_state::trial::Trial::of(&cx, k);
                drop(cx);
                drop(handed);
                super::module_state::trial::run(hir, opts, t);
            }
        }
        if cx.count_missed() {
            // Of a finite set, the program's functions: each such pass counts one more of them.
            again(pass, "a function throws that was found not to");
            if next == counted {
                record::stop();
            }
            handed = Handed::take(&mut cx);
            types = cx.types;
            counted = next;
            continue;
        }
        if profile {
            let kind = if facts_only { "facts only" } else { "whole" };
            let (n, t) = (cx.versioned, view_unswitch::plain::take_terms());
            eprintln!(
                "velt-lower: pass {pass} {kind}: view loops versioned in {n} functions, {t} terms kept"
            );
            let steps = view_unswitch::whole::take_steps();
            eprintln!(
                "velt-lower: pass {pass}: {steps} steps through functions for their versions"
            );
        }
        if profile {
            let n = cx.sketched;
            eprintln!("velt-lower: pass {pass}: {n} functions built as their calls alone");
        }
        if let Some(mb) = lower_profile::peak_mb().filter(|_| profile) {
            eprintln!("velt-lower: peak {mb} MB after pass {pass}");
        }
        if profile && cx.shapes.on {
            let (shared, per_type) = cx.shapes.counts();
            eprintln!("velt-lower: pass {pass}: {shared} shared instances for {per_type} per type");
        }
        if profile && next != counted {
            eprintln!("velt-lower: pass {pass} grew: {}", counted.changes(&next));
            if pass > 0 || seeded {
                let late = cx.found_names(&counted, &next).join("; ");
                eprintln!("velt-lower: pass {pass} found: {late}");
            }
        }
        if profile {
            // Only a build that asks for the set pays for its analysis (`ClosedCycles`).
            let cycles = match next.cycles.0 {
                Some(_) => "computed",
                None => "not computed",
            };
            eprintln!("velt-lower: pass {pass}: cycle-capable set {cycles}");
        }
        if next == counted {
            // A lock shared by value is never counted: it is reported below.
            if cx.facts.unmet.get() && cx.shared_locks.is_empty() {
                ice("a shared type was not counted");
            }
            if opts.debug_report && debug_counted() {
                // The set the pass closed with is the one reported: the analysis depends only on
                // the counted types and the pass's facts.
                if next.cycles.0.as_ref() != Some(&cx.cycle_analysis(false).0) {
                    ice("the cycle-capable types changed after their pass closed");
                }
                eprintln!("velt: counted types: {}", cx.counted_names().join(", "));
                eprintln!("velt: needed types: {}", cx.needed_names().join(", "));
                eprintln!("velt: weak-capable types: {}", cx.weak_names().join(", "));
                let (cycles, sites, witnesses) = cx.cycle_report();
                eprintln!("velt: cycle-capable types: {}", cycles.join(", "));
                for line in sites {
                    eprintln!("velt: cycle-capable sites: {line}");
                }
                for line in witnesses {
                    eprintln!("velt: cycle-capable cycle: {line}");
                }
            }
            if opts.debug_report && std::env::var_os("VELT_DEBUG_PROXY").is_some() {
                eprintln!("velt: proxiable types: {}", cx.proxiable_names().join(", "));
            }
            if let Some(asked) = opts.asked {
                let all = record::stop();
                keep::report(&mut cx, &all);
                *asked.borrow_mut() = cx.said(all, std::mem::take(&mut asked_before));
            }
            cx.check_needed(&next);
            let mut diags = cx.nothing_clash_diagnostics();
            diags.extend(cx.too_large_diagnostics());
            diags.extend(cx.fresh_fn_diagnostics());
            diags.extend(cx.counted_atomic_diagnostics());
            diags.extend(cx.counted_lock_diagnostics());
            diags.extend(cx.atomic_copy_diagnostics());
            diags.extend(cx.unavailable_diagnostics());
            diags.extend(cx.unreduced_diagnostics());
            diags.extend(cx.instance_diagnostics());
            cx.unfreeze_module_reach();
            let last = opts.counted_seed.filter(|_| seeded);
            let seeds = match want {
                Want::Program => Seeds::default(),
                Want::Seed => {
                    let asks = cx.asks();
                    let mut version = cx.seed(&next);
                    version.uses_std(hir, opts.counted_seed);
                    version.outgrown =
                        last.is_some_and(|s| s.outgrown || boxing::outgrown(&s.asks, &asks));
                    (version.asks, version.started) = (asks, boxing::Started(last.is_some()));
                    // The versions of a running program keep what one of them has left.
                    let start = (!version.outgrown).then(|| start_after(&mut cx, &next, last));
                    Seeds {
                        version: Some(version),
                        start: start.flatten(),
                    }
                }
                Want::Start => Seeds {
                    version: None,
                    start: start_after(&mut cx, &next, last),
                },
            };
            let (missed, thrown) = (cx.counted_missed.clone(), cx.can_throw.clone());
            let sched = (cx.sched_steps, !cx.sched_observers.is_empty());
            // A pass that left the steps out for what an earlier one had found of the program,
            // and that finds something observing them: lowered again with them.
            let wrong_guess = steps_guessed && cx.observes_steps();
            // For the pass that one of the reasons below asks for.
            let types_now = (wrong_guess || !no_await_steps).then(|| cx.types.clone());
            let kept_types = || types_now.unwrap_or_else(|| ice("a pass more without its types"));
            let only_inline_all = (cx.sched_observers.iter())
                .all(|s| *s == async_fn::await_order::INLINE_ALL)
                && !cx.sched_observers.is_empty();
            let entry_poll =
                (cx.hir.entry()).and_then(|d| cx.asyncs.get(&(d, vec![])).map(|i| i.poll));
            let (program, cx) = match keep {
                true => (cx.finish_kept(want_seed), Some(cx)),
                false => (cx.finish(), None),
            };
            if wrong_guess {
                again(pass, "something observes the await steps left out");
                (no_await_steps, steps_guessed, may_guess_steps) = (false, false, false);
                types = kept_types();
                (handed.counted_missed, handed.can_throw) = (missed, thrown);
                counted_passes += 1;
                continue;
            }
            if !no_await_steps && async_fn::await_order::unobservable(&program, sched) {
                // Lower again without the steps: the program then has no step code at all.
                again(pass, "nothing observes its await steps");
                no_await_steps = true;
                types = kept_types();
                (handed.counted_missed, handed.can_throw) = (missed, thrown);
                counted_passes += 1;
                continue;
            }
            if !keep
                && !no_await_steps
                && !entry_no_steps
                && only_inline_all
                && async_fn::await_order::entry_takes_no_steps(&program, sched.0, entry_poll)
            {
                // Lower again without the entry's steps.
                again(pass, "nothing observes the entry's await steps");
                entry_no_steps = true;
                types = kept_types();
                (handed.counted_missed, handed.can_throw) = (missed, thrown);
                counted_passes += 1;
                continue;
            }
            return (program, diags, seeds, cx);
        }
        // The program is lowered again anyway: without the `await` steps when nothing of it so far
        // observes them, which saves the pass that would leave them out at the end.
        // Until something does, which more counted types may bring: the steps are back for good.
        if steps_guessed && cx.observes_steps() {
            (no_await_steps, steps_guessed, may_guess_steps) = (false, false, false);
        } else if may_guess_steps && !no_await_steps && cx.steps_unobserved() {
            (no_await_steps, steps_guessed) = (true, true);
        }
        handed = Handed::take(&mut cx);
        types = cx.types;
        if !counted.same_but_call_keys(&next) {
            counted_passes += 1;
        }
        counted = next;
        if untold {
            counted.forget_interior();
        }
    }
    ice("the counted types did not converge")
}

/// `VELT_DEBUG_COUNTED` is set: the program's own lowering prints its counted, weak-capable and
/// cycle-capable types (`LowerOptions::debug_report`).
fn debug_counted() -> bool {
    std::env::var_os("VELT_DEBUG_COUNTED").is_some()
}
thread_local! { static SETUP: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) }; }
