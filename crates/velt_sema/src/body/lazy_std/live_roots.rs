//! The roots of the live set ([`super`]): what is live whatever else the program does, or once
//! it has a value of a kind.

use rustc_hash::FxHashSet;
use velt_common::std_hooks::HOOKS;

use super::{mark, Gate};
use crate::ctx::Ctx;
use crate::defs::{DefInfo, FnKind};
use crate::hir::{self, DefId, TyId, TyKind};

/// The roots: the program's own definitions (its root module's, whether or not in std), and the
/// free functions lowering looks up by name ([`seed_std`]). Methods are lowering's only where it
/// has a value of their type: live with it, those that only a call reaches where one is
/// ([`super::class_methods`]). A dependency package's definitions are live, as std's,
/// once live code reaches them (they are checked whole either way), but for the functions C calls
/// (`@export`), which lowering builds whatever the program calls: so what a package can do and
/// the program never asks of it (`velt/net/http/server`'s TLS server for options without `tls`)
/// loads no std module.
pub(super) fn seed(cx: &mut Ctx) {
    let from = std::mem::replace(&mut cx.lazy.live.seeded, cx.info.len());
    super::class_methods::note_cause(cx);
    // Generated code may add methods.
    cx.lazy.live.methods = None;
    // The root module is the program's even in std (a source generator's).
    let program: Vec<bool> = (cx.modules.iter().enumerate())
        .map(|(m, sm)| (!sm.is_std && !sm.is_dependency()) || m == cx.root)
        .collect();
    let mut exported: FxHashSet<DefId> = cx.c_exports.iter().map(|e| e.def).collect();
    crate::entries::leave_exports(cx, &mut exported);
    let any_live_type = !cx.lazy.live.adts.is_empty();
    // A check nothing lowers has neither (`crate::body::lazy_std::lowers`).
    let lowers = crate::body::lazy_std::lowers(cx);
    for i in from..cx.info.len() {
        let (module, owner, slot) = match &cx.info[i] {
            DefInfo::Fn(f) => (f.module, f.owner, false),
            // Lowering runs a module slot's initializer whether or not code reads it.
            DefInfo::Global(g) => (g.module, None, g.stored),
            _ => continue,
        };
        let of_live = any_live_type && owner.is_some_and(|o| cx.lazy.live.adts.contains(&o));
        let d = DefId(i as u32);
        // A method made for a live class is live with it, unless only a call names it.
        let of_live = of_live && owner.is_some_and(|o| super::class_methods::live_with(cx, o, d));
        if program[module] || (lowers && (of_live || slot)) || exported.contains(&d) {
            mark(cx, d);
        }
    }
    if lowers {
        seed_std(cx, from);
    }
    if cx.entry.world {
        for i in from..cx.info.len() {
            let d = DefId(i as u32);
            if crate::entries::may_be(cx, d) {
                cx.lazy.live.waiting.remove(&d);
                mark(cx, d);
            }
        }
    }
}

/// The constants of a dependency package that were kept in the module state after [`seed`] looked at
/// them are live, and what they reach: a use in code nothing reaches took one over, or its
/// initializer reads module state. (The program's own are live from the start.) Lowering runs their
/// initializers too. Once no pass keeps a constant any more (`crate::kept_consts::keep_readers`): as
/// in [`super::finish`], what wasn't checked for them is in the next round.
pub(crate) fn finish_kept(cx: &mut Ctx) {
    if cx.lazy.modules.is_empty() || !crate::body::lazy_std::lowers(cx) {
        return;
    }
    // A finished unit's definitions are std's (`crate::units`), and reading one decodes it.
    let kept: Vec<DefId> = (cx.unit_base as usize..cx.info.len())
        .filter(|&i| match &cx.info[i] {
            DefInfo::Global(g) => g.stored && cx.modules[g.module].is_dependency(),
            _ => false,
        })
        .map(|i| DefId(i as u32))
        .collect();
    let mut any = false;
    for d in kept {
        any |= mark(cx, d);
    }
    if any {
        crate::body::lazy_std::reach(cx);
    }
}

