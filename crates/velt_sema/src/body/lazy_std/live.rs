//! The live set, what checks a std body, and the hooks its constructs demand (#2161 step 2;
//! velt_common `hook_demand.rs`). Lowering builds what `main` reaches, the definitions it looks up
//! by name, and the glue of the types in that code; it may call a hook from any of it, std's code
//! included. *Live* code is a superset of the functions it builds: the program's own definitions,
//! the std definitions lowering looks up by name ([`super::Mode::named`]), the hooks demanded so
//! far, and, closed over, every definition live code names (a call, a function value, a closure,
//! a constant), the methods lowering builds for each class or struct a live type mentions (with its
//! base classes, subclasses and fields' types: a class value's glue dispatches over every class
//! that extends it, constructed or not, `velt_vir` `any_subclass_dispatch`, `json_descendants`):
//! its table, constructor, accessors and the methods glue calls by name or key, and every method
//! once the program reads a member of an `any` ([`class_methods`]; a method with a plain name is
//! otherwise live where live code names it), and the
//! interface implementations of the live types, and every module slot, whose initializer lowering
//! runs whether or not code reads it. A type argument of a checked call is a live type:
//! monomorphization builds the methods the callee calls on it. Three more rules are about what
//! lowering makes that no code in the program names: a generator function's value is a `Generator`
//! or `AsyncGenerator`, whatever its written result says; a call of an async host function is
//! awaited through a `HostSettled`; an `any` may become an `ArrayView` and may hold an `Error`
//! ([`dynamic::dynamic_classes`]); and what sema makes once the bodies are checked (the implementations
//! of interfaces through `any`, the conversions of its functions, the adapters of `toString`
//! and `toJSON`) is added by [`finish`].
//!
//! [`step`] checks each deferred definition as it enters the set, then walks its code once: being
//! live is what gets a std body checked, so a gap in these rules leaves a stub that lowering
//! refuses to build (`hir::Program::unchecked`). A definition that is checked but not live (one
//! a checked call asked for, or in a module checked whole) adds nothing here. A debug compiler
//! (the one the goldens run), or `VELT_LIVE_CHECK=1`, also gives the set to lowering
//! (`hir::Program::live`), which asserts that each function it builds, and each constant or module
//! slot it reads, is in it (`Cx::assert_live`): what is checked and built but not live could have
//! a construct no hook was demanded for. One thing a release compiler doesn't walk: the forwarders
//! [`live_defs`] names.
//!
//! The constructs of `hook_demand::Construct` are evaluated on live code with the operand's
//! type. A construct present demands the integer hooks, all of them
//! ([`constructs::demanded_for`]), and they are live.

mod codec;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::std_hooks::{hook_index, Construct, ConstructSet, HookSet, HOOKS};

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{DefId, TyId, TyKind};

/// The `stdUsed` name of "the program can hold a bigint as `any`": the `any` table of velt/math's
/// `BigInt` is built, which every way a bigint gets into an `any` does. Lowering notes it (velt_vir
/// `bigint_eq.rs`). Without it, the `any` operators carry nothing for bigints
/// (std/lang/hooks/any_ops.velt, #4233).
pub const ANY_BIGINT: &str = "anyBigint";
pub use collections::ANY_COLLECTIONS;

