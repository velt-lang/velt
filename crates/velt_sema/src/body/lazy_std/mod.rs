//! Standard-library code checked on demand (#1658, docs/internals/design/lazy-std.md). A program
//! loads far more std than it can run: the prelude alone imports `velt/lang/number/parse`,
//! `velt/encoding/json/reader` and `velt/time/*`. So the body of a std definition is *deferred*
//! ([`deferred`]): it is checked once it is *live* (`live.rs`: a superset of what lowering builds),
//! or once a checked call asks for its result (`body::returns::ret_of`). [`reach`] runs after the
//! bodies that aren't deferred, and works the live set out, checking what enters it. What it never
//! reaches stays unchecked: the program holds a stub for each (an empty body), listed in
//! `hir::Program::unchecked`, which lowering never builds (hir_encodings.md "Unchecked
//! definitions"), so a gap in the live set's rules is an ICE, not a changed program.
//!
//! Deferred: every function with a body and every module constant (not a module slot) of a std
//! module, unless a user module imports that module directly or uses it as its JSX runtime, or it
//! has top-level statements. Such a module is checked whole ([`Mode::whole`]): `velt check`
//! reports everything in what a program imports. A user module's code is always checked.
//!
//! Lowering calls some definitions by name, which no checked code refers to. The roots of the
//! live set say which ([`Mode::named`]): the free functions of the modules it looks into
//! ([`BY_NAME`]), and in the prelude ([`HELPERS`]) the compiler's helpers ([`is_helper`]). Two
//! kinds of hook lowering can do without stay unchecked until the program needs them:
//! [`RECORD_HOOKS`], for a conversion to a record ([`record_hooks_needed`]), and the float hooks,
//! for a text conversion in the program's own code or a float printed (`number_text.rs`). The
//! hooks whose table entry lists constructs (velt_common `hook_demand.rs`) are demanded by the
//! constructs of live code, and `hir::Program::hooks_demanded` tells lowering.
//!
//! A check that nothing lowers (`velt check`, `CheckOptions::check_only`, [`lowers`]) has none
//! of those roots. Nor does it make live the module slots lowering initializes, the methods that
//! are live with their type, or the hooks the constructs of live code demand. What the program's
//! own code calls is live as in a build, so its diagnostics are the same. A hello world checks
//! half the std definitions it would for a build.
//!
//! All of std is checked with laziness off (`VELT_CHECK_ALL_STD=1`), as `velt check --std` and
//! veltc's `all_of_std_checks_without_diagnostics` do. The editor's analysis checks everything.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::std_hooks::Construct;

use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo};
use crate::hir::{DefId, TyId, TyKind};

mod demanded;
mod hook_stubs;
mod list_conversions;
mod literal_method;
mod live;
mod live_set;
mod number_text;
mod panic_parts;
mod record_conversions;
mod sched_lists;
mod share_off;
mod string_core;
mod stubs;
mod tuple_conversions;
mod units_defs;

pub(crate) use record_conversions::record_args;
pub(crate) use record_conversions::{holds_string_record_once, may_view_record};
use sched_lists::{
    first_thread_hook, sched_job_hooks, LIBRARY_HOOKS, SCHED_CELL_HOOKS, SCHED_JOBS,
};
pub(crate) use sched_lists::{HOST_HOOKS, SCHED_HOOKS};

pub(crate) use hook_stubs::{declared as declared_hook, entries_linked, stub as hook_stub};
pub(crate) use stubs::{fn_stub, stub_unreached};

/// The hook (its index in `HOOKS`) whose stub is `d` ([`hook_stubs`]).
pub(crate) fn stub_hook(cx: &Ctx, d: DefId) -> Option<usize> {
    cx.lazy.stubs.hook_of(d)
}

pub(crate) use live::roots::{finish_kept, named_by_module};
pub(crate) use live::{
    all_noted, enter_unnoted, in_unnoted, leave_unnoted, left_unchecked, mark_hooks, never_made,
    never_runs_in, note_facts, note_new_facts, program_notes, used_before, walk_again,
    OWN_JSON_MODULE,
};
pub use live::{ANY_BIGINT, ANY_COLLECTIONS, FN_METHODS, OWN_TO_JSON};
pub(crate) use units_defs::{
    defs_of, defs_of_modules, exists, module_exists, unasked_tag_text, units_stubs,
    units_unreached_hooks, walked,
};