/// The roots that wait for what live code has.
pub(super) fn of_live_types(cx: &mut Ctx) {
    super::dynamic::bigint_root(cx);
    super::collections::collections_root(cx);
    super::guards::guards_root(cx);
    // Std's code that asks whether an array is frozen (`Reflect.set`).
    if cx.freezes_arrays() {
        super::note_std_uses(cx, vec!["frozenArrays".to_string()], vec![]);
    }
    // A record's writes, which ask whether it was frozen through a view of it (velt_vir `frozen_mark.rs`).
    let freezes = !cx.objects.frozen_keys.is_empty() || !cx.objects.freezable.is_empty();
    if freezes && cx.sees_through_objects() {
        super::note_std_uses(cx, vec!["recordFrozen".to_string()], vec![]);
    }
    string_tag_root(cx);
    added_keys_root(cx);
    velt_dev_root(cx);
    regex_text_root(cx);
    fn_views(cx);
}

/// Notes [`STRING_TAG`] for `stdUsed` in a program that names `Symbol.toStringTag`: one of its records
/// or objects may have been given a tag, which their text is then to ask for. Looked for only where
/// live code of std waits for the answer: a program that makes no such text isn't looked through.
fn string_tag_root(cx: &mut Ctx) {
    let waits = (cx.lazy.live.std_guarded.iter()).any(|(name, _)| name == STRING_TAG);
    if waits && cx.names_string_tag() {
        super::note_std_uses(cx, vec![STRING_TAG.to_string()], vec![]);
    }
}

/// The `stdUsed` name of "the program adds a field to an object of a class of std's" (`Views::added_classes`),
/// which `JSON.stringify` of a `Map` or a `Set` held as `any` then writes (std/encoding/json/any.velt).
pub(super) const ADDED_KEYS: &str = "addedKeys";

/// Notes [`ADDED_KEYS`] for `stdUsed` in such a program: no other checks or has the code.
fn added_keys_root(cx: &mut Ctx) {
    let std = velt_common::std_modules::CANONICAL_PREFIX;
    let classes = &cx.object_impls.views.added_classes;
    if classes.iter().any(|name| name.starts_with(std)) {
        super::note_std_uses(cx, vec![ADDED_KEYS.to_string()], vec![]);
    }
}

/// The `stdUsed` name of "`velt dev` runs this program" (`CheckOptions::supervised`): only then do its
/// listeners come from the supervisor (std/net/tcp_sched.velt).
pub(super) const VELT_DEV: &str = "veltDev";

/// Notes [`VELT_DEV`] where live code waits for the answer.
fn velt_dev_root(cx: &mut Ctx) {
    if cx.lazy.supervised && (cx.lazy.live.std_guarded.iter()).any(|(name, _)| name == VELT_DEV) {
        super::note_std_uses(cx, vec![VELT_DEV.to_string()], vec![]);
    }
}

/// The `stdUsed` name of "the program compiles patterns when it runs" (std/text/regex/engine.velt).
pub(super) const REGEX_TEXT: &str = crate::REGEX_TEXT;

/// Notes [`REGEX_TEXT`] where live code waits for the answer, but in a build that compiles them itself: there the
/// patterns it doesn't know note it (`body/expr/regex_tables.rs`).
fn regex_text_root(cx: &mut Ctx) {
    let waits = |cx: &Ctx| (cx.lazy.live.std_guarded.iter()).any(|(name, _)| name == REGEX_TEXT);
    if !cx.lazy.regex_images && waits(cx) {
        super::note_std_uses(cx, vec![REGEX_TEXT.to_string()], vec![]);
    }
}

impl Ctx<'_> {
    /// [`Ctx::writes_string_tag`], looked for once per check.
    pub(crate) fn names_string_tag(&mut self) -> bool {
        if let Some(named) = self.lazy.tag_named {
            return named;
        }
        let named = self.writes_string_tag();
        self.lazy.tag_named = Some(named);
        named
    }
}