/// The live set of one check.
#[derive(Clone, Default)]
pub(crate) struct Live {
    /// Give the set to lowering to check against it (`hir::Program::live`).
    check: bool,
    /// The definitions below this one are seeded ([`seed`]; generated code is added later).
    seeded: usize,
    /// The live definitions.
    pub(super) live: FxHashSet<DefId>,
    /// Live definitions still to walk (some not checked yet).
    todo: Vec<DefId>,
    /// The types met in live code.
    types: FxHashSet<TyId>,
    /// The classes and structs met in live code.
    adts: FxHashSet<DefId>,
    /// Per class or struct: all its methods and constructors (made when first needed).
    methods: Option<FxHashMap<DefId, Vec<DefId>>>,
    /// Every method of a live class is live, not only those live with it ([`class_methods`]:
    /// a member of an `any` is read).
    all_methods: bool,
    /// The methods of the implementations (`Ctx::impls`), as of `impl_methods_of` of them.
    impl_methods: FxHashSet<DefId>,
    impl_methods_of: usize,
    /// The implementations, `all_methods` and `texts_generic` when
    /// [`class_methods::open_methods`] last ran.
    methods_opened: Option<(usize, bool, bool)>,
    /// The operand types of the text conversions in live code ([`class_methods::note_texts`]).
    text_types: FxHashSet<TyId>,
    /// One of them holds a type parameter: every class's `toString()` is live.
    texts_generic: bool,
    /// The implementations (`cx.impls` indexes) whose methods are live.
    impls: FxHashSet<usize>,
    /// The kinds of the live types an implementation or a gated root may be for ([`kind_bit`]).
    kinds: u32,
    /// The interfaces of the interface values in live code.
    ifaces: FxHashSet<DefId>,
    /// The functions lowering looks up by name that take a value only live code can give
    /// ([`gate`]), with what they take: live once live code has one.
    gated: Vec<(DefId, Vec<Gate>)>,
    /// Live code has an `Atomic` whose word may hold a reference ([`Gate::RefAtomic`]).
    ref_atomic: bool,
    /// The live classes, interfaces and kinds, and `ref_atomic`, when [`open`] last ran.
    opened: Option<(usize, usize, u32, bool)>,
    /// The hooks that wait for what the program does ([`super::RECORD_HOOKS`], the float hooks):
    /// live, but checked only when [`super::reach`] finds they are needed. Lowering does without
    /// them until then.
    waiting: FxHashSet<DefId>,
    /// The operands of the text conversions in the program's own code and in the field defaults
    /// of live classes, since [`step`] last gave them.
    texts: Vec<TyId>,
    /// [`dynamic::dynamic_classes`] ran.
    dynamic_classes: bool,
    /// [`finish`] began: no std module can be added any more (`Ctx::demand_std`).
    pub(crate) finishing: bool,
    /// The constructs met in live code.
    pub(super) present: ConstructSet,
    /// The object types (or type parameters) the program's own code converts an `any` to, and
    /// the keys live code writes through one (`crate::extra_keys::construct`).
    pub(super) extra_targets: Vec<TyId>,
    pub(super) any_written: Vec<Option<String>>,
    /// Live code makes a proxy: every conversion of an object to an object type is a view then.
    pub(super) makes_proxies: bool,
    /// Definitions live from the start ([`assume`]), until they are declared.
    assumed: Vec<(DefId, String)>,
    /// What [`finish`] found too late, for the next round ([`too_late`]).
    pub(super) late: Assumed,
    /// The constructs whose hooks are demanded so far ([`demand_hooks`]).
    demanded: ConstructSet,
    /// Per type: may its text or format print an integer ([`may_print_int`])?
    int_text: FxHashMap<TyId, bool>,
    /// Live code prints a float: `console.log`'s float writer is needed (`number_text.rs`).
    pub(super) prints_float: bool,
    /// Live code prints a value that may hold containers at the top level: `console.log`'s line
    /// breaking is needed ([`super::live_constructs::demand_gated`]).
    pub(super) prints_containers: bool,
    /// Live code runs on the executor ([`Walk::tasks`]): its hooks are needed (#2649 P3(a)).
    pub(super) tasks: bool,
    /// The program has module state (a live stored global): on a native target lowering calls
    /// module_blocks.velt's hooks for it ([`super::module_hooks`], #2196 9c).
    pub(super) module_state: bool,
    /// The program's own live code holds a promise (a type its code uses holds one: a local, a
    /// class it makes, an object literal), or an earlier round found that too late
    /// ([`Live::has_promises`]).
    pub(super) promises: bool,
    /// A round before reached a [`Walk::host_text`] function too late (`Assumed::host_text`).
    pub(super) host_text: bool,
    /// A check by units walked this set
    /// ([`walk_units_program`]): the hooks are those its constructs demand.
    pub(super) units: bool,
    /// The names of the `noteStdUse(name)` calls in live code: std's `if (stdUsed(name) …)`
    /// blocks are walked from then on ([`walk::std_guard`]).
    std_noted: FxHashSet<String>,
    /// Live definitions with such a block whose name isn't noted yet, walked again once it is.
    std_guarded: Vec<(String, DefId)>,
    /// Live code may hold an overload set as an `any`, and the definitions walked without the
    /// functions of the sets they make ([`sets`]).
    sets_held: bool,
    /// Generic code puts a value of a type parameter into an `any`, and a type argument has a
    /// set in it ([`sets::note_held`]).
    sets_generic: (bool, bool),
    sets_left: Vec<DefId>,
    /// With [`Live::units`], the modules lazy std would have loaded so far
    /// ([`walk_units_program`]; empty: every module). A std unit has every module's extensions
    /// and implementations, lazy std only those of the modules it loaded: the others' methods
    /// aren't live ([`loaded_for`]).
    units_loaded: Vec<bool>,
}

impl Live {
    /// `VELT_LIVE_CHECK`, `1` or `0`, says whether to give the set to lowering to check against;
    /// a debug compiler does.
    pub(super) fn new() -> Live {
        let check = match std::env::var_os("VELT_LIVE_CHECK") {
            Some(v) => v != "0",
            None => cfg!(debug_assertions),
        };
        Live {
            check,
            ..Live::default()
        }
    }
}