pub(crate) use live::extra_keys::keeps_keys;
pub(crate) use live::kept::{kept_check, walks as std_walks};
pub(crate) use live::Walk;
pub(crate) use live::{
    ask_hook, assume, bodies_taken, demanded as hooks_demanded, finish as finish_live,
    first_loaded, forget_walk, has_keyed_types, hold_bodies, leave_out_code, live_defs,
    live_keepers, mark_live, methods_by_owner, no_any_live, note_replaced, own_keepers,
    prepare_walk, program_walk, put_bodies_back, reach_again, std_then_program, takes_dynamic,
    too_late, types_erased, units_live_set, walk_base, walk_bodies_again, walk_check, walk_throws,
    walks, Assumed, UnitsWalk,
};

/// Is `d` live (for the passes after [`finish_live`])? Lowering builds only live definitions (a
/// debug compiler asserts it, `hir::Program::live`), so code that isn't live never runs.
/// Everything is live when std isn't checked lazily. The local-async check leaves std bodies that
/// aren't live out of its graph, so a gap in the live rules, a debug compiler's ICE, is a check
/// that misses a closure in a release compiler (`VELT_LIVE_CHECK=1` asserts there too).
pub(crate) fn is_live(cx: &Ctx, d: DefId) -> bool {
    cx.lazy.modules.is_empty() || cx.lazy.live.live.contains(&d)
}

/// Does lowering build the checked program? Not in `velt check` (`CheckOptions::check_only`).
/// Then the live set has none of what lowering alone calls or builds. That covers the
/// functions it looks up by name and the hooks (the roots' [`BY_NAME`], [`HELPERS`] and hook
/// table, the hooks of constructs, [`reach`]'s), the module slots it initializes and the
/// methods live with their type. Only what the program's code reaches is live.
pub(crate) fn lowers(cx: &Ctx) -> bool {
    !cx.lazy.check_only
}

/// Std modules (path prefixes) whose free functions lowering looks up by name (`velt_vir`
/// `STABLE_SORT`, the typed-array glue, the epoch sections' `pin`, `unpin` and `retire`,
/// `this_fn`'s glue, the `HostRef` hooks of host function calls) and calls: roots of the live set.
const BY_NAME: &[&str] = &[
    velt_common::std_module!(lang_sort),
    velt_common::std_module!(lang_typed_array),
    velt_common::std_module!(sync_epoch),
    velt_common::std_module!(lang_this_fn),
    velt_common::std_module!(host),
    // The start-up check of the CPU (`std_hooks` `cpu_start`), which every program calls first.
    velt_common::std_module!(lang_hooks_cpu),
];

/// The prelude's modules (path prefixes): lowering looks up some of their free functions by name
/// ([`is_helper`]), roots of the live set. The methods it looks up are live with their type.
const HELPERS: &[&str] = &[
    velt_common::std_dir!(prelude),
    velt_common::std_dir!(lang_hooks),
    velt_common::std_module!(lang_proxy),
    velt_common::std_module!(lang_record),
    velt_common::std_module!(collections),
    // The hooks lowering calls for C functions' pointers and strings.
    velt_common::std_dir!(ffi),
];

/// The prelude methods lowering looks up by name, each by its key (`std_key!`, a symbol of
/// std/lang/hooks/keys.velt: the Proxy traps, a record's and a map's methods). No `"__…"` literal
/// in the code of lowering, the optimizer and the backends names std code
/// (`tests::every_name_lowering_looks_up_is_a_helper`). The compiler's hooks lowering calls are
/// marked `lowered` in velt_common's `std_hooks.rs` instead, and the built-in methods of an `any`
/// are its `method(…)` rows.
pub(crate) const HELPER_NAMES: &[&str] = &[
    velt_common::std_key!(this_fn_apply),
    velt_common::std_key!(proxy_array_call),
    velt_common::std_key!(this_fn_bind),
    velt_common::std_key!(record_decoded),
    velt_common::std_key!(record_delete),
    velt_common::std_key!(map_entry_at),
    velt_common::std_key!(record_get),
    velt_common::std_key!(record_has),
    velt_common::std_key!(proxy_has_get),
    velt_common::std_key!(record_in_any),
    velt_common::std_key!(proxy_is_view),
    velt_common::std_key!(proxy_json),
    velt_common::std_key!(map_key_at),
    velt_common::std_key!(record_key_names),
    velt_common::std_key!(proxy_keys),
    velt_common::std_key!(map_live_at),
    velt_common::std_key!(proxy_plain),
    velt_common::std_key!(record_map),
    velt_common::std_key!(record_positions),
    velt_common::std_key!(record_put),
    velt_common::std_key!(record_set),
    velt_common::std_key!(proxy_target),
    velt_common::std_key!(proxy_get),
    velt_common::std_key!(proxy_set),
    velt_common::std_key!(proxy_has),
    velt_common::std_key!(proxy_delete),
    velt_common::std_key!(proxy_callee),
    velt_common::std_key!(proxy_apply),
    velt_common::std_key!(proxy_is_function),
    velt_common::std_key!(proxy_fn_method),
    velt_common::std_key!(map_value_at),
    velt_common::std_key!(any_next),
    velt_common::std_key!(any_value),
];