/// The `stdUsed` name of "the program names `Symbol.toStringTag`" (std/lang/hooks/any_object.velt).
pub(super) const STRING_TAG: &str = "stringTag";

/// The conversions of an `any` to a function type that lowering makes inside another one, where
/// live code has that type or the program's own code makes one too (`dynamic_fn_views`,
/// `Ctx::library_fn_views`).
fn fn_views(cx: &mut Ctx) {
    let mut found: Vec<DefId> = (cx.library_fn_views())
        .filter(|(t, _)| cx.lazy.live.types.contains(t) || cx.fn_views.own.contains(t))
        .filter(|(_, d)| !cx.lazy.live.live.contains(d))
        .map(|(_, d)| d)
        .collect();
    found.sort_unstable_by_key(|d| d.0);
    for d in found {
        mark(cx, d);
    }
}

/// The rest entry of closure `d`, which no code names: lowering puts it in the closure's
/// environment (`body::expr::hidden_entry`).
pub(super) fn rest_entry(cx: &Ctx, d: DefId) -> Option<DefId> {
    match cx.generic_fns.wrappers.get(&d)? {
        hir::FnWrapped::Hidden(e)
        | hir::FnWrapped::HiddenLocal(_, e)
        | hir::FnWrapped::HiddenFn(_, _, e) => Some(*e),
        _ => None,
    }
}

/// The free functions lowering looks up by name, of the definitions from `from` on: the helpers
/// of the prelude, those of the modules it looks into ([`super::super::BY_NAME`]), and the hooks no
/// construct lists, of which some wait for what the program does (`Live::waiting`, and the hooks
/// of module state, live with a stored global). Such a
/// function that takes a value only live code can give (an array, a class instance, an `any`) is
/// live once live code has a value of that type ([`gate`]).
fn seed_std(cx: &mut Ctx, from: usize) {
    let hooks = seed_hooks(cx);
    for i in from..cx.info.len() {
        seed_named(cx, DefId(i as u32), &hooks);
    }
}

/// The path prefix of the modules std's generators wrote (for the program's instances and, in a
/// check by units, std's own).
const GENERATED_STD: &str = "<generated>/std/";

/// [`seed`] for a check by units, without reading every definition (each read decodes it): the
/// program's from `base` on (not what std's generators wrote), and of std, the
/// top-level functions of the modules lowering looks into by name and the hooks. The module
/// slots are marked by the caller.
pub(super) fn seed_units(cx: &mut Ctx, base: usize, loaded: &[bool]) {
    seed_units_from(cx, base);
    seed_units_named(cx, base, loaded);
}

/// [`seed_units`]' program part, of the definitions from `from` on (`from` at least the unit's
/// base): a walk that goes on after more definitions were added seeds those alone (the named
/// ones of the loaded modules are std's, which nothing adds to).
pub(super) fn seed_units_from(cx: &mut Ctx, from: usize) {
    cx.lazy.live.seeded = cx.info.len();
    super::class_methods::note_cause_again(cx);
    cx.lazy.live.methods = None;
    let any_live_type = !cx.lazy.live.adts.is_empty();
    for i in from..cx.info.len() {
        let (module, owner) = match &cx.info[i] {
            DefInfo::Fn(f) => (f.module, f.owner),
            DefInfo::Global(g) => (g.module, None),
            _ => continue,
        };
        let d = DefId(i as u32);
        // A method made since for a class already live (a walk going on from an earlier one:
        // `Error`'s `toString`) is live with it, as a walk from the roots has it when it meets the
        // class (`super::live_types_of`), also in a check nothing lowers.
        let of_live = any_live_type && owner.is_some_and(|o| cx.lazy.live.adts.contains(&o));
        if of_live && owner.is_some_and(|o| super::class_methods::live_with(cx, o, d)) {
            mark(cx, d);
            continue;
        }
        let m = &cx.modules[module];
        // What std's generators wrote (`<generated>/std/…`) holds code for std's own
        // declarations, there because std's unit holds all of std: an instance's body is live
        // once its generated function is (`live_units::mark_generated`).
        let for_std = m.path.starts_with(GENERATED_STD);
        if (!m.is_std && !m.is_dependency() && !for_std)
            || module == cx.root
            || cx.c_exports.iter().any(|e| e.def == d)
        {
            mark(cx, d);
        }
    }
}