/// A value a function takes ([`gate`]): of a class or struct, an interface, or a kind of type
/// ([`kind_bit`]).
#[derive(Clone, Copy)]
enum Gate {
    Adt(DefId),
    Iface(DefId),
    Kind(u32),
    /// An `Atomic` whose word may hold a reference (`shared<T>`, `shared<T> | null`, `string`, or
    /// a type parameter): lowering calls `velt/sync/epoch` only for those
    /// ([`roots::ref_atomic`]). An `Atomic` of a number or a `bool` needs none of it.
    RefAtomic,
}

/// What walking live code found.
#[derive(Default)]
struct Walk {
    /// A function of the program's own holds a promise ([`Live::promises`]).
    promises: bool,
    refs: Vec<DefId>,
    types: Vec<TyId>,
    /// Operands converted to text (`ToString`, `TemplateToString`).
    texts: Vec<TyId>,
    /// The types its explicit conversions of an `any` give (`AnyTo`).
    conversions: Vec<TyId>,
    /// The `(value, interface)` types of its conversions to an interface value (`ToDyn`).
    into_any: Vec<(TyId, TyId)>,
    /// The keys it writes through `any`, `None` for one computed at run time.
    any_written: Vec<Option<String>>,
    /// Values formatted as `console.log` prints them.
    formats: Vec<TyId>,
    /// `console.log` or `console.error` of a float.
    prints_float: bool,
    /// A print whose literal format string has a `%o` (`Construct::FormatHidden`).
    hidden: bool,
    /// The types of the values printed at the top level, each with whether it is written as
    /// text (`String(x)`, a template's part) and not inspected (`console.log`, `util.inspect`):
    /// one that may hold containers needs the line breaking's hooks
    /// ([`super::live_constructs::may_hold_containers`]).
    prints: Vec<(TyId, bool)>,
    /// The types thrown, which are printed when not caught. Only the program's count: std
    /// throws its error classes in nearly every program.
    thrown: Vec<TyId>,
    /// The interfaces whose methods it calls on a type parameter's value.
    ifaces: Vec<DefId>,
    /// The kinds ([`kind_bit`]) of its scalar types, which are not recorded as types.
    kinds: u32,
    /// Generator functions, and async ones: their values are `Generator`s and `AsyncGenerator`s
    /// whatever their written result says.
    generators: [bool; 2],
    /// An async host function: lowering awaits its call's `HostSettled` (`velt_vir` `host.rs`).
    async_host: bool,
    /// A host function a string or a `u8[]` crosses: the JS glue converts it (std/host/rt.velt).
    host_text: bool,
    /// A call of `catchUnwind` ([`Construct::CatchUnwind`]), `**` on floats (`PowFloat`) or on
    /// integers (`PowInt`), a clock (`Clock`), a weak collection's intrinsic (`Weak`).
    constructs: ConstructSet,
    /// Code that runs on the executor: an async function or closure, or one of the externs the
    /// executor in Velt serves ([`super::sched_hooks`]).
    tasks: bool,
    /// A slot of the module state: a stored global ([`super::module_hooks`]).
    module_state: bool,
    /// Calls of `hookCall`'s stubs not bound yet, `(caller, stub)` (`hook_stubs.rs`).
    stub_calls: Vec<(DefId, DefId)>,
    /// The names of its `noteStdUse(name)` calls.
    std_noted: Vec<String>,
    /// Its definitions with an `if (stdUsed(name) …)` block it left out, not noted when walked.
    std_guarded: Vec<(String, DefId)>,
    /// The type arguments it gives ([`sets`]).
    targs: Vec<TyId>,
    /// Its definitions making an overload set, whose function it left out ([`sets`]).
    sets_left: Vec<DefId>,
    /// It reads the function of a set.
    set_read: bool,
    /// The last type added to `types` (a body repeats the same type many times in a row).
    last_type: Option<TyId>,
}

impl Walk {
    /// Where one definition's types and conversions start in this walk.
    fn start(&mut self) -> (usize, usize, usize, usize) {
        self.last_type = None;
        let lens = (self.types.len(), self.conversions.len());
        (lens.0, lens.1, self.into_any.len(), self.texts.len())
    }
}

