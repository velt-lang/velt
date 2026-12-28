//! Units in sema (#2943 M1, docs/internals/design/build-architecture.md): with
//! `CheckOptions::units` (`VELT_UNITS` set for `velt check`),
//! std is collected and every std body checked as a unit of its own, before anything of the app;
//! then std's definitions are frozen ([`crate::ctx::DefTable`]) and the app is collected and its
//! bodies checked against them. A write to a std definition while the app is checked is a place
//! where the program still changes std, counted by location (`VELT_UNITS_FREEZE`) and printed at
//! the end of the check.
//!
//! With `VELT_UNITS=1` the passes after the bodies (generated code, ownership, throws) still run
//! once over every definition, with the freeze lifted. With `VELT_UNITS=2` std is a check of its
//! own ([`Stage::Std`]: its rounds and its passes after the bodies), frozen, and each of the
//! app's rounds starts from a copy of it ([`Stage::App`]); the app's passes run with std's copy
//! frozen, and std is thawed only for building the program. With all of std checked, the driver
//! loads every std file (`velt check`'s `with_all_std`) and nothing is checked lazily
//! (`body::lazy_std`).
//!
//! A copy of std's context shares its code generator (`Ctx`'s `Clone`): an app round that
//! generates code writes into the generator std's stage and the other rounds use, as rounds of
//! one check already share the driver's. That is where a leak between rounds would come from.

pub(crate) mod asked;
pub(crate) mod at;
pub(crate) mod body_facts;
pub(crate) mod codec;
pub(crate) mod disk;
pub(crate) mod fit;
pub(crate) mod glue;
pub(crate) mod imports;
pub(crate) mod made;
pub(crate) mod modes;
pub(crate) mod raised;
pub(crate) mod std_calls;
pub(crate) mod std_facts;

pub(crate) use at::stage2;

use crate::ctx::Ctx;

/// Which part of a check by units a context checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    /// std, then the app, in one context (`VELT_UNITS=1`).
    Both,
    /// std alone, as a check of its own with its rounds (`VELT_UNITS=2`).
    Std,
    /// The app, from a copy of std's frozen unit (`VELT_UNITS=2`).
    App,
}