/// [`seed_units`]' std part: the functions lowering looks up by name in the `loaded` modules
/// (lazy std seeds only the modules it has loaded), and of those modules, the hooks no
/// construct lists.
pub(super) fn seed_units_named(cx: &mut Ctx, base: usize, loaded: &[bool]) {
    if !crate::body::lazy_std::lowers(cx) {
        return;
    }
    let hooks = seed_hooks(cx);
    // A hook too only once its module is loaded: lazy std finds it by name in what it loaded.
    // (A definition of the unit's has its module beside it: reading it decodes it.)
    let module_of = |cx: &Ctx, d: DefId| match &cx.unit_sums.places.get(d.0 as usize) {
        Some((_, m)) if cx.units_stage == crate::units::Stage::App && d.0 < cx.unit_base => {
            Some(*m as usize)
        }
        _ => match &cx.info[d.0 as usize] {
            DefInfo::Fn(f) => Some(f.module),
            DefInfo::Global(g) => Some(g.module),
            _ => None,
        },
    };
    let mut named: Vec<DefId> = (hooks.iter().copied())
        .filter(|d| module_of(cx, *d).is_some_and(|m| loaded.get(m).copied().unwrap_or(false)))
        .collect();
    let is_loaded = |m: usize| m != cx.root && loaded.get(m).copied().unwrap_or(false);
    match cx.units_stage {
        // Listed as std's own check ended.
        crate::units::Stage::App => named.extend(
            (cx.unit_sums.named.iter())
                .filter(|(m, _)| is_loaded(*m as usize))
                .flat_map(|(_, of)| of),
        ),
        _ => {
            for m in (0..cx.modules.len().min(cx.scopes.len())).filter(|&m| is_loaded(m)) {
                named.extend(named_in(cx, m).filter(|d| (d.0 as usize) < base));
            }
        }
    }
    named.sort_unstable();
    named.dedup();
    for d in named {
        seed_named(cx, d, &hooks);
    }
}

/// Per std module lowering looks into by name, the functions it may look up there: what the walk of
/// a check by units seeds of std's unit without reading the others (`units::Summaries::named`).
pub(crate) fn named_by_module(cx: &Ctx) -> Vec<(u32, Vec<DefId>)> {
    (0..cx.modules.len().min(cx.scopes.len()))
        .map(|m| {
            let mut of: Vec<DefId> = named_in(cx, m)
                .filter(|&d| named(cx, d, &FxHashSet::default()).is_some())
                .collect();
            of.sort_unstable();
            of.dedup();
            (m as u32, of)
        })
        .filter(|(_, of)| !of.is_empty())
        .collect()
}

/// The definitions in the scope of module `m`, when it is one of std's that lowering looks into by
/// name.
fn named_in<'a>(cx: &'a Ctx, m: usize) -> impl Iterator<Item = DefId> + 'a {
    let module = &cx.modules[m];
    let looked = module.is_std && super::super::named_module(&module.path).is_some();
    let items = looked.then(|| cx.scopes[m].items.values());
    (items.into_iter().flatten()).filter_map(|item| match item {
        crate::ctx::Item::Def(d) => Some(*d),
        _ => None,
    })
}

/// The hooks no construct lists ([`seed_std`]), some waiting for what the program does.
fn seed_hooks(cx: &mut Ctx) -> FxHashSet<DefId> {
    let mut hooks = FxHashSet::default();
    let mut calls = None;
    for (h, d, waits) in listed_hooks(cx).iter().copied() {
        if h.module_entry == velt_common::std_hooks::OWN_MODULE_ENTRIES[1]
            && !*calls.get_or_insert_with(|| cx.calls_object_method())
        {
            continue;
        }
        // A process static (#2779): `velt_main` hands the runtime its address in every
        // program, so it is checked in every program. Checked, not live: its `Atomic<u64>`
        // is no construct of the program's (no integer hook for it).
        if matches!(h.sig, velt_common::hook_sig::Sig::ProcessStatic) {
            super::super::check_found(cx, d);
            continue;
        }
        hooks.insert(d);
        if waits {
            cx.lazy.live.waiting.insert(d);
        }
    }
    hooks
}