/// The hooks lowering may call (`hir::Program::hooks_demanded`): those the constructs of live
/// code demand; when nothing is deferred (laziness off), every hook but std's panic path, which
/// only a live `catchUnwind` asks for and laziness off doesn't look for (its programs then panic
/// through the runtime, as every program did before; the VIR stays the same either way). A check
/// by units has all of std checked too, and demands what the constructs of the code lazy std
/// would have checked demand (`units_live_set`), as lazy std does: the panic path when that code
/// calls `catchUnwind` (#3948), and no float, `any` or clock hooks for a program without such
/// code, which a build by units would otherwise lower and start.
pub(crate) fn demanded(cx: &mut Ctx) -> HookSet {
    #[cfg(test)]
    tests::note_demanded(cx);
    units_walk::print_constructs(cx);
    match cx.lazy.modules.is_empty() && !cx.lazy.live.units {
        true if cx.units => {
            units_walk::units_live_set(cx);
            HookSet::demanded_by(demanded_for(cx.lazy.units_live_constructs))
        }
        true => {
            let mut all = HookSet::default();
            let catch_only = |h: &velt_common::std_hooks::Hook| {
                h.constructs == [Construct::CatchUnwind].as_slice()
            };
            for (i, _) in HOOKS.iter().enumerate().filter(|(_, h)| !catch_only(h)) {
                all.insert(i);
            }
            all
        }
        false => HookSet::demanded_by(demanded_for(cx.lazy.live.present)),
    }
}

/// Start this check with what an earlier round learned too late ([`too_late`]).
pub(crate) fn assume(cx: &mut Ctx, assumed: &Assumed) {
    cx.lazy.live.present = assumed.constructs;
    cx.lazy.live.assumed = assumed.defs.clone();
    cx.lazy.record_conversion = assumed.record_conversion;
    cx.lazy.live.tasks = assumed.tasks;
    cx.lazy.live.module_state = assumed.module_state;
    cx.lazy.live.promises = assumed.promises;
    cx.lazy.live.host_text = assumed.host_text;
    cx.lazy.stubs.demand_at_check(&assumed.hooks);
}

/// The live definitions for lowering to check against (`hir::Program::live`), when it does, with
/// the definitions made since [`finish`]: the forwarders of an interface converted to another
/// (`Ctx::upcast_tables`), made once ownership is settled, so that a hook can no longer be
/// checked. Each reads a field or a getter and calls what it holds, so they demand nothing; this
/// asserts it. A release compiler doesn't walk them.
pub(crate) fn live_defs(cx: &mut Ctx, unchecked: &FxHashSet<DefId>) -> Option<FxHashSet<DefId>> {
    // A build by units: std's definitions the units walk finds (`units_live_set`), and every
    // definition of the app's stage, so lowering checks it builds no std code that walk missed.
    let asked = std::env::var_os("VELT_LIVE_CHECK").is_some_and(|v| v != "0");
    if cx.units && cx.units_stage == crate::units::Stage::App && asked {
        let mut live = units_walk::units_live_set(cx);
        live.extend((cx.unit_base..cx.info.len() as u32).map(DefId));
        return Some(live.difference(unchecked).copied().collect());
    }
    if !cx.lazy.live.check || cx.lazy.modules.is_empty() {
        return None;
    }
    // A stub has a signature and no code. Not walked, and not live.
    let live = &mut cx.lazy.live;
    live.todo.retain(|d| !unchecked.contains(d));
    live.live.extend(unchecked);
    live.opened = None;
    walk_set(cx);
    let (before, now) = (cx.lazy.live.demanded, cx.lazy.live.present);
    if let Some(h) = newly_demanded(before, now).next() {
        panic!(
            "ICE: a definition made after ownership demands the hook `{}`",
            h.name
        );
    }
    Some(cx.lazy.live.live.difference(unchecked).copied().collect())
}

/// Work out what is live since the last step, checking what enters the set, and demand and check
/// the hooks its constructs need, and what they reach. Gives the operands of the text conversions
/// that count for the float hooks ([`constructs::note_program_code`]).
pub(super) fn step(cx: &mut Ctx) -> Vec<TyId> {
    loop {
        walk_set(cx);
        constructs::note_extra_keys(cx);
        if !(demand_hooks(cx) | constructs::demand_gated(cx) | super::literal_method::demand(cx)) {
            return std::mem::take(&mut cx.lazy.live.texts);
        }
    }
}

/// The hooks that the constructs `now` demand and those of `before` don't.
fn newly_demanded(
    before: ConstructSet,
    now: ConstructSet,
) -> impl Iterator<Item = &'static velt_common::std_hooks::Hook> {
    let demanded = |set| HookSet::demanded_by(demanded_for(set));
    let (old, new) = (demanded(before), demanded(now));
    let new_hook = move |&(i, _): &(usize, _)| new.contains(i) && !old.contains(i);
    HOOKS.iter().enumerate().filter(new_hook).map(|(_, h)| h)
}