/// Is the definition `qualified` (its full name) one of the compiler's helpers: a hook lowering
/// calls (`velt_common::std_hooks`, `lowered`), a name in [`HELPER_NAMES`], or a built-in method
/// of a value held as `any` (a `method(…)` row of the table, `velt_common::std_hooks::any_methods`,
/// which `velt_vir` `builtin_methods` calls), by its last name segment.
pub(crate) fn is_helper(qualified: &str) -> bool {
    let name = qualified.rsplit(['.', ':']).next().unwrap_or(qualified);
    (velt_common::std_hooks::is_lowered(qualified)
        && velt_common::std_hooks::find(qualified).is_some_and(|h| {
            !h.fallback
                && h.constructs.is_empty()
                && !SCHED_HOOKS.contains(&qualified)
                && !SCHED_JOBS.iter().any(|j| j.1 == qualified)
                && !HOST_HOOKS.contains(&qualified)
                && !panic_parts::PANIC_HOOKS.contains(&qualified)
                && !MODULE_HOOKS.contains(&qualified)
                && !share_off::SHARE_OFF_HOOKS.contains(&qualified)
                && !velt_common::std_hooks::OWN_MODULE_ENTRIES.contains(&h.module_entry)
        }))
        || HELPER_NAMES.contains(&name)
        || velt_common::std_hooks::any_methods::is_any_method(name)
}

/// The hooks that convert an `any` holding an object to a `Record<string, V>` (`velt_vir`
/// `any_to_record.rs`). Lowering calls them from the conversion of an `any` to a type holding
/// such a record, which no checked code names, but the element read through `any` an array
/// needs makes checking them cost a program that mentions `Record` 4% (#2052): they are checked
/// once [`record_hooks_needed`], live or not. Lowering leaves a conversion whose hooks are
/// unchecked the `TypeError` it was without them.
pub(crate) const RECORD_HOOKS: &[&str] = &[
    velt_common::std_hook!(any_to_record_any),
    velt_common::std_hook!(any_to_record),
    velt_common::std_hook!(record_view_new),
    velt_common::std_hook!(record_view_make),
    velt_common::std_hook!(record_view_sync_all),
    velt_common::std_hook!(record_view_get_one),
    velt_common::std_hook!(record_view_has_one),
    velt_common::std_hook!(record_view_in_one),
    velt_common::std_hook!(record_view_set_one),
    velt_common::std_hook!(record_view_delete_one),
    velt_common::std_hook!(record_view_keys),
    velt_common::std_hook!(record_view_key_list),
    velt_common::std_hook!(record_view_own_keys),
    velt_common::std_hook!(record_view_enumerable),
    velt_common::std_hook!(record_view_set_rest),
    velt_common::std_hook!(record_view_set_rest_or_throw),
    velt_common::std_hook!(record_view_delete_one_or_throw),
    velt_common::std_hook!(record_delete_caught),
    velt_common::std_hook!(record_extend_caught),
    velt_common::std_hook!(record_set_caught),
];

/// Which free functions of a module lowering looks up by name.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Named {
    None,
    /// The compiler's helpers ([`is_helper`]).
    Helpers,
    All,
}

/// How a module's definitions are checked.
#[derive(Clone, Copy)]
struct Mode {
    /// Every body, before [`reach`]: it isn't deferred.
    whole: bool,
    named: Named,
}