/// A hook [`seed_hooks`] seeds, its definition, and whether it waits for what the program does.
pub(super) type ListedHook = (&'static velt_common::std_hooks::Hook, DefId, bool);

/// The hooks [`seed_hooks`] looks at. By units, looked up once: std's unit has every module from the
/// start, and the walk asks again each time it loads one.
fn listed_hooks(cx: &Ctx) -> std::rc::Rc<Vec<ListedHook>> {
    match cx.units_stage {
        crate::units::Stage::App => {
            let kept = &cx.units_walk.listed_hooks;
            kept.get_or_init(|| find_hooks(cx).into()).clone()
        }
        _ => find_hooks(cx).into(),
    }
}

/// The module of a panic's message in parts.
const PANIC_PARTS: &str = "lang_hooks_panic_parts";

/// [`listed_hooks`], looked up.
fn find_hooks(cx: &Ctx) -> Vec<ListedHook> {
    // Not module_blocks.velt's (`super::super::module_hooks`): they are live once the program has
    // module state, also where std is loaded up front and holds their module in every program.
    // Nor the off-task hub's (`super::super::share_off::share_off_hooks`): live once the
    // program holds a promise.
    let blocks = velt_common::std_hooks::BLOCKS_MODULE_ENTRY;
    let share_off = velt_common::std_hooks::SHARE_OFF_MODULE_ENTRY;
    // Nor those of a method of `Object.prototype` called through an `any`: the call asks for them
    // (`note_object_method`), also where std is loaded up front. Those for a proxy are live where
    // the program calls one. Nor an array's methods few programs call through an `any`, each asked
    // for by a call that names it (`ask_list_method`).
    let [own, _, lists] = velt_common::std_hooks::OWN_MODULE_ENTRIES;
    // Nor those of the executor's jobs, which are live where the program asks for one
    // (`super::super::sched_lists::sched_job_hooks`).
    let job = |name| super::super::SCHED_JOBS.iter().any(|j| j.1 == name);
    let looked = HOOKS.iter().filter(|h| {
        h.lowered
            && h.constructs.is_empty()
            && h.module_entry != blocks
            && h.module_entry != share_off
            && h.module_entry != own
            && h.module_entry != lists
            // A panic in parts is WebAssembly's (`super::super::panic_parts`).
            && (cx.wasm32 || h.module_entry != PANIC_PARTS)
            && !job(h.qualified())
    });
    looked
        .filter_map(|h| {
            let name = h.qualified();
            let waits = h.fallback || super::super::RECORD_HOOKS.contains(&name);
            match cx.std_def(name) {
                Some(crate::ctx::Item::Def(d)) => Some((h, d, waits)),
                _ => None,
            }
        })
        .collect()
}

/// Std function `d`, if lowering looks it up by name (a helper of a module it looks into, or one
/// of `hooks`): live, or once live code has a value it takes ([`gate`]).
fn seed_named(cx: &mut Ctx, d: DefId, hooks: &FxHashSet<DefId>) {
    let Some(f) = named(cx, d, hooks) else {
        return;
    };
    match gate(cx, f) {
        gates if gates.is_empty() => _ = mark(cx, d),
        gates => cx.lazy.live.gated.push((d, gates)),
    }
}

/// Std function `d`, if lowering looks it up by name or it is one of `hooks` ([`seed_named`]).
fn named<'a, 'm>(
    cx: &'a Ctx<'m>,
    d: DefId,
    hooks: &FxHashSet<DefId>,
) -> Option<&'a crate::defs::FnInfo<'m>> {
    let DefInfo::Fn(f) = &cx.info[d.0 as usize] else {
        return None;
    };
    let m = &cx.modules[f.module];
    // A method or a static method is live with its type; a closure with its function.
    if !m.is_std
        || f.module == cx.root
        || f.owner.is_some()
        || !matches!(f.kind, FnKind::Free | FnKind::Static)
    {
        return None;
    }
    // A check by units has no lazy module table (`live::walk_units_program`).
    let named = match cx.lazy.modules.get(f.module).map(|m| &m.named) {
        Some(super::super::Named::All) => true,
        Some(super::super::Named::Helpers) => super::super::is_helper(&f.name),
        Some(super::super::Named::None) => false,
        None => match super::super::named_module(&m.path) {
            Some(true) => true,
            Some(false) => super::super::is_helper(&format!("{}::{}", m.path, f.name)),
            None => false,
        },
    };
    (named || hooks.contains(&d)).then_some(f)
}

/// What a function lowering calls by name takes or gives that only live code has: the
/// classes, structs and interfaces its signature mentions, or failing those, the kinds (an
/// array, a map, an `any`, a function) in it. Lowering calls `stableSort` for an array's
/// `sort()`, `uncaughtHeader` for an `Error` thrown, `anyArr_push` for an `any`, `classObject` to
/// print a class object (its result mentions `ClassMarker`). One that mentions an `any` as well
/// (`anyMap_forEach`, of a `Map` held as `any`) waits for both: a program with a `Map` and no `any` has
/// no use for it. Empty when it has only numbers,
/// strings and the like, or type parameters: always live. The functions of `velt/sync/epoch` take
/// nothing: lowering calls them for a reference held by an `Atomic` ([`Gate::RefAtomic`]), so
/// an `Atomic` of a number or a `bool` loads none of the reclaimer.
fn gate(cx: &Ctx, f: &crate::defs::FnInfo<'_>) -> Vec<Gate> {
    // The usual array gate would reach the encoders even for an any holding numbers.
    if f.name
        .rsplit("::")
        .next()
        .is_some_and(|n| n.starts_with(velt_common::std_hooks::Receiver::Bytes.prefix()))
    {
        return vec![Gate::Kind(HELD_BYTES), Gate::AndDynamic];
    }
    let sig = (f.this.iter().map(|t| t.ty))
        .chain(f.params.iter().map(|p| p.ty))
        .chain([f.ret]);
    let (mut heads, mut kinds, mut seen) = (vec![], vec![], FxHashSet::default());
    let mut todo: Vec<TyId> = sig.collect();
    while let Some(t) = todo.pop() {
        if !seen.insert(t) {
            continue;
        }
        let kind = cx.ty.kind(t);
        match kind {
            TyKind::Adt(d, _) => heads.push(Gate::Adt(*d)),
            TyKind::Dyn(d, _) if cx.dynamic(t).is_none() => heads.push(Gate::Iface(*d)),
            TyKind::Dyn(..) => kinds.push(Gate::Kind(DYNAMIC)),
            k if kind_bit(k) & GATE_KINDS != 0 => kinds.push(Gate::Kind(kind_bit(k))),
            _ => {}
        }
        match kind {
            // What it throws is no value it takes or gives: every function type says the one error
            // type (`TyTable::one_error`).
            TyKind::FnPtr { params, ret, .. } => todo.extend(params.iter().chain([ret])),
            TyKind::Promise(x, _) => todo.push(*x),
            k => todo.extend(crate::types::contents(k)),
        }
    }
    let module = &cx.modules[f.module].path;
    if module.starts_with(velt_common::std_module!(sync_epoch)) {
        heads.push(Gate::RefAtomic);
    }
    // Lowering calls what mentions an `any` for an `any`, whatever else it takes.
    let dynamic = kinds.iter().any(|k| matches!(k, Gate::Kind(DYNAMIC)));
    if dynamic && !heads.is_empty() {
        heads.push(Gate::AndDynamic);
    }
    match heads.is_empty() {
        true if dynamic => vec![Gate::Kind(DYNAMIC)],
        true => kinds,
        false => heads,
    }
}

/// Is `Adt(d, args)` an `Atomic` whose word may hold a reference, for which lowering calls
/// `velt/sync/epoch` (velt_vir `atomic_ref.rs`, `atomic_str.rs`)? Anything but a number or a
/// `bool` counts: a `shared<T>`, `shared<T> | null` or `string`, and a type parameter, which
/// generic code may make one of those.
pub(super) fn ref_atomic(cx: &Ctx, d: DefId, args: &[TyId]) -> bool {
    let [t] = args else {
        return false;
    };
    let scalar = matches!(
        cx.ty.kind(*t),
        TyKind::Int(_)
            | TyKind::Float(_)
            | TyKind::Bool
            | TyKind::Literal(
                hir::LitValue::Int(..) | hir::LitValue::Float(..) | hir::LitValue::Bool(_)
            )
    );
    !scalar && cx.prelude_adt("Atomic") == Some(d)
}

/// Drops, of the types `types[from..]` that walking `d` found, its own `Atomic<T>` when `d` is a
/// method of `Atomic` (live with the class, or every method once a member of an `any` is read):
/// its `T` is the `Atomic`'s parameter, which says nothing of what the `Atomic`s of live code
/// hold. Each of those has its type where it is made or passed. The class is live already.
pub(super) fn forget_own_atomic(cx: &Ctx, d: DefId, types: &mut Vec<TyId>, from: usize) {
    if types.len() <= from {
        return;
    }
    let atomic = cx.prelude_adt("Atomic");
    let own = |t: &TyId| match cx.ty.kind(*t) {
        TyKind::Adt(a, args) => {
            Some(*a) == atomic
                && matches!(args.as_slice(), [p] if matches!(cx.ty.kind(*p), TyKind::Param(_)))
        }
        _ => false,
    };
    // Asked first: few definitions have it among their types, and `d`'s record may not be decoded.
    if !types[from..].iter().any(own) {
        return;
    }
    let owner = match &cx.info[d.0 as usize] {
        DefInfo::Fn(f) => f.owner,
        _ => None,
    };
    if owner.is_none() || owner != atomic {
        return;
    }
    let found = types.split_off(from);
    types.extend(found.into_iter().filter(|t| !own(t)));
}

/// The bit of a kind of type an implementation may be for, other than a class or struct (0 for
/// the others).
pub(super) fn kind_bit(kind: &TyKind) -> u32 {
    match kind {
        TyKind::Int(it) | TyKind::Literal(hir::LitValue::Int(it, _)) => 1 << (*it as u32 % 16),
        TyKind::Float(_) | TyKind::Literal(hir::LitValue::Float(..)) => 1 << 16,
        TyKind::Bool | TyKind::Literal(hir::LitValue::Bool(_)) => 1 << 17,
        TyKind::Str | TyKind::Literal(hir::LitValue::Str(_)) => 1 << 18,
        TyKind::Symbol => 1 << 19,
        TyKind::Simd(_) => 1 << 20,
        TyKind::Array(_) => 1 << 21,
        TyKind::Map(..) => 1 << 22,
        TyKind::Dyn(..) => 1 << 27,
        TyKind::Promise(..) => 1 << 24,
        TyKind::Tuple(_) => 1 << 25,
        TyKind::FnPtr { .. } | TyKind::Closure(_) => 1 << 26,
        _ => 0,
    }
}

/// The kinds of [`kind_bit`] that gate a root ([`gate`]): values lowering does not make up.
const GATE_KINDS: u32 = (1 << 21) | (1 << 22) | DYNAMIC | (1 << 24) | (1 << 25) | (1 << 26);

/// The bit of a dynamic type (`any`, `unknown`, `object`, `Function`) among [`kind_bit`]'s.
pub(super) const DYNAMIC: u32 = 1 << 23;

/// A byte array among the types boxed or compared through `any`, including nested elements.
pub(super) const HELD_BYTES: u32 = 1 << 28;