/// Mark the hooks newly demanded by the constructs met: whether any was. Once the passes have
/// run they are left to the next round ([`too_late`]).
fn demand_hooks(cx: &mut Ctx) -> bool {
    let now = cx.lazy.live.present;
    let before = std::mem::replace(&mut cx.lazy.live.demanded, now);
    #[cfg(test)]
    if before == 0 && now != 0 {
        tests::note_first_demand(now);
    }
    if cx.lazy.live.finishing {
        if newly_demanded(before, now).next().is_some() {
            cx.lazy.live.late.constructs |= now;
        }
        return false;
    }
    let mut marked = false;
    for h in newly_demanded(before, now).filter(|h| !constructs::gated(h.name)) {
        if super::hook_stubs::declared_lowered(cx, h) {
            continue;
        }
        cx.demand_std(&h.module());
        if let Some(crate::ctx::Item::Def(d)) = cx.std_def(&h.qualified()) {
            marked = true;
            mark(cx, d);
        }
    }
    marked
}

/// Check and walk what is live until nothing new is.
fn walk_set(cx: &mut Ctx) {
    let mut pending = vec![];
    // The types of the program's own code found to hold no promise.
    let mut no_promise = FxHashSet::default();
    loop {
        let todo = std::mem::take(&mut cx.lazy.live.todo);
        if todo.is_empty() {
            // The roots, and what the live types, interfaces and kinds open.
            if cx.lazy.live.seeded < cx.info.len() {
                seed(cx);
            }
            dynamic::bigint_root(cx);
            collections::collections_root(cx);
            assumed_live(cx);
            open(cx);
            super::hook_stubs::check_loaded_declared(cx);
            if cx.lazy.live.todo.is_empty() {
                break;
            }
            continue;
        }
        let mut w = Walk::default();
        for d in todo {
            if !cx.lazy.live.waiting.contains(&d) {
                super::check_found(cx, d);
            }
            let start = w.start();
            let (thrown, refs) = (w.thrown.len(), w.refs.len());
            let (formats, targs, prints) = (w.formats.len(), w.targs.len(), w.prints.len());
            if !walk_def(cx, d, &mut w) {
                pending.push(d);
                continue;
            }
            crate::std_known::leave_out(cx, d, &mut w.refs, refs);
            roots::forget_own_atomic(cx, d, &mut w.types, start.0);
            super::hook_stubs::demand_hook_calls(cx, d);
            note_dynamic(cx, d, &mut w, start.2);
            let program = program_code(cx, d);
            let boxed = sets::boxed(cx, &w, (start.2, prints));
            sets::note_held(
                cx,
                (&w.formats[formats..], &boxed),
                &w.targs[targs..],
                program,
            );
            if program {
                w.promises = w.promises
                    || cx.lazy.live.promises
                    || super::share_off::holds_promise(cx, &w.types[start.0..], &mut no_promise);
                constructs::note_program_code(cx, &w, start);
                super::demand_record_module(cx);
                let thrown = w.thrown[thrown..].to_vec();
                constructs::note_prints(cx, thrown.into_iter().map(|t| (t, false)));
            }
        }
        evaluate(cx, &w);
        add_walk(cx, w);
    }
    // Not checked: a hook waiting, or a definition with no code yet. Walked once it has.
    cx.lazy.live.todo.extend(pending);
}

/// Record the `noteStdUse` names a walk found, and the definitions whose `if (stdUsed(name) …)`
/// blocks it left out: such a definition is walked again, whole, once live code notes its name
/// (lowering compiles the block only then, `velt_vir` `std_used`; what lowering notes is in code
/// it builds, which is live, so it never compiles a block this left out).
fn note_std_uses(cx: &mut Ctx, noted: Vec<String>, guarded: Vec<(String, DefId)>) {
    let live = &mut cx.lazy.live;
    let mut new = false;
    for n in noted {
        new |= live.std_noted.insert(n);
    }
    live.std_guarded.extend(guarded);
    if new
        || live
            .std_guarded
            .iter()
            .any(|(n, _)| live.std_noted.contains(n))
    {
        let (now, still): (Vec<_>, Vec<_>) = std::mem::take(&mut live.std_guarded)
            .into_iter()
            .partition(|(n, _)| live.std_noted.contains(n));
        live.std_guarded = still;
        live.todo.extend(now.into_iter().map(|(_, d)| d));
    }
}

/// The definitions [`assume`]d that exist by now live: a class with its methods. Each is found by
/// its name where its `DefId` holds something else (`Assumed::defs`).
fn assumed_live(cx: &mut Ctx) {
    for (d, name) in std::mem::take(&mut cx.lazy.live.assumed) {
        let here = |c: &Ctx, d: DefId| constructs::def_name(c, d).as_deref() == Some(&name);
        let found = Some(d).filter(|d| (d.0 as usize) < cx.info.len() && here(cx, *d));
        let found = found.or_else(|| {
            let all = 0..cx.info.len() as u32;
            all.map(DefId).find(|&d| here(cx, d))
        });
        match found {
            Some(d) if cx.adt(d).is_some() => live_classes(cx, Some(d)),
            Some(d) => _ = mark(cx, d),
            None => cx.lazy.live.assumed.push((d, name)),
        }
    }
}