/// What is checked on demand in one check.
#[derive(Clone)]
pub(crate) struct Lazy {
    /// Off for the editor's analysis (`ide`) without a load callback, which checks everything.
    pub on: bool,
    /// Check every body (the editor's analysis of one of std's files), and still work the live set
    /// out, for one demand set with `velt check` (`std_load`): nothing is [`deferred`].
    pub check_all: bool,
    /// The build is for the `velt dev` JIT (`CheckOptions::jit`): a `with` demands the hooks that
    /// count its `Mutex` (`Construct::MutexHeld`).
    pub jit: bool,
    /// `velt dev` runs the program (`CheckOptions::supervised`).
    pub supervised: bool,
    /// The build makes the patterns' programs (`CheckOptions::regex_images`).
    pub regex_images: bool,
    /// Nothing lowers the checked program (`CheckOptions::check_only`): see [`lowers`].
    pub check_only: bool,
    /// Per module: how it is checked (empty while off).
    modules: Vec<Mode>,
    /// The std function whose `if (stdUsed(name) …)` block is being checked, where nothing noted
    /// that name yet ([`live::enter_unnoted`]).
    unnoted: Option<DefId>,
    /// Per class: the classes that extend it directly.
    subclasses: FxHashMap<DefId, Vec<DefId>>,
    /// The checked std functions that read a member of an `any` and aren't live (yet).
    member_readers: FxHashSet<DefId>,
    /// The hooks the bodies checked asked for ([`ask_hook`]), by their index in the table.
    asked_hooks: Vec<usize>,
    /// Does checked code of a non-std module give a type parameter a type holding a record with
    /// string keys (`record_conversions::gives_record`)?
    user_record: bool,
    /// Does it give one of the program's own generic functions or classes such a type
    /// (`record_conversions::note_given`)?
    own_record: bool,
    /// Does checked code of a non-std module convert a value of a type parameter to or from an
    /// `any` (`<T>(x: any): T`), which may be a record at run time?
    generic_any: bool,
    /// Does live code convert an `any` to a type holding a record with string keys (an `AnyTo`),
    /// or a non-std module put a value whose members, elements or values hold one into an `any`
    /// (where a member written through the `any` converts to it)?
    record_conversion: bool,
    /// Does the program's own code convert a dynamic value to a type parameter's type, and give one
    /// of its own a list (`list_conversions`)?
    generic_target: bool,
    gives_list: bool,
    /// Types found to hold no record with string keys (`record_conversions::holds_string_record`):
    /// asked again for every definition whose code has them.
    no_string_record: FxHashSet<TyId>,
    /// Have [`RECORD_HOOKS`] been reached?
    record_hooks: bool,
    /// Have [`SCHED_HOOKS`] been reached?
    sched_hooks: bool,
    /// The jobs whose hooks were demanded ([`SCHED_JOBS`]).
    sched_jobs: u32,
    /// Have [`MODULE_HOOKS`] been reached?
    module_hooks: bool,
    /// Have [`share_off::SHARE_OFF_HOOKS`] been reached?
    share_off_hooks: bool,
    /// [`cpu_hook`] has demanded std/lang/hooks/cpu.
    cpu_hook: bool,
    /// The methods using `this` of the object literals the program's own code puts into an
    /// `any`, the types it was asked about, and whether their hook was reached
    /// ([`literal_method`]).
    literal_this_names: FxHashSet<String>,
    literal_boxed_seen: FxHashSet<TyId>,
    literal_method_hook: bool,
    /// The program puts a value of a type parameter into an `any`, and the definitions looked
    /// at for it so far (`literal_method.rs` `generic`).
    literal_generic_box: bool,
    literal_scan_from: usize,
    /// [`string_core`] has declared std's copy and drop of a string, or loaded their module.
    string_core: bool,
    /// The program's code converts a value that may hold a float to text: std's float printing
    /// is reached (`velt_common::std_hooks::ON_DEMAND_FLOAT`).
    float_text: bool,
    /// The types of the values live code puts into an `any` or an interface value (`ToDyn`),
    /// and whether the program's own code puts a type parameter's value into one.
    dyn_held: FxHashSet<TyId>,
    dyn_generic: bool,
    /// Whether the program names `Symbol.toStringTag` (`Ctx::names_string_tag`), once looked for.
    tag_named: Option<bool>,
    /// The program's own code puts an array, or a value holding one, into an `any`.
    dyn_array: bool,
    /// Live types found unable to reach themselves (`live_constructs.rs` `may_cycle`), while
    /// the live classes, `dyn_held`, `dyn_generic`, `dyn_array`, the live instantiations of
    /// generic subclasses and the implementations of interfaces are `cycle_seen`; and whether one can, so the cycle hooks are reached.
    cycle_closed: FxHashSet<TyId>,
    cycle_seen: ((usize, usize), (bool, bool), (usize, usize)),
    cycles: bool,
    /// Per live type `may_cycle` asked about: whether `console.log` takes it (`printable`).
    printable: FxHashMap<TyId, bool>,
    /// The live definitions, and the hooks their constructs demand ([`live`]).
    live: live::Live,
    /// The stubs of the hooks `hookCall` names before their modules are loaded ([`hook_stubs`]).
    stubs: hook_stubs::Stubs,
    /// In a check by units, the last [`units_live_set`] with the numbers of definitions and of
    /// definition records it was found for: asked again with none added, it is the same.
    pub(crate) units_live_memo: Option<(usize, usize, live_set::LiveSet)>,
    /// The constructs the walk of [`units_live_memo`](Self::units_live_memo) found in that code.
    pub(crate) units_live_constructs: velt_common::std_hooks::ConstructSet,
    /// The modules lazy std would have loaded for the program, by module index, found by that
    /// walk too (`defs_of`).
    pub(crate) units_loaded_memo: Vec<bool>,
}

impl Lazy {
    /// The passes after the bodies' check have run: no std module can be added any more.
    pub(crate) fn finishing(&self) -> bool {
        self.live.finishing
    }