static OVER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Is the check at work one of packages over std's finished unit, whose outcome is a unit too?
pub(crate) fn over() -> bool {
    OVER.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn begin_over() {
    OVER.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// What a finished unit's check keeps for a later unit's: each pass's summary of the unit's
/// bodies, which the later unit's check starts from instead of reading those bodies again.
#[derive(Clone, Default)]
pub struct Summaries {
    /// What each generic function of the unit needs of the types it is given, for `json`'s
    /// check (converted, printed or read without a lock through a type parameter).
    pub(crate) json_needs: crate::json::JsonNeeds,
    /// What each body and initializer of the unit does with module state
    /// (`module_state::check_locked_access`).
    pub(crate) state_facts: crate::module_state::StateFacts,
    /// What the `with` checks find of the unit's functions alone (`ownership::locked::of_unit`).
    pub(crate) locked: codec::lazy_value::LazyValue<crate::ownership::LockedOfUnit>,
    /// Which of the unit's functions call what (`ownership::std_callers`).
    pub(crate) calls: codec::lazy_value::LazyValue<crate::ownership::StdCalls>,
    /// The object types whose fields each of the unit's functions writes, for those that write one
    /// (`crate::assigned_fields`).
    pub(crate) assigned: codec::lazy_value::LazyValue<
        rustc_hash::FxHashMap<crate::hir::DefId, Vec<crate::hir::DefId>>,
    >,
    /// The modules each module of the unit names in its code (`crate::linked`).
    pub(crate) module_edges: crate::linked::ModuleEdges,
    /// The unit's functions that hand a parameter to a channel, with those parameters
    /// (`ownership::boundary`).
    pub(crate) senders: rustc_hash::FxHashMap<crate::hir::DefId, Vec<usize>>,
    /// The unit's functions that install a parameter on the workers, with those parameters
    /// (`ownership::boundary`, #5224).
    pub(crate) installers: rustc_hash::FxHashMap<crate::hir::DefId, Vec<usize>>,
    /// The unit's code that reads a `shared` value (`Ctx::frozen_reads`, [`app_reads_shared`]).
    pub(crate) shared_readers: Users,
    /// The unit's code that calls a property as a method, by its name (`o.f()`), and by a key that
    /// isn't written (`o[k]()`): `iface_method_values::MethodValues::called` and `called_computed`.
    pub(crate) called: rustc_hash::FxHashMap<String, Users>,
    pub(crate) called_computed: Users,
    /// The types the unit's code converts to `any`, and the types it noted for it with those in them
    /// (`object_ifaces::any_sources`).
    pub(crate) any_types: rustc_hash::FxHashMap<crate::hir::TyId, Users>,
    pub(crate) any_seen: rustc_hash::FxHashSet<crate::hir::TyId>,
    /// What each of the unit's functions gives a type an error set from (`FnCx::throw_check`: a
    /// `catch` variable, a call's `Promise<T, E>`), with the error type given: the program may
    /// make it throw more (`throws::std_callers`), and the function is then checked again
    /// ([`glue`]).
    pub(crate) typed_throws: rustc_hash::FxHashMap<crate::hir::DefId, Vec<TypedThrow>>,
    /// What the body of each of the unit's functions asked of the whole program when it was checked
    /// (`asked`): one whose answer is another for the program is checked again ([`glue`]).
    pub(crate) asked: rustc_hash::FxHashMap<crate::hir::DefId, Vec<asked::Question>>,
    /// Those of the unit's `Ctx::glue_bodies` with a dispatch over the program's classes: one is checked
    /// again when the program has more modules of std ([`glue`]). The others only call through
    /// `any`, which no module changes.
    pub(crate) dispatches: rustc_hash::FxHashSet<crate::hir::DefId>,
    /// How many implementations the unit has (`Ctx::impls`): the program's come after them.
    pub(crate) impls: u32,
    /// The unit's code that reads, calls or writes a member of an `any` (`AnyDefs::members`,
    /// `lazy_std`'s walk).
    pub(crate) member_readers: Users,
    /// The declared modes of the unit's functions and interface slots whose modes its inference
    /// raised, sorted: the unit itself holds the raised ones; the app's bodies read these
    /// (`modes`).
    pub(crate) declared_modes: Vec<modes::Modes>,
    /// The app's bodies are being checked: they see `declared_modes` (`modes`). False in a saved
    /// unit.
    pub(crate) declared_now: bool,
    /// std's function-type throws sites (the traps of `ProxyHandler`) with the types std's
    /// check resolved them to, before any program stored into them: the app's rounds give a
    /// closure made for one what their seeds give the site (`Ctx::app_trap_error`).
    pub(crate) trap_sites: Vec<(velt_common::Span, crate::hir::TyId)>,
    /// std's object conversions and how its code looks at values, which std's check of them
    /// took (`object_copies::check`): the app's check checks them again with the program's
    /// writes and looks, as a whole-program check does, and std's JSON needs number its looks
    /// (`Seen::Dynamic`) among them. Moved into the unit's `object_copies` when it is finished.
    pub(crate) copies: crate::object_copies::Copies,
    /// The span of each std function's body, and how many of each list of `copies` std's check
    /// left: the app's check drops what std recorded in the bodies it doesn't reach
    /// (`object_copies::units_reached`).
    pub(crate) body_spans:
        codec::lazy_value::LazyValue<Vec<(crate::hir::DefId, velt_common::Span)>>,
    pub(crate) copies_lens: Vec<u32>,
    /// std's method calls whose trailing arguments take the callee's default (left out, or
    /// `undefined` written for them), by the call's span: the number of arguments written
    /// (`std_calls`, #3789).
    pub(crate) left_out_calls: rustc_hash::FxHashMap<velt_common::Span, u32>,
    /// std's method calls where an argument before those may be `undefined` for a parameter
    /// with a default, or that take std's own general fill slot: no slot a program adds can
    /// apply an override's default there (#3789; a test keeps std without them).
    pub(crate) left_out_general: rustc_hash::FxHashSet<velt_common::Span>,
    /// What the app's passes raise of the unit's definitions, kept beside them while they are
    /// frozen (`raised`); empty in a saved unit.
    pub(crate) raised: raised::Raised,
    /// The unit's functions whose bodies a check can do without (`crate::std_known`).
    pub(crate) known: crate::std_known::UnitKnown,
    /// The implementations the unit converts values to and the types it makes dynamic, which
    /// decide the interface methods dispatch reaches (`crate::dispatch::Converted`).
    pub(crate) converted: crate::dispatch::Converted,
    /// The unit's check asked where the program writes a key directly (`Ctx::direct_write`, for
    /// a `defineProperty` call in the unit's code): the unit then depends on the program's
    /// direct writes, so it is not served to, or kept by, a program that has any (`disk`).
    pub(crate) reads_direct_writes: bool,
    /// The methods and constructors of the unit's classes and structs, by owner, in definition
    /// order (`lazy_std::live`'s map, which the app's stage extends with its own definitions
    /// instead of reading every one of the unit's, each read decoding it).
    pub(crate) methods_by_owner: rustc_hash::FxHashMap<crate::hir::DefId, Vec<crate::hir::DefId>>,
    /// The classes of the unit that extend another, directly or not, by that other class, in
    /// definition order (the local-async check's subclass map, which the app's stage extends
    /// with its own classes).
    pub(crate) subclasses: rustc_hash::FxHashMap<crate::hir::DefId, Vec<crate::hir::DefId>>,
    /// The classes of the unit that declare a `[Symbol.toPrimitive]`, and those that declare a
    /// `valueOf()`, in definition order: the app's bodies ask for them with the program's own
    /// (`Ctx::classes_declaring`).
    pub(crate) primitive_classes: Vec<crate::hir::DefId>,
    /// The methods the constructor of a class of the unit calls on `this`, by class, where it calls one a
    /// subclass can override (`crate::ctor_reads::std_bases`): a unit from disk has no constructor's source.
    pub(crate) ctor_calls: rustc_hash::FxHashMap<crate::hir::DefId, Vec<String>>,
    pub(crate) value_of_classes: Vec<crate::hir::DefId>,
    /// The unit's definitions that convert an `any` to the options an error's `cause` is given in
    /// (`names_cause`): none today, which a test checks. One of them counts for every program,
    /// whether it has that code or not.
    pub(crate) gives_options: Vec<crate::hir::DefId>,
    /// Each definition of the unit's kind ([`place`]) and module ([`NO_MODULE`] for an enum,
    /// which keeps none): the app's passes over every definition of a kind find the unit's in the
    /// modules the program loads without reading the others (`lazy_std::defs_of`; reading one
    /// decodes it).
    pub(crate) places: Places,
    /// The unit's module state slots, in definition order, but for those code's use of a class
    /// or generic function as a value makes (`Objects::class_values`): live with the module a
    /// program loads, whatever code it reaches (`lazy_std`'s walk of a check by units). Which of
    /// them the program initializes, and when, is its own check's (`module_state::order`).
    pub(crate) slots: Vec<crate::hir::DefId>,
    /// Per module of the unit that lowering looks into by name, by index: the functions it may look
    /// up there (`lazy_std::named_by_module`).
    pub(crate) named: Vec<(u32, Vec<crate::hir::DefId>)>,
    /// The unit's generated functions (`Ctx::generated_fns`, which then needs not read every one
    /// of its definitions).
    pub(crate) generated_fns: Vec<crate::hir::DefId>,
    /// The calls in the unit's code that can lead to an instance of one, in the order of their
    /// callers, and those of fields' defaults, by class (`generated::demand::kept_calls`).
    pub(crate) leading_calls: Vec<crate::generated::demand::kept_calls::Call>,
    pub(crate) leading_field_calls: Vec<(crate::hir::DefId, crate::hir::DefId)>,
    /// Which of the unit's definitions may add to the demand of generated functions
    /// (`generated::demand::of_unit`).
    pub(crate) demand: crate::generated::demand::of_unit::Kept,
    /// The unit's host functions (declared with `@host`), for the app's check that each is
    /// declared with the same types everywhere (`collect::host_sig::same_imports`).
    pub(crate) host_fns: Vec<crate::hir::DefId>,
    /// The unit's closures (`ownership::exclusive::runs_code`, which reads them without reading
    /// every definition).
    pub(crate) closures: Vec<crate::hir::DefId>,
    /// The unit's `private` methods, sorted (`any::dyn_members`, which leaves std's out of a
    /// class's `any` table without reading each method's record).
    pub(crate) private_fns: Vec<crate::hir::DefId>,
    /// Does any of the unit's functions share a `Mutex` or `RwLock` held by value in a capture
    /// (`lock_copies`)?
    pub(crate) shares_lock: bool,
    /// The unit's definitions whose code matches on a value of a union or reads it as one
    /// member, by union: those a view made of the union concerns (`union_views::finish`).
    pub(crate) union_uses: rustc_hash::FxHashMap<crate::hir::DefId, Vec<crate::hir::DefId>>,
}

/// A source of what a function throws, and the error type its body gave something from it.
pub(crate) type TypedThrow = (crate::defs::ThrowSrc, Option<crate::hir::TyId>);

/// The code of a unit that uses something a program pays for when its own code, or std code it
/// has, uses it. std's stage checks all of std, so that std uses it says nothing of a program.
#[derive(Clone, Default)]
pub(crate) struct Users {
    /// The functions whose bodies use it.
    fns: rustc_hash::FxHashSet<crate::hir::DefId>,
    /// Code outside a function uses it: every program has that.
    outside: bool,
}

impl Users {
    /// The body of `by` (`None`: code outside a function) uses it.
    pub(crate) fn note(&mut self, by: Option<crate::hir::DefId>) {
        match by {
            Some(d) => {
                self.fns.insert(d);
            }
            None => self.outside = true,
        }
    }

    /// Does some of this code, of the functions `has` holds for, belong to the program?
    pub(crate) fn any(&self, has: impl Fn(crate::hir::DefId) -> bool) -> bool {
        self.outside || self.fns.iter().any(|&d| has(d))
    }
}

/// Has the program the code of the unit's function `d`, as a whole-program check has checked it: std's
/// where the program reaches it, a package's always?
pub(crate) fn has_code(cx: &Ctx, d: crate::hir::DefId) -> bool {
    let std = match cx.unit_sums.places.get(d.0 as usize) {
        Some((_, m)) if m != NO_MODULE => cx.modules.get(m as usize).is_none_or(|m| m.is_std),
        _ => true,
    };
    !std || crate::body::lazy_std::walks(cx, d)
}

/// The kinds of [`Summaries::places`].
pub(crate) mod kind {
    pub(crate) const FN: u8 = 0;
    pub(crate) const ADT: u8 = 1;
    pub(crate) const ENUM: u8 = 2;
    pub(crate) const IFACE: u8 = 3;
    pub(crate) const GLOBAL: u8 = 4;
}

/// [`Summaries::places`]' module of a definition that keeps none.
pub(crate) const NO_MODULE: u32 = u32::MAX;

/// The kind and the module of each definition of a unit ([`Summaries::places`]), in a word each:
/// the kind in its low bits, and the module, plus one so that [`NO_MODULE`] is 0, above.
#[derive(Clone, Default)]
pub(crate) struct Places(codec::words::Words);

const KIND_BITS: u32 = 3;

impl Places {
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    pub(crate) fn get(&self, i: usize) -> Option<(u8, u32)> {
        let word = self.0.get(i)?;
        let module = (word >> KIND_BITS).wrapping_sub(1);
        Some(((word & ((1 << KIND_BITS) - 1)) as u8, module))
    }

    /// Each definition's, in order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (u8, u32)> + '_ {
        (0..self.len()).filter_map(|i| self.get(i))
    }
}

impl FromIterator<(u8, u32)> for Places {
    fn from_iter<I: IntoIterator<Item = (u8, u32)>>(all: I) -> Places {
        let word =
            |(kind, module): (u8, u32)| u32::from(kind) | module.wrapping_add(1) << KIND_BITS;
        Places(all.into_iter().map(word).collect())
    }
}

codec::tuples! {
    Places(words)
}

/// A definition's kind and module ([`Summaries::places`]).
pub(crate) fn place(info: &crate::defs::DefInfo) -> (u8, u32) {
    use crate::defs::DefInfo;
    let m = |m: usize| m as u32;
    match info {
        DefInfo::Fn(f) => (kind::FN, m(f.module)),
        DefInfo::Adt(a) => (kind::ADT, m(a.module)),
        DefInfo::Enum(_) => (kind::ENUM, NO_MODULE),
        DefInfo::Iface(i) => (kind::IFACE, m(i.module)),
        DefInfo::Global(g) => (kind::GLOBAL, m(g.module)),
    }
}

// The encoding of a finished unit (`codec`): every field, so a new one fails to build.
codec::structs! {
    Summaries {
        json_needs, state_facts, locked, calls, assigned, module_edges, senders, installers, shared_readers, called, called_computed, any_types, any_seen, asked, dispatches, impls, member_readers, typed_throws,
        declared_modes, declared_now, trap_sites, copies, body_spans, copies_lens, left_out_calls, left_out_general, raised, known,
        converted, reads_direct_writes, methods_by_owner, subclasses, primitive_classes, ctor_calls, value_of_classes, gives_options, places, slots, named,
        generated_fns, leading_calls, leading_field_calls, demand, host_fns, closures, private_fns, shares_lock, union_uses,
    }
    Users { fns, outside, }
}

/// Before the app's passes after the bodies (`VELT_UNITS=2`): the program reads a `shared` value
/// (`Ctx::frozen_reads`) when its own code does, or the std code it has
/// (`lazy_std::units_live_set`) does. std's stage reads all of std, so its own answer is not the
/// program's ([`finish_std`] drops it).
pub(crate) fn app_reads_shared(cx: &mut Ctx) {
    if cx.units_stage != Stage::App || cx.frozen_reads {
        return;
    }
    crate::body::lazy_std::prepare_walk(cx);
    let has = |d| crate::body::lazy_std::walks(cx, d);
    cx.frozen_reads = cx.unit_sums.shared_readers.any(has);
}

/// `check_definitions` ([`crate::analysis`]) by units: std collected and checked, frozen, then
/// the app.
pub(crate) fn check_definitions(cx: &mut Ctx) {
    let app: Vec<usize> = (0..cx.modules.len())
        .filter(|&m| !cx.in_first_unit(m) && !cx.is_generated_module(m))
        .collect();
    if cx.units_stage != Stage::App {
        crate::timings::pass("units: std", || {
            crate::collect::collect_std(cx);
            // What a hint may name (`throws::hints`): the definitions collected, before the
            // bodies make closures.
            cx.collected_defs = cx.defs.len();
            crate::body::iface_defaults(cx, 0);
            crate::decorators::check(cx, 0);
            crate::body::expr::virtual_defaults::build_fill_bodies(cx, 0);
            crate::body::check_bodies(cx);
        });
    }
    if cx.units_stage == Stage::Std {
        modes::declared(cx);
        // The passes after the bodies run for std alone (`crate::analyze`); it is frozen once
        // its rounds are done (`crate::rounds`).
        return;
    }
    if cx.units_stage == Stage::Both {
        // Where std ends, with what the live walk reads of a unit (`body::lazy_std::walk_base`):
        // the analyses that ask which std code the program has take what lazy std would have
        // loaded for it, as the app's stage of `VELT_UNITS=2` does, not all of std (#5128).
        cx.both_std_end = cx.defs.len() as u32;
        // Asked for by std's bodies, before the program's constants had types.
        cx.symbol_members = None;
        cx.unit_sums.places = cx.info.iter().map(place).collect();
        cx.unit_sums.impls = cx.impls.len() as u32;
        cx.unit_sums.slots = slots(cx);
        cx.freeze_defs();
        #[cfg(test)]
        codec::hook::std_unit(cx);
        // The memos std's bodies built hold std's definitions alone (the dispatch groups, the
        // subclasses): the app's check builds them again over its own too, as the app's stage
        // of `VELT_UNITS=2` does after `finish_std` (#3887).
        codec::unit::clear_memos(cx);
    }
    // A unit keeps them for each program.
    if !cx.makes_unit() {
        own_names(cx);
    }
    // The app's bodies see std's modes as declared, as in a whole-program check (`modes`).
    cx.unit_sums.declared_now = cx.units_stage == Stage::App;
    crate::timings::pass("units: app", || {
        crate::script_tdz::check(cx);
        // In one context the program's definitions may have moved since the round before: the
        // seeds follow them before a signature reads its sets (#5340).
        cx.move_seed_defs(cx.info.len());
        let from = crate::collect::collect_app(cx, &app);
        crate::std_known::plan_unit(cx);
        cx.collected_defs = cx.defs.len();
        cx.move_hints(from.defs as usize);
        crate::body::iface_defaults(cx, from.defs);
        crate::decorators::check(cx, from.defs);
        crate::global_this::declare(cx);
        // What a check that expects views demands, as a whole-program check does before its
        // bodies (`Proxy`'s module itself is loaded by the walk, `live_units`).
        crate::object_view_demand::demand_proxy(cx);
        crate::field_inference::infer(cx);
        if crate::field_inference::starts_over(cx) || cx.load_refused() {
            return;
        }
        crate::body::check_added(cx, from);
        // Before std's glue is looked for, a walk over what the program reaches.
        crate::expansive_types::check_early(cx);
        if cx.objects.endless {
            return;
        }
        crate::view_refusal::early_fills::decide(cx);
        glue::check(cx, from.defs);
        crate::body::finish_bodies(cx, from.defs);
        crate::field_inference::converted_partials(cx);
    });
    cx.unit_sums.declared_now = false;
    if cx.makes_unit() {
        modes::declared_over(cx);
    }
    if cx.units_stage == Stage::Both {
        cx.thaw_defs();
    }
}

/// Before the app is checked: a type std names by an alias (`BlobPropertyBag` for `{ type?: string
/// }`) keeps that name for messages only where the program loads the alias's module. Elsewhere the
/// program's type is its own, shown as it is written, or by the program's alias of it.
fn own_names(cx: &mut Ctx) {
    let loaded = crate::body::lazy_std::first_loaded(cx);
    let homes = &cx.gen.binding.alias_homes;
    cx.alias_names.retain(|t, _| {
        homes
            .get(t)
            .is_none_or(|&(m, ..)| loaded.get(m).copied().unwrap_or(true))
    });
}

/// [`Summaries::slots`] of std's finished stage.
fn slots(cx: &Ctx) -> Vec<crate::hir::DefId> {
    let values: rustc_hash::FxHashSet<crate::hir::DefId> =
        (cx.objects.class_values.iter()).map(|(_, g)| *g).collect();
    (0..cx.info.len())
        .filter(|&i| matches!(&cx.info[i], crate::defs::DefInfo::Global(g) if g.stored))
        .map(|i| crate::hir::DefId(i as u32))
        .filter(|d| !values.contains(d))
        .collect()
}

/// End std's stage (`VELT_UNITS=2`): what only std's own bodies and passes read, and the memos
/// built over std's definitions alone, are dropped (the unit does not save them, `codec::unit`),
/// so the app's rounds start from the unit a load from disk gives (`disk`); then freeze it.
pub(crate) fn finish_std(cx: &mut Ctx) {
    cx.thread_local_uses.clear();
    cx.throw_checks.clear();
    cx.loop_roots.clear();
    cx.closure_defs.clear();
    cx.rec = Default::default();
    // std's own check sealed the extended layouts (`collect::extended_layouts`): the app's
    // conversions widen the layouts of its own types, until its check seals them again.
    cx.objects.layouts.sealed = false;
    // Whether std's code read a `shared`, called through `any` or read a member of one is the
    // program's question: its std code's, not all of std's (`app_reads_shared`).
    cx.frozen_reads = false;
    cx.fn_sites.any_calls = false;
    cx.fn_sites.fn_methods = false;
    cx.fn_sites.takes_errors = false;
    cx.fn_sites.any_promises = false;
    if let Some(a) = &mut cx.any {
        a.members = false;
    }
    // As a load from disk starts: nothing asked, nothing noted.
    cx.fills_early = Default::default();
    // The declared modes of what std's inference raised, for the app's bodies (`modes`).
    modes::keep_declared(cx);
    // A unit made over std's finished one has them: std's alone, before any code stored into them.
    if !over() {
        cx.unit_sums.trap_sites = cx.std_trap_sites();
    }
    if std::env::var_os("VELT_LB").is_some() {
        for (w, l) in [
            ("held", &cx.changes_held),
            ("lockfree", &cx.lock_free_callbacks),
            ("viewless", &cx.viewless_callbacks),
        ] {
            for d in l {
                eprintln!("SET {w} {}", cx.fn_info(*d).name);
            }
        }
    }
    cx.unit_sums.any_seen = cx.object_impls.seen.clone();
    body_facts::note(cx);
    // The hooks std's own bodies asked for: a program has those of the std code it reaches. A
    // package's code runs in the program, with what it asked for.
    if cx.modules.iter().all(|m| m.is_std) {
        cx.lazy.forget_asked();
        cx.whole = Default::default();
    }
    // What std's stage found of the program's own code (none of it) is asked again by the app's.
    cx.object_copies = std::mem::take(&mut cx.unit_sums.copies);
    cx.unit_sums.copies_lens = crate::object_copies::units_reached::lens(&cx.object_copies);
    let spans = crate::object_copies::units_reached::body_spans(cx);
    cx.unit_sums.body_spans = codec::lazy_value::LazyValue::ready(spans);
    cx.object_copies.makes_proxies = None;
    cx.object_copies.trap_proxies = None;
    cx.unit_sums.methods_by_owner = crate::body::lazy_std::methods_by_owner(cx, 0);
    cx.unit_sums.subclasses = crate::ownership::subclasses_from(cx, 0);
    cx.unit_sums.primitive_classes = cx.classes_declaring(asked::Question::ToPrimitive);
    cx.unit_sums.ctor_calls = crate::ctor_reads::ctor_calls(cx);
    cx.unit_sums.value_of_classes = cx.classes_declaring(asked::Question::ValueOf);
    cx.unit_sums.gives_options = crate::names_cause::giving_options(cx);
    cx.unit_sums.places = cx.info.iter().map(place).collect();
    cx.unit_sums.impls = cx.impls.len() as u32;
    cx.unit_sums.slots = slots(cx);
    cx.unit_sums.named = crate::body::lazy_std::named_by_module(cx);
    // Its declared functions and constants as `finalize::build_defs` makes them, which depends
    // on their records alone: built here, the app's stage reads none of the records.
    for i in 0..cx.info.len() {
        let fixed = matches!(
            cx.info[i],
            crate::defs::DefInfo::Fn(_) | crate::defs::DefInfo::Global(_)
        );
        if fixed && cx.defs[i].is_none() {
            cx.defs[i] = crate::finalize::fixed_def(cx, i);
        }
        // Its functions with bodies take their error types as `build_defs` gives them: the
        // app's stage builds none of std's definitions again but the program's glue.
        if matches!(cx.defs[i], Some(crate::hir::Def::Fn(_))) {
            crate::finalize::finish_fn(cx, i);
        }
    }
    // Their stubs, with the error types so finished.
    cx.std_stubs = std_stubs(cx);
    // What the walk of a program's std code finds in each, so that it reads none of them.
    cx.std_walks = crate::body::lazy_std::std_walks(cx);
    cx.unit_sums.host_fns = (0..cx.info.len())
        .filter(|&i| matches!(&cx.info[i], crate::defs::DefInfo::Fn(f) if f.host.is_some()))
        .map(|i| crate::hir::DefId(i as u32))
        .collect();
    cx.unit_sums.closures = (0..cx.info.len())
        .filter(|&i| {
            matches!(&cx.info[i], crate::defs::DefInfo::Fn(f) if f.kind == crate::defs::FnKind::Closure)
        })
        .map(|i| crate::hir::DefId(i as u32))
        .collect();
    cx.unit_sums.private_fns = (0..cx.info.len())
        .filter(|&i| matches!(&cx.info[i], crate::defs::DefInfo::Fn(f) if f.is_private))
        .map(|i| crate::hir::DefId(i as u32))
        .collect();
    cx.unit_sums.shares_lock = crate::lock_copies::in_unit(cx);
    cx.unit_sums.union_uses = crate::union_views::uses(cx);
    crate::generated::demand::kept_calls::keep(cx);
    crate::generated::demand::of_unit::keep(cx);
    // std's own order: the app's is made anew, over the modules it links.
    cx.module_slots.clear();
    (cx.made, cx.checked) = Default::default();
    // The unit has them in `Ctx::key_orders`.
    debug_assert!(cx.rec.type_orders.is_empty());
    cx.rec.type_orders_at.clear();
    cx.freeze_defs();
    let locked = crate::ownership::locked_of_unit(cx);
    cx.unit_sums.locked = codec::lazy_value::LazyValue::ready(locked);
    let calls = crate::ownership::std_calls_of_unit(cx);
    cx.unit_sums.calls = codec::lazy_value::LazyValue::ready(calls);
    let assigned = crate::assigned_fields::of_unit(cx);
    cx.unit_sums.assigned = codec::lazy_value::LazyValue::ready(assigned);
    codec::unit::clear_memos(cx);
    cx.unit_base = cx.defs.len() as u32;
}

/// The stubs of std's functions with a body ([`Ctx::std_stubs`]), with the throws std's check
/// gave each.
fn std_stubs(cx: &Ctx) -> crate::ctx::DefTable<Option<crate::hir::Def>> {
    use crate::hir::Def;
    (0..cx.info.len())
        .map(|i| {
            let d = crate::hir::DefId(i as u32);
            let crate::defs::DefInfo::Fn(f) = &cx.info[i] else {
                return None;
            };
            let Some(Def::Fn(checked)) = cx.defs[i].as_ref().filter(|_| f.source.is_some()) else {
                return None;
            };
            let mut stub = crate::body::lazy_std::fn_stub(cx, d);
            if let Def::Fn(s) = &mut stub {
                s.throws = checked.throws;
                s.ret = checked.ret;
            }
            Some(stub)
        })
        .collect::<Vec<_>>()
        .into()
}

/// A check by units that std's unit can't serve: one with std's unreached modules as stubs
/// (`CheckOptions::std_stubs`) that could not be served from disk, or a program a check by units
/// refuses (`get message()` on an error class). [`crate::take_stubs_refused`] tells the driver,
/// which checks the program again whole-program, or with every std module when it makes std's
/// unit. One check by units at a time per process (the driver's).
static STUBS_REFUSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The import specifiers each module of the program's own load resolved, by module path: given
/// by the driver ([`set_program_load`]) for a check by units that loads all of std because no unit
/// on disk serves it. That load resolves re-exports of std's modules that only std modules the
/// program doesn't load ask a name of; the modules the program loads (`lazy_std::import_closure`)
/// are those its own load has, as with std's unit from disk.
static PROGRAM_LOAD: std::sync::Mutex<Option<std::sync::Arc<ProgramLoad>>> =
    std::sync::Mutex::new(None);

/// Each module's import specifiers its load resolved, by module path ([`set_program_load`]).
type ProgramLoad = rustc_hash::FxHashMap<String, Vec<String>>;

/// What the program's own load resolved of each module's imports (by path: the specifiers),
/// before the check loaded all of std; `None` for a check whose load is the program's own (with
/// stubs of the rest of std) or that has all of std from the start. One check by units at a time
/// per process (the driver's).
pub fn set_program_load(imports: Option<rustc_hash::FxHashMap<String, Vec<String>>>) {
    let mut kept = PROGRAM_LOAD.lock().unwrap_or_else(|e| e.into_inner());
    *kept = imports.map(std::sync::Arc::new);
}

/// [`set_program_load`]'s imports, when the driver gave them.
pub(crate) fn program_load() -> Option<std::sync::Arc<ProgramLoad>> {
    PROGRAM_LOAD
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// Refuse this check by units, for `why`.
pub(crate) fn refuse_stubs(why: &str) {
    at::units_say(format_args!("std's unit can't serve this check: {why}"));
    STUBS_REFUSED.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// Was the last check by units refused ([`refuse_stubs`]): with stubs of std's modules
/// (`CheckOptions::std_stubs`), for want of std's unit or its facts on disk, or for what the
/// program does, or for a function's body its unit left out, which the check read ([`left_out_read`])?
/// Then nothing it gave is the program's, and the driver checks it again. Clears the answer.
pub fn take_stubs_refused() -> bool {
    let read = left_out_read();
    STUBS_REFUSED.swap(false, std::sync::atomic::Ordering::SeqCst) || read
}

/// Did a check, on any of its threads, read a body its unit left out
/// ([`velt_syntax::ast::take_left_out_read`]) since the last call? A debug compiler stops at such a
/// read; a released one goes on, and what it made of it must not be used.
pub fn left_out_read() -> bool {
    let read = velt_syntax::ast::take_left_out_read();
    if let Some(what) = &read {
        at::units_say(format_args!("std's unit can't serve this check: {what}"));
    }
    read.is_some()
}

/// Did the last check by units end with an error that isn't one of the program's own bodies'
/// ([`note_late_errors`])?
static LATE_ERRORS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A check by units gave `out` and `diags`. An error found after the bodies' check rests on what the
/// unit and the program make together, so the driver has it confirmed by a whole-program check
/// ([`take_late_errors`]); one of the program's bodies ([`crate::Checked::Refused`]) stands.
pub(crate) fn note_late_errors(out: Option<&crate::Checked>, diags: &[velt_common::Diagnostic]) {
    use crate::Checked;
    let checks_again = matches!(out, Some(Checked::Demand(_) | Checked::Again));
    let of_bodies = matches!(out, Some(Checked::Refused));
    let late = !checks_again && !of_bodies && diags.iter().any(|d| d.is_error());
    LATE_ERRORS.store(late, std::sync::atomic::Ordering::SeqCst);
}

/// Did the last check by units end with an error found after the program's bodies were checked?
/// Clears the answer.
pub fn take_late_errors() -> bool {
    LATE_ERRORS.swap(false, std::sync::atomic::Ordering::SeqCst)
}

/// A fault to plant in a debug compiler, which then goes on as a released one does
/// (`veltc/tests/units_net.rs`): `VELT_UNITS_LATE_ERROR` gives every check by units an error no whole
/// check has.
pub fn late_error_planted() -> bool {
    cfg!(debug_assertions) && std::env::var_os("VELT_UNITS_LATE_ERROR").is_some_and(|v| v != "stop")
}

/// [`late_error_planted`]'s error; with `stop`, a debug compiler stops at it, as at a true one.
pub(crate) fn plant_late_error(cx: &mut Ctx) {
    let asked = || std::env::var_os("VELT_UNITS_LATE_ERROR").is_some();
    if cfg!(debug_assertions) && cx.units_stage == Stage::App && asked() {
        let at = velt_common::Span::DUMMY;
        cx.error(velt_common::Diagnostic::error("a planted late error", at));
    }
}

/// The paths of std's modules kept with std's unit on disk for the key of std's sources
/// `std_key` (`CheckOptions::std_key`, with `VELT_UNITS_DISK`): the modules a check with stubs
/// (`CheckOptions::std_stubs`) has of std, loaded or as stubs. `None` when none are kept, and
/// the check loads all of std.
pub fn units_std_modules(std_key: u64) -> Option<Vec<String>> {
    let path = std_facts::path_for(std_key)?;
    let mut modules: Vec<String> = std_facts::read(&path)?.modules.into_iter().collect();
    modules.sort();
    Some(modules)
}

/// Is std's unit kept on disk (`VELT_UNITS_DISK`, or a toolchain's directory `shipped`) for any key
/// of std's sources? `false` tells a
/// check by units, before it loads the program, that no unit can serve it (a cold check), so it
/// can be a whole-program check from the start.
pub fn units_kept_any(shipped: Option<&std::path::Path>) -> bool {
    std_facts::any_kept(shipped)
}

/// The modules of a check by units in the order its contexts hold them (`VELT_UNITS=2`): std's
/// first, which std's unit is checked over alone, then the app's, added to a copy of std's frozen
/// unit. A module of generated code is the app's (`generating::install` adds none to std's
/// unit), also one generated for a std module's declarations (`<generated>/std/…`, which the
/// driver hands in when an earlier build made it): which ones a check gets, and what is in them,
/// depends on the program and on what was built before. A unit over std's own modules alone
/// depends on neither, so a later step can keep it for another program.
pub(crate) struct Order {
    std: Vec<usize>,
    app: Vec<usize>,
    root: usize,
}

impl Order {
    /// The order of `modules` (a load's, the root at `root`). std's modules are put in the order
    /// of their paths, not the load's: the load meets them in the order the program's imports
    /// (and what std's own code pulls in for them, `JSON.parse<T>`'s modules) lead to, and std's
    /// unit numbers its definitions and types in its modules' order, so std's unit on disk
    /// (`disk`) would depend on the program that saved it (#3907).
    pub(crate) fn of(modules: &[crate::SourceModule], root: usize) -> Order {
        let first = at::first_unit(modules);
        let (mut std, app): (Vec<usize>, Vec<usize>) = (0..modules.len()).partition(|&m| first[m]);
        std.sort_by(|&a, &b| {
            let key = |m: usize| (!modules[m].is_std, &modules[m].path);
            key(a).cmp(&key(b))
        });
        Order { std, app, root }
    }

    /// TRIAL: std's modules first and the packages' as the program's.
    pub(crate) fn over_std(self, modules: &[crate::SourceModule]) -> Order {
        let (std, app): (Vec<usize>, Vec<usize>) =
            self.std.iter().partition(|&&m| modules[m].is_std);
        let root = app[0];
        Order { std, app, root }
    }

    /// Are packages of the program in the unit with std (`at::first_unit`)?
    pub(crate) fn has_packages(&self, modules: &[crate::SourceModule]) -> bool {
        self.std.iter().any(|&m| !modules[m].is_std)
    }

    /// std's modules, which std's unit is checked over.
    pub(crate) fn std_modules<'m>(
        &self,
        modules: &'m [crate::SourceModule],
    ) -> Vec<&'m crate::SourceModule> {
        self.std.iter().map(|&m| &modules[m]).collect()
    }

    /// Add the app's modules to `cx`, a copy of std's unit; the load's root becomes its root.
    pub(crate) fn add_app<'m>(&self, cx: &mut Ctx<'m>, modules: &'m [crate::SourceModule]) {
        let base = cx.modules.len();
        cx.app_modules = base;
        for &m in &self.app {
            let module = &modules[m];
            cx.modules.push(module);
            cx.scopes.push(crate::ctx::ModuleScope {
                is_std: module.is_std,
                is_library: module.is_std || module.is_dependency(),
                ..Default::default()
            });
            cx.lazy.add_module();
        }
        // Resolved over this load's modules; a std module's specifiers this load did not resolve
        // (a stub has no imports of its own, `units::disk`) keep the targets std's unit had.
        let std_targets = std::mem::take(&mut cx.import_targets);
        cx.import_targets = crate::collect::exports::import_targets(&cx.modules);
        for (m, t) in std_targets.into_iter().enumerate().take(base) {
            for (spec, target) in t {
                cx.import_targets[m].entry(spec).or_insert(target);
            }
        }
        if let Some(k) = self.app.iter().position(|&m| m == self.root) {
            cx.root = base + k;
        }
    }

    /// With std's modules in the order std's unit has them: `at[k]` is where (among this
    /// order's std modules) the unit's module `k` is (`disk::load`).
    pub(crate) fn reorder_std(self, at: &[usize]) -> Order {
        let std = at.iter().map(|&k| self.std[k]).collect();
        Order { std, ..self }
    }

    /// Where the load's module `m` is in std's unit (`None`: an app module).
    pub(crate) fn in_std(&self, m: usize) -> Option<usize> {
        self.std.iter().position(|&s| s == m)
    }

    /// Where the load's module `m` is once the app's modules were added at `base`.
    pub(crate) fn in_app(&self, m: usize, base: usize) -> Option<usize> {
        self.in_std(m)
            .or_else(|| self.app.iter().position(|&a| a == m).map(|k| base + k))
    }

    /// Where the app's modules start in `cx` (after std's and the generated ones).
    pub(crate) fn app_base(&self, cx: &Ctx) -> usize {
        cx.modules.len() - self.app.len()
    }
}

/// Put the facts the source rewrites found per module (by the load's module indices) in `cx`'s
/// order: the load's module `m` is `at(m)`, and one `at` drops is not in `cx`.
pub(crate) fn remap_module_facts(cx: &mut Ctx, at: &dyn Fn(usize) -> Option<usize>) {
    cx.recovered = std::mem::take(&mut cx.recovered)
        .into_iter()
        .filter_map(|(m, w)| Some((at(m)?, w)))
        .collect();
    let old = std::mem::take(&mut cx.ns_private);
    let mut ns = vec![Default::default(); cx.modules.len()];
    for (m, p) in old.into_iter().enumerate() {
        if let Some(slot) = at(m).and_then(|i| ns.get_mut(i)) {
            *slot = p;
        }
    }
    cx.ns_private = ns;
    for ms in cx.global_namespaces.values_mut() {
        *ms = ms.iter().filter_map(|&m| at(m)).collect();
    }
    cx.global_props.remap(at);
    cx.objects.brands.remap(at);
}