/// Notes what `d`, walked into `w` (its values held as `any` from `into_any` on), writes through
/// `any`, and whether it makes a proxy: as lowering counts them (velt_vir `note_proxy_new`), those
/// `Proxy`'s own module makes don't count.
fn note_dynamic(cx: &mut Ctx, d: DefId, w: &mut Walk, into_any: usize) {
    let mut written = std::mem::take(&mut w.any_written);
    if !program_code(cx, d) {
        crate::any_iface_sites::KeySources::std_writes(&mut written);
    }
    for k in written {
        if !cx.lazy.live.any_written.contains(&k) {
            cx.lazy.live.any_written.push(k);
        }
    }
    if cx.lazy.live.makes_proxies {
        return;
    }
    let Some(proxy) = cx.prelude_adt("Proxy") else {
        return;
    };
    let held = w.into_any[into_any..].iter();
    let makes = held
        .clone()
        .any(|(t, _)| matches!(cx.ty.kind(*t), TyKind::Adt(a, _) if *a == proxy));
    cx.lazy.live.makes_proxies = makes
        && !def_name(cx, d).is_some_and(|n| n.starts_with(velt_common::std_module!(lang_proxy)));
}

/// Is `d` the code of a non-std module?
fn program_code(cx: &Ctx, d: DefId) -> bool {
    match &cx.info[d.0 as usize] {
        DefInfo::Fn(f) => !cx.modules[f.module].is_std,
        DefInfo::Global(g) => !cx.modules[g.module].is_std,
        _ => false,
    }
}

/// What `w` found is live.
fn add_walk(cx: &mut Ctx, w: Walk) {
    cx.lazy.dyn_held.extend(w.into_any.iter().map(|&(t, _)| t));
    for &t in &w.conversions {
        if !cx.lazy.record_conversion {
            let holds = super::holds_string_record(cx, t, &mut FxHashSet::default());
            cx.lazy.record_conversion = holds;
        }
    }
    cx.lazy.live.kinds |= w.kinds;
    cx.lazy.live.tasks |= w.tasks;
    cx.lazy.live.promises |= w.promises;
    cx.lazy.live.module_state |= w.module_state;
    cx.lazy.live.ifaces.extend(w.ifaces);
    note_std_uses(cx, w.std_noted, w.std_guarded);
    sets::note_left(cx, w.sets_left, w.set_read);
    class_methods::note_texts(cx, &w.texts);
    let bound = match w.stub_calls.is_empty() {
        true => FxHashMap::default(),
        false => super::hook_stubs::bind(cx, &w.stub_calls),
    };
    // `%o`: a literal format string's, or std's formatting of a format string known when the
    // program runs (`consoleFormatLine`, whose `%o` inspects at `%o`'s depth).
    let hidden = Construct::FormatHidden.bit();
    if cx.lazy.live.present & hidden == 0 {
        let line = hook_class(cx, hook_index::console_format_line);
        if w.hidden || (line.is_some() && w.refs.iter().any(|&d| Some(d) == line)) {
            cx.lazy.live.present |= hidden;
        }
    }
    for d in w.refs {
        mark(cx, bound.get(&d).copied().unwrap_or(d));
    }
    let mut types = w.types;
    types.extend(w.formats.iter().chain(&w.texts));
    live_types(cx, types);
    let generators = [cx.generator_class(), cx.async_generator_class()];
    for (_, d) in (w.generators.iter().zip(generators)).filter(|(g, _)| **g) {
        live_classes(cx, d);
    }
    cx.lazy.live.present |= w.constructs;
    // A `with` in a build for the `velt dev` JIT counts its `Mutex` too (`Construct::MutexHeld`).
    if cx.lazy.jit && w.constructs & Construct::Mutex.bit() != 0 {
        cx.lazy.live.present |= Construct::MutexHeld.bit();
    }
    // `get message()` on a class extending `Error`: the `any` glue's `errorMessage`.
    if crate::error_message::on(cx) {
        cx.lazy.live.present |= Construct::ErrorMessage.bit();
    }
    // A property added to an object through `object` or `any` (`body::expr::added_props`): the
    // `any` slots of object types read std's table of them.
    if cx.added_props {
        cx.lazy.live.present |= Construct::AddedProps.bit();
    }
    if w.async_host {
        let settled = hook_class(cx, hook_index::host_settled);
        live_classes(cx, settled);
    }
    // The glue's conversions of strings and byte arrays (std/host/rt.velt, `#host-rt`'s variant
    // on a JS host): module exports once their module is loaded; the next round loads one that
    // only what the passes after the check made reached.
    if (w.host_text || cx.lazy.live.host_text) && cx.wasm32 {
        let path = velt_common::std_module!(host_host_ref);
        if !cx.lazy.live.finishing {
            cx.demand_std(path);
        } else if crate::collect::exports::std_module(cx, path).is_none() {
            cx.lazy.live.late.host_text = true;
        }
    }
}