    /// Forgets the hooks the bodies checked so far asked for ([`ask_hook`]): a finished unit's.
    pub(crate) fn forget_asked(&mut self) {
        self.asked_hooks.clear();
    }

    /// On, unless `VELT_CHECK_ALL_STD` is set; the editor's analysis turns it off.
    pub(crate) fn new() -> Lazy {
        Lazy {
            on: std::env::var_os("VELT_CHECK_ALL_STD").is_none(),
            check_all: false,
            jit: false,
            supervised: false,
            regex_images: false,
            check_only: false,
            modules: vec![],
            unnoted: None,
            asked_hooks: vec![],
            subclasses: FxHashMap::default(),
            member_readers: FxHashSet::default(),
            user_record: false,
            own_record: false,
            generic_any: false,
            record_conversion: false,
            generic_target: false,
            gives_list: false,
            no_string_record: FxHashSet::default(),
            record_hooks: false,
            sched_hooks: false,
            sched_jobs: 0,
            module_hooks: false,
            share_off_hooks: false,
            cpu_hook: false,
            literal_this_names: FxHashSet::default(),
            literal_boxed_seen: FxHashSet::default(),
            literal_method_hook: false,
            literal_generic_box: false,
            literal_scan_from: 0,
            string_core: false,
            float_text: false,
            dyn_held: FxHashSet::default(),
            dyn_generic: false,
            tag_named: None,
            dyn_array: false,
            cycle_closed: FxHashSet::default(),
            cycle_seen: ((0, 0), (false, false), (0, 0)),
            cycles: false,
            printable: FxHashMap::default(),
            live: live::Live::new(),
            stubs: hook_stubs::Stubs::default(),
            units_live_memo: None,
            units_live_constructs: 0,
            units_loaded_memo: Vec::new(),
        }
    }

    /// Definition `d`, checked whether or not it is live, calls hook `HOOKS[hook]` by its role
    /// while the hook's module is not loaded: demand it once `d` is live.
    pub(crate) fn defer_hook_call(&mut self, d: DefId, hook: usize) {
        self.stubs.hook_calls.entry(d).or_default().push(hook);
    }

    /// A generated module added during the check (`Ctx::add_module`): checked eagerly, as any
    /// non-std module.
    pub(crate) fn add_module(&mut self) {
        if !self.modules.is_empty() {
            self.modules.push(Mode {
                whole: true,
                named: Named::None,
            });
        }
    }
}

/// Decide which modules are lazy (once per check, before the bodies are checked).
pub(crate) fn plan(cx: &mut Ctx) {
    if !cx.lazy.on {
        return;
    }
    let mods = cx.modules.clone();
    let mut direct: FxHashSet<&str> = FxHashSet::default();
    // A generated module sees what its declaring module imports without importing it: it makes
    // no std module checked whole (the declaring module, a user's, already does for its own).
    let generated = |m: &crate::SourceModule| {
        cx.gen
            .input
            .as_ref()
            .is_some_and(|g| g.files.contains(&m.file))
    };
    for m in mods.iter().filter(|m| !m.is_std && !generated(m)) {
        direct.extend(m.imports.iter().map(|(_, p)| p.as_str()));
        direct.extend(m.jsx_runtime.as_deref());
    }
    cx.lazy.modules = (mods.iter().enumerate())
        .map(|(i, m)| mode_of(m, i != cx.root && !direct.contains(m.path.as_str())))
        .collect();
    plan_defs(cx, 0);
}

/// Is the std module at `path` one lowering calls into by name ([`BY_NAME`], [`HELPERS`])?
pub(crate) fn called_by_name(path: &str) -> bool {
    (BY_NAME.iter().chain(HELPERS)).any(|p| in_module(path, p))
}

/// Which of std module `path`'s free functions lowering looks up by name (`units::reach`):
/// `Some(true)`: all of them ([`BY_NAME`]); `Some(false)`: the compiler's helpers among them
/// ([`HELPERS`], [`is_helper`]); `None`: none.
pub(crate) fn named_module(path: &str) -> Option<bool> {
    match () {
        _ if BY_NAME.iter().any(|p| in_module(path, p)) => Some(true),
        _ if HELPERS.iter().any(|p| in_module(path, p)) => Some(false),
        _ => None,
    }
}

/// Is `path` the std module or directory `p`, or inside it (`std/lang/sort` is not in
/// `std/lang/so`)?
fn in_module(path: &str, p: &str) -> bool {
    path.strip_prefix(p)
        .is_some_and(|rest| rest.is_empty() || p.ends_with('/') || rest.starts_with('/'))
}

/// How module `m` is checked; `lazy`: the program does not ask for it whole.
fn mode_of(m: &crate::SourceModule, lazy: bool) -> Mode {
    let in_list = |list: &[&str]| list.iter().any(|p| in_module(&m.path, p));
    Mode {
        whole: !(lazy && m.is_std && crate::module_scripts::script_fns(m).is_empty()),
        named: match m.is_std {
            true if in_list(BY_NAME) => Named::All,
            true if in_list(HELPERS) => Named::Helpers,
            _ => Named::None,
        },
    }
}

/// [`plan`] for std modules `ms`, added during the check (`crate::std_load`), whose definitions
/// start at `from`. No user module imports them (it would have loaded them).
pub(crate) fn plan_added(cx: &mut Ctx, ms: &[usize], from: u32) {
    if cx.lazy.modules.is_empty() {
        return;
    }
    let modes: Vec<Mode> = ms.iter().map(|&m| mode_of(cx.modules[m], true)).collect();
    // A generated module added meanwhile is one module more, whole.
    let whole = Mode {
        whole: true,
        named: Named::None,
    };
    cx.lazy.modules.resize(ms[0], whole);
    cx.lazy.modules.extend(modes);
    plan_defs(cx, from);
}

/// What [`plan`] works out per definition, for those from `from` on.
fn plan_defs(cx: &mut Ctx, from: u32) {
    crate::std_known::plan(cx, from);
    for i in from as usize..cx.info.len() {
        if let DefInfo::Adt(a) = &cx.info[i] {
            if let Some(TyKind::Adt(base, _)) = a.base.map(|b| cx.ty.kind(b)) {
                cx.lazy
                    .subclasses
                    .entry(*base)
                    .or_default()
                    .push(DefId(i as u32));
            }
        }
    }
}

/// Is `d` a function or module constant checked only once it is live, or a checked call asks for
/// its result?
pub(crate) fn deferred(cx: &Ctx, d: DefId) -> bool {
    if cx.lazy.check_all || cx.lazy.modules.is_empty() {
        return false;
    }
    let whole = |m: usize| cx.lazy.modules[m].whole;
    match &cx.info[d.0 as usize] {
        DefInfo::Fn(f) => f.source.is_some() && !whole(f.module),
        // Module `let`s and static fields are module state.
        DefInfo::Global(g) => g.src.owner.is_none() && !g.mutable && !g.stored && !whole(g.module),
        _ => false,
    }
}

/// Work the live set out, with the definitions it adds checked, and the hooks that wait for what
/// the program does, until nothing new is reached. Each definition is walked once.
pub(crate) fn reach(cx: &mut Ctx) {
    // A check by units walks without a module table (`live::walk_units_program`).
    if cx.lazy.modules.is_empty() && !cx.lazy.live.units {
        return;
    }
    loop {
        // A refused demand throws the check away (`Ctx::load_refused`): check no more of it.
        if cx.load_refused() {
            return;
        }
        super::recheck::once_done::check_left(cx);
        let defs_before = cx.info.len();
        let texts = live::step(cx);
        let mut found = vec![];
        // The hooks below are lowering's alone: a check nothing lowers has none of them.
        let lowers = lowers(cx);
        let records = lowers && !cx.lazy.record_hooks && record_hooks_needed(cx);
        if records && cx.lazy.live.finishing {
            cx.lazy.live.late.record_conversion = true;
        } else if records {
            cx.demand_std(velt_common::std_module!(lang_hooks_any_record));
            let mut hooks: Vec<DefId> = vec![];
            demanded::hooks(cx, RECORD_HOOKS, &mut hooks);
            if !hooks.is_empty() {
                cx.lazy.record_hooks = true;
                // A record view keeps its identity in std's table of views.
                cx.lazy.live.present |= Construct::View.bit();
                found.extend(hooks);
                // They read the members of the object through `any` (std's own dynamic reads
                // don't add the member slots, `FnCx::note_dyn_members`).
                cx.note_dyn_members(None);
            }
        }
        if lowers {
            number_text::reach_hooks(cx, texts, &mut found);
        }
        // A std function C calls (`@export`) is live though no checked code refers to it; in a
        // walk of std's unit, only once its module is loaded, as in lazy std (`loaded_for`).
        let mut exported: FxHashSet<DefId> = (cx.c_exports.iter())
            .map(|e| e.def)
            .filter(|&d| live::loaded_for(cx, d, None) && !crate::std_known::unseen(cx, d))
            .collect();
        crate::entries::leave_exports(cx, &mut exported);
        let from = found.len();
        found.extend(exported);
        found[from..].sort_unstable();
        if lowers {
            sched_hooks(cx, &mut found);
            sched_job_hooks(cx, &mut found);
            first_thread_hook(cx, &mut found);
            module_hooks(cx, &mut found);
            share_off::share_off_hooks(cx, &mut found);
            cpu_hook(cx, &mut found);
            panic_parts::panic_hooks(cx, &mut found);
            string_core::string_core(cx, &mut found);
        }
        let mut checked = false;
        for d in found {
            checked |= live::mark(cx, d);
            checked |= check_found(cx, d);
        }
        // Modules added just now have their roots still to walk.
        if !checked && cx.info.len() == defs_before && super::recheck::once_done::none_left(cx) {
            break;
        }
    }
}