/// After the passes that make definitions once the bodies are checked (the implementations of
/// interfaces through `any`, the conversions of its functions, the adapters of `toString` and
/// `toJSON`), which lowering builds: their code is live. Those passes don't run again, and some
/// write what lowering reads, so what it reaches that wasn't checked yet isn't checked here: the
/// check runs again with it live from the start ([`too_late`]).
pub(crate) fn finish(cx: &mut Ctx) {
    if cx.lazy.modules.is_empty() {
        return;
    }
    cx.lazy.live.finishing = true;
    #[cfg(test)]
    tests::note_finish(cx);
    super::reach(cx);
}

/// The implementations and gated roots that the live classes, interfaces and kinds open, when
/// those changed since the last time.
fn open(cx: &mut Ctx) {
    if cx.lazy.live.kinds & DYNAMIC != 0 {
        dynamic::dynamic_classes(cx);
    }
    class_methods::open_methods(cx);
    let live = &cx.lazy.live;
    let now = (
        live.adts.len(),
        live.ifaces.len(),
        live.kinds,
        live.ref_atomic,
    );
    if live.opened == Some(now) {
        return;
    }
    cx.lazy.live.opened = Some(now);
    live_impls(cx);
    open_gates(cx);
}

/// The class `d`, when the program has it, as [`live_types`] records a type of it.
fn live_classes(cx: &mut Ctx, d: Option<DefId>) {
    if let Some(d) = d {
        live_types_of(cx, vec![], vec![d]);
    }
}

/// The gated roots one of whose values live code now has.
fn open_gates(cx: &mut Ctx) {
    let gated = std::mem::take(&mut cx.lazy.live.gated);
    let live = &cx.lazy.live;
    let open = |g: &Gate| match *g {
        Gate::Adt(d) => live.adts.contains(&d),
        Gate::Iface(d) => live.ifaces.contains(&d),
        Gate::Kind(bit) => live.kinds & bit != 0,
        Gate::RefAtomic => live.ref_atomic,
    };
    let (now, still): (Vec<_>, Vec<_>) = gated
        .into_iter()
        .partition(|(_, gates)| gates.iter().any(open));
    cx.lazy.live.gated = still;
    for (d, _) in now {
        mark(cx, d);
    }
}

/// Make `d` live: whether it wasn't.
pub(super) fn mark(cx: &mut Ctx, d: DefId) -> bool {
    let new = cx.lazy.live.live.insert(d);
    if new {
        cx.lazy.live.todo.push(d);
    }
    new
}

/// Record the types `todo` and their parts as live: their constructs, and the methods live with
/// each class or struct among them ([`class_methods`]; with its base classes, subclasses and
/// fields' types), and of the implementations for them.
fn live_types(cx: &mut Ctx, todo: Vec<TyId>) {
    live_types_of(cx, todo, vec![]);
}

/// [`live_types`], and the classes and structs `adts`.
fn live_types_of(cx: &mut Ctx, mut todo: Vec<TyId>, mut adts: Vec<DefId>) {
    loop {
        if let Some(t) = todo.pop() {
            if !cx.lazy.live.types.insert(t) {
                continue;
            }
            let kind = cx.ty.kind(t).clone();
            cx.lazy.live.kinds |= kind_bit(&kind);
            match kind {
                TyKind::Dyn(..) if cx.dynamic(t).is_some() => cx.lazy.live.kinds |= DYNAMIC,
                TyKind::Dyn(d, _) => _ = cx.lazy.live.ifaces.insert(d),
                _ => {}
            }
            let bit = match &kind {
                TyKind::Array(_) => Construct::IndexCheck.bit(),
                TyKind::Dyn(..) if cx.dynamic(t).is_some() => {
                    Construct::Dynamic.bit() | Construct::DynamicNumber.bit()
                }
                // The `format` slot of its table (`velt_vir` `glue/vtable.rs`). A class's is
                // left out of a program that formats nothing (`Cx::format_demanded`).
                TyKind::Dyn(..) => format_bit(cx, t),
                // A rejected promise not handled is reported with its error.
                TyKind::Promise(_, e) | TyKind::Result(_, e) => format_bit(cx, *e),
                // An `RwLock` live code holds, made there or not (a field, a parameter, a
                // generic's argument): its `write` lowers as a `Mutex`'s `with` does, and its
                // reads, writes and read mode call std's hooks (live_walk.rs).
                TyKind::Adt(d, _) if Some(*d) == cx.rwlock_ty() => Construct::RwLock.bit(),
                _ => 0,
            };
            cx.lazy.live.present |= bit;
            todo.extend(crate::types::contents(&kind));
            if let TyKind::Adt(d, args) = kind {
                if !cx.lazy.live.ref_atomic && roots::ref_atomic(cx, d, &args) {
                    cx.lazy.live.ref_atomic = true;
                }
                adts.push(d);
            }
            continue;
        }
        let Some(d) = adts.pop() else { break };
        if !cx.lazy.live.adts.insert(d) {
            continue;
        }
        if let Some(a) = cx.adt(d) {
            todo.extend(a.fields.iter().map(|f| f.ty));
            todo.extend(a.base);
            // A `weak` field's reads, writes and drop call the weak core's hooks (`weak_fields`).
            if a.fields.iter().any(|f| f.weak) {
                cx.lazy.live.present |= Construct::Weak.bit();
            }
            // The `Proxy` class: a typed proxy's view of an object (velt_vir `any_view.rs`).
            if constructs::def_name(cx, d).as_deref() == Some(constructs::PROXY_CLASS) {
                cx.lazy.live.present |= Construct::View.bit();
            }
        }
        adts.extend(cx.lazy.subclasses.get(&d).into_iter().flatten().copied());
        for m in class_methods::with_class(cx, d) {
            if loaded_for(cx, m, Some(d)) {
                mark(cx, m);
            }
        }
        defaults(cx, d);
    }
}

/// The module of function `f`.
fn fn_module(cx: &Ctx, f: DefId) -> Option<usize> {
    match cx.info.get(f.0 as usize) {
        Some(DefInfo::Fn(i)) => Some(i.module),
        _ => None,
    }
}

/// May method `m` of `owner` (a class or struct, if any) be live in a walk
/// of std's unit ([`Live::units_loaded`])? Lazy std has an extension's or implementation's
/// methods only once it loaded their module: `std/test/suite`'s `extend<T> T` gives every type a
/// `[SETTLE]` method, which a program that never imports `velt/test` hasn't. A class's own
/// methods are in its module, which is there with it.
pub(super) fn loaded_for(cx: &Ctx, m: DefId, owner: Option<DefId>) -> bool {
    let loaded = &cx.lazy.live.units_loaded;
    if loaded.is_empty() {
        return true;
    }
    let Some(module) = fn_module(cx, m) else {
        return true;
    };
    let owner_module = owner.and_then(|o| match cx.info.get(o.0 as usize) {
        Some(DefInfo::Adt(a)) => Some(a.module),
        _ => None,
    });
    owner_module == Some(module) || loaded.get(module).copied().unwrap_or(true)
}

/// The field defaults and redefined initializers of live class or struct `d` (its constructor
/// runs them). Whether std's or the program's, their text conversions count for the float hooks.
fn defaults(cx: &mut Ctx, d: DefId) {
    let mut w = Walk::default();
    let ty = &cx.ty;
    if let DefInfo::Adt(a) = &cx.info[d.0 as usize] {
        for e in a.fields.iter().filter_map(|f| f.default.as_ref()) {
            crate::visit_ref::exprs_in(e, &mut |e| walk_expr(ty, e, &mut w));
        }
        for e in a.redefined.iter().filter_map(|r| r.init.as_ref()) {
            crate::visit_ref::exprs_in(e, &mut |e| walk_expr(ty, e, &mut w));
        }
    }
    cx.lazy.live.texts.extend(&w.texts);
    let boxed = sets::boxed(cx, &w, (0, 0));
    sets::note_held(cx, (&w.formats, &boxed), &w.targs, true);
    evaluate(cx, &w);
    add_walk(cx, w);
}

#[path = "live_again.rs"]
mod again;
#[path = "live_collections.rs"]
mod collections;
#[path = "live_constructs.rs"]
mod constructs;
#[path = "live_dynamic.rs"]
mod dynamic;
#[path = "live_impls.rs"]
mod impls;
pub(crate) use again::reach_again;
pub(crate) use class_methods::by_owner as methods_by_owner;
#[path = "live_methods.rs"]
mod class_methods;
#[path = "live_roots.rs"]
mod roots;
pub(super) use constructs::def_name;
use constructs::{demanded_for, evaluate, format_bit, hook_class};
pub(crate) use constructs::{too_late, Assumed};
use impls::live_impls;
use roots::seed;
use roots::{kind_bit, DYNAMIC};
#[path = "live_sets.rs"]
mod sets;
#[path = "live_units.rs"]
mod units_walk;
#[path = "live_walk.rs"]
mod walk;
pub(crate) use units_walk::{
    forget_walk, prepare_walk, program_walk, std_then_program, units_live_set, walk_base,
    walk_throws, walks, UnitsWalked,
};
use walk::{walk_def, walk_expr};

#[cfg(test)]
#[path = "live_tests.rs"]
mod tests;