/// A check by units starts the hooks that wait for what the
/// program does again: none is live yet.
pub(super) fn units_restart(cx: &mut Ctx) {
    (cx.lazy.record_hooks, cx.lazy.sched_hooks) = (false, false);
    cx.lazy.sched_jobs = 0;
    cx.lazy.share_off_hooks = false;
    cx.lazy.literal_method_hook = false;
    cx.lazy.float_text = false;
}

/// Adds [`SCHED_HOOKS`] to `found` the first time, when live code runs on the executor in Velt (`live::Live::tasks`: async code, or an extern the executor serves). A
/// program without such code doesn't load the executor; lowering then calls module_blocks.velt's
/// hooks for module state ([`module_hooks`], velt_vir `module_state.rs`), and never calls a task or
/// timer hook (#2649 P3(a)).
fn sched_hooks(cx: &mut Ctx, found: &mut Vec<DefId>) {
    let wanted = cx.lazy.live.tasks || cx.library;
    if cx.lazy.sched_hooks || !wanted {
        return;
    }
    if cx.lazy.live.finishing {
        // Reached by what the passes after the check made: the next round has it.
        cx.lazy.live.late.tasks = true;
        return;
    }
    cx.lazy.sched_hooks = true;
    if cx.wasm32 {
        // The executor reads its settings with string host functions on a JS host (velt:env's
        // `get` and `has`), whose glue needs std/host/rt.velt's exports; its prebuilt object
        // hides those calls from the walk (`live::Walk::host_text`).
        cx.demand_std(velt_common::std_module!(host_host_ref));
    }
    if hook_stubs::executor_declared(cx) {
        // The process statics the object imports from the program, which defines them
        // (velt_common `std_hooks/prebuilt.rs`, "State"): `performance.now()`'s origin.
        cx.demand_std(velt_common::std_module!(lang_hooks_process_statics));
        let origin = velt_common::std_hook!(clock_origin);
        if let Some(crate::ctx::Item::Def(d)) = cx.std_def(origin) {
            found.push(d);
        }
        return;
    }
    cx.demand_std(velt_common::std_module!(lang_hooks_sched));
    cx.demand_std(velt_common::std_module!(lang_hooks_program_thread));
    cx.demand_std(velt_common::std_module!(lang_hooks_sched_spawn));
    if cx.wasm32 {
        // A JS host's turns: lowering calls them only there (WASI loads them unused).
        cx.demand_std(velt_common::std_module!(lang_hooks_sched_host));
    }
    demanded::hooks(cx, SCHED_HOOKS, found);
    if cx.wasm32 {
        demanded::hooks(cx, HOST_HOOKS, found);
    }
    if cx.library {
        cx.demand_std(velt_common::std_module!(lang_hooks_sched_library));
        demanded::hooks(cx, LIBRARY_HOOKS, found);
    }
    if cfg!(debug_assertions) {
        cx.demand_std(velt_common::std_module!(lang_hooks_sched_cells));
        demanded::hooks(cx, SCHED_CELL_HOOKS, found);
    }
}

/// The hooks of module state in a program without the executor (module_blocks.velt): lowering
/// calls them in place of the runtime's `velt_module_state`, `_block` and `_ready`, and at the
/// end of `velt_main` (#2196 9c).
const MODULE_HOOKS: &[&str] = &[
    velt_common::std_hook!(module_state),
    velt_common::std_hook!(module_block),
    velt_common::std_hook!(module_ready),
    velt_common::std_hook!(module_exit),
];

/// Adds [`MODULE_HOOKS`] to `found` the first time, when the program has
/// module state (`live::Live::module_state`: a live stored global). Lowering calls them only for a
/// program with module state, so a program without any (hello) never loads their module.
fn module_hooks(cx: &mut Ctx, found: &mut Vec<DefId>) {
    let wanted = cx.lazy.live.module_state;
    if cx.lazy.module_hooks || !wanted {
        return;
    }
    if cx.lazy.live.finishing {
        // Reached by what the passes after the check made: the next round has it.
        cx.lazy.live.late.module_state = true;
        return;
    }
    cx.lazy.module_hooks = true;
    // Prebuilt: where the build links their module's object, each is declared and lowering calls
    // the declaration (`hook_stubs::declared_lowered`); the module is not loaded.
    let blocks = velt_common::std_hooks::BLOCKS_MODULE_ENTRY;
    let lowered = velt_common::std_hooks::prebuilt::of_module(blocks).filter(|(_, h)| h.lowered);
    let mut declared = true;
    for (_, h) in lowered {
        declared &= hook_stubs::declared_lowered(cx, h);
    }
    if declared {
        return;
    }
    cx.demand_std(velt_common::std_module!(lang_hooks_module_blocks));
    demanded::hooks(cx, MODULE_HOOKS, found);
}

/// Adds std's `cpuStart` (std/lang/hooks/cpu.velt) to `found` the first time: `velt_main` calls
/// it first thing in every program, so every run-time CPU check has the CPU's feature word and the
/// build's CPU requirement is checked (#3222 step 3).
fn cpu_hook(cx: &mut Ctx, found: &mut Vec<DefId>) {
    if cx.lazy.cpu_hook || cx.lazy.live.finishing {
        return;
    }
    cx.lazy.cpu_hook = true;
    cx.demand_std(velt_common::std_module!(lang_hooks_cpu));
    found.extend(demanded::hook(cx, velt_common::std_hook!(cpu_start)));
}

/// Check the definition `d` if it is deferred and unchecked: whether it did.
fn check_found(cx: &mut Ctx, d: DefId) -> bool {
    if !deferred(cx, d) {
        return false;
    }
    let unchecked = match &cx.info[d.0 as usize] {
        DefInfo::Fn(f) => f.state == BodyState::Unchecked,
        DefInfo::Global(g) => g.state == BodyState::Unchecked,
        _ => false,
    };
    // (The passes took one that was checked for one nobody runs: `ownership::patch::told_modes`.)
    let unsaid = || cx.lazy.finishing() && cx.kept_fns.unsaid.contains(&d);
    if !unchecked && !unsaid() {
        return false;
    }
    // The passes after the bodies' check have run: they would not see this body. The next round
    // has it live from the start (`live::finish`).
    if cx.lazy.finishing() {
        if let Some(name) = live::def_name(cx, d).filter(|_| cx.collected(d)) {
            cx.lazy.live.late.defs.push((d, name));
        } else {
            cx.err(
                format!("ICE: definition {} became live after the passes", d.0),
                velt_common::Span::DUMMY,
            );
        }
        return false;
    }
    match cx.global(d).is_some() {
        true => super::ensure_global(cx, d),
        false => super::ensure_body(cx, d),
    }
    true
}

/// The program's own code converts to a record ([`record_hooks_needed`]): its hooks' module is
/// loaded now, while the walk goes on, as with std up front. A dispatch over every class that a
/// body checked later writes (the text glue's `Object.prototype.toString.call`,
/// `FnCx::dynamic_class_match`) lists the classes loaded by then: loaded only after the walk, the
/// module's classes would be missing from it. [`reach`] marks and checks the hooks.
pub(super) fn demand_record_module(cx: &mut Ctx) {
    if !cx.lazy.record_hooks && !cx.lazy.live.finishing && record_hooks_needed(cx) {
        cx.demand_std(velt_common::std_module!(lang_hooks_any_record));
    }
}

/// Does the program need [`RECORD_HOOKS`]: an explicit conversion of an `any` to a type holding
/// a record with string keys; for the conversions lowering's glue makes (a member written
/// through `any`), a non-std module putting a value whose members, elements or values hold such
/// a record into an `any`; or a non-std module converting a value of a type parameter to or from
/// an `any`, and one giving a type parameter a type with such a record? A program that converts
/// nothing to a record does not check them, whatever `any` values and records it has.
fn record_hooks_needed(cx: &Ctx) -> bool {
    cx.lazy.record_conversion || (cx.lazy.generic_any && cx.lazy.user_record)
}

#[cfg(test)]
#[path = "lazy_std_tests.rs"]
mod tests;

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    Lazy {
        on, check_all, jit, supervised, regex_images, check_only, modules, unnoted, asked_hooks, subclasses, member_readers, user_record, own_record, generic_any,
        record_conversion, generic_target, gives_list, no_string_record, record_hooks, sched_hooks, cpu_hook, sched_jobs, string_core, float_text, dyn_held,
        dyn_generic, tag_named, dyn_array, cycle_closed, cycle_seen, cycles, live, stubs, printable, module_hooks,
        share_off_hooks, literal_this_names, literal_boxed_seen, literal_method_hook,
        literal_generic_box, literal_scan_from,
        units_live_memo, units_live_constructs, units_loaded_memo,
    }
    Mode {
        whole, named,
    }
}
crate::units::codec::enums! {
    Named {
        0 => None,
        1 => Helpers,
        2 => All,
    }
}
