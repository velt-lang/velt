//! The live walk of a check by units ([`super`]; #2943): all of std is checked
//! already, so the walk only finds the definitions lazy std would have checked for the program,
//! and the modules it would have loaded.

use rustc_hash::FxHashSet;

use super::roots::{seed_units, seed_units_named};
use super::{fn_module, mark, Live};
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::DefId;

/// The definitions of a check by units, by lazy std's live
/// walk from its own roots ([`super::seed`]: the program's code, the module slots, the helpers
/// lowering looks up by name) and the hooks its constructs demand; all of std is checked already,
/// so nothing is checked here. [`super::demanded`] then gives those hooks only.
pub(crate) fn walk_units_program(cx: &mut Ctx, entry: Option<DefId>) -> FxHashSet<DefId> {
    cx.lazy.live = Live {
        units: true,
        ..Live::default()
    };
    let base = program_base(cx) as usize;
    cx.lazy.subclasses.clear();
    note_subclasses(cx, base);
    if let Some(e) = entry {
        mark(cx, e);
    }
    // Lazy std loads part of std ([`units_loaded_modules`]) and seeds the by-name functions of
    // what it loaded; a module live code reaches into is loaded then too (`Ctx::demand_std`).
    let loaded = units_loaded_modules(cx);
    cx.lazy.live.units_loaded = loaded.clone();
    for hook in cx.lazy.asked_hooks.clone() {
        super::constructs::mark_hook(cx, hook);
    }
    note_std_subclasses(cx, &loaded);
    // The module state of the modules loaded: a std module lazy std does not load has none
    // (`module_state::build` keeps the live slots). A std module that is only imported by one of
    // them, with no live code of its own, has state nothing can read: none here, where a
    // whole-program check initializes it.
    mark_slots(cx, &loaded);
    seed_units(cx, base, &loaded);
    super::own_json::own_json_root(cx, base);
    super::super::units_restart(cx);
    walk_units_on(cx, loaded)
}

/// [`walk_units_program`] gone on from the state of an earlier walk (in `cx.lazy`), which saw
/// the definitions below `from`: the definitions added since are seeded as that walk seeded the
/// program's, and the walk runs to its end again. Lazy std's walk only adds to what is live,
/// so this ends where a walk from the roots would (`VELT_UNITS_WALK_CHECK` compares them).
fn walk_units_more(cx: &mut Ctx, from: usize) -> FxHashSet<DefId> {
    note_subclasses(cx, from.max(program_base(cx) as usize));
    // The modules added since (generated code) and what they import are loaded as a walk from
    // the roots would load them ([`units_loaded_modules`]).
    let mut loaded = cx.lazy.live.units_loaded.clone();
    let now = units_loaded_modules(cx);
    loaded.resize(now.len(), false);
    let new: Vec<bool> = (now.iter().zip(&loaded)).map(|(&n, &l)| n && !l).collect();
    for (l, n) in loaded.iter_mut().zip(&now) {
        *l |= n;
    }
    cx.lazy.live.units_loaded = loaded.clone();
    // A module slot or C export added since, of a loaded module.
    mark_slots(cx, &loaded);
    super::roots::seed_units_from(cx, from.max(program_base(cx) as usize));
    super::own_json::own_json_root(cx, from.max(program_base(cx) as usize));
    if new.contains(&true) {
        units_loaded_more(cx, &loaded, &new);
        seed_units_named(cx, program_base(cx) as usize, &new);
    }
    walk_units_on(cx, loaded)
}

/// The program's build erased its types (`crate::readonly::erase`): makes live in the walk kept
/// what the types it met are now, and those definitions of the program ([`units_live_set`]).
/// std's `ErrorOptions` is the object type `{ cause?: unknown }` in every body read from then on,
/// while the walk met it by its first name.
pub(crate) fn types_erased(cx: &mut Ctx) {
    let Some(mut walked) = cx.units_walk.state.take() else {
        return;
    };
    std::mem::swap(&mut cx.lazy, &mut *walked.lazy);
    let mut met: Vec<crate::hir::TyId> = cx.lazy.live.types.iter().copied().collect();
    met.sort_unstable();
    let before = (cx.lazy.live.adts.clone(), cx.lazy.live.todo.len());
    let erased = met.into_iter().map(|t| cx.erase_type(t)).collect();
    super::live_types(cx, erased);
    let new: Vec<DefId> = (cx.lazy.live.adts.difference(&before.0).copied()).collect();
    let more_code = cx.lazy.live.todo.len() != before.1;
    std::mem::swap(&mut cx.lazy, &mut *walked.lazy);
    cx.units_walk.state = Some(walked);
    // Code only the new names reach is for the next walk to find.
    if more_code {
        cx.lazy.units_live_memo = None;
        return;
    }
    let base = program_base(cx);
    let Some((defs, info, set)) = &mut cx.lazy.units_live_memo else {
        return;
    };
    set.extend(new.iter().copied());
    if let Some((key, std_defs)) = &mut cx.units_walk.defs {
        std_defs.extend(new.iter().filter(|d| d.0 < base).map(|d| d.0 as usize));
        std_defs.sort_unstable();
        std_defs.dedup();
        *key = (*defs, *info, set.len());
    }
    if walk_check() {
        check_erased(cx);
    }
}

/// [`walk_check`]: the program's definitions once its types are erased, which a pass that asks
/// before any is added gets without a walk, have every type a walk from the roots finds.
fn check_erased(cx: &mut Ctx) {
    let saved = cx.lazy.clone();
    let fresh = walk_units_program(cx, None);
    cx.lazy = saved;
    let set = cx.lazy.units_live_memo.as_ref().map(|(_, _, set)| set);
    let missing: Vec<&str> = (fresh.iter())
        .filter(|d| set.is_some_and(|s| !s.contains(d)))
        .filter_map(|&d| cx.adt(d).map(|a| a.qual_name.as_str()))
        .collect();
    assert!(
        missing.is_empty(),
        "ICE: the units walk doesn't have the erased types {missing:?}"
    );
}

/// Notes the subclasses among the program's definitions from `from` on (`Lazy::subclasses`, which
/// lazy std fills as it plans the check): live with their base, as what a value of its type may be.
/// Not std's: most are of modules the program doesn't load ([`note_std_subclasses`]).
fn note_subclasses(cx: &mut Ctx, from: usize) {
    for i in from..cx.info.len() {
        let DefInfo::Adt(a) = &cx.info[i] else {
            continue;
        };
        let base = match a.base.map(|b| cx.ty.kind(b)) {
            Some(crate::hir::TyKind::Adt(b, _)) if !cx.modules[a.module].is_std => *b,
            _ => continue,
        };
        let subclasses = cx.lazy.subclasses.entry(base).or_default();
        subclasses.push(DefId(i as u32));
    }
}

/// Notes std's subclasses in the `new` modules the walk loaded, as [`note_subclasses`] does the
/// program's: `DOMException` is live with `Error` in a program that loads its module, whose
/// members the glue of an `Error` held as `any` asks each subclass for. Gives those
/// whose base is live already, which the walk is past.
fn note_std_subclasses(cx: &mut Ctx, new: &[bool]) -> Vec<DefId> {
    let mut late = vec![];
    for (base, subclasses) in &cx.unit_sums.subclasses {
        let of_new = (subclasses.iter().copied()).filter(|s| {
            (cx.unit_sums.places.get(s.0 as usize))
                .is_some_and(|p| new.get(p.1 as usize).copied().unwrap_or(false))
        });
        let of_new: Vec<DefId> = of_new.collect();
        if of_new.is_empty() {
            continue;
        }
        if cx.lazy.live.adts.contains(base) {
            late.extend(&of_new);
        }
        let noted = cx.lazy.subclasses.entry(*base).or_default();
        noted.extend(of_new);
    }
    late.sort();
    late
}

/// The loop of [`walk_units_program`] from its seeds, with the modules `loaded` so far.
fn walk_units_on(cx: &mut Ctx, mut loaded: Vec<bool>) -> FxHashSet<DefId> {
    let base = program_base(cx) as usize;
    let mut thrown = FxHashSet::default();
    // Lazy std's loop: the walk, the hooks the constructs demand, and those that wait for what
    // the program does (the executor's, the record and number-text hooks, C's exports).
    loop {
        super::super::reach(cx);
        // The std code reached reads members of an `any`: every method of a live class is live.
        if reaches_members(cx) {
            cx.note_dyn_members(None);
            continue;
        }
        if mark_thrown(cx, &mut thrown) {
            continue;
        }
        // What std's generators wrote (`<generated>/std/…`, not a root: std's unit generates for
        // std's own declarations too) is live where its generated function is: the program's
        // `JSON.parse<T>` calls std's generated function, whose instance's body is the reader.
        if mark_generated(cx) {
            continue;
        }
        let mut new = vec![false; loaded.len()];
        let mut any = false;
        let live: Vec<DefId> = cx.lazy.live.live.iter().copied().collect();
        for d in live {
            // A hook an object defines: its module is not the program's.
            if cx.entries.get(&d) == Some(&crate::hir::Entry::Hook) {
                continue;
            }
            let module = match &cx.info[d.0 as usize] {
                DefInfo::Fn(f) => f.module,
                DefInfo::Global(g) => g.module,
                DefInfo::Adt(a) => a.module,
                _ => continue,
            };
            if module < loaded.len() && !loaded[module] {
                (loaded[module], new[module], any) = (true, true, true);
            }
        }
        // What those import, transitively, as the loader loads it: lazy std seeds the hooks and
        // the by-name functions of those modules too (`process::stdoutWritten`, which lowering
        // calls for every `console.log`, is in a module the prelude imports through another).
        if !any {
            let closure = import_closure(cx, &loaded);
            for (m, &c) in closure.iter().enumerate().take(loaded.len()) {
                if c && !loaded[m] {
                    (loaded[m], new[m], any) = (true, true, true);
                }
            }
        }
        if !any {
            break;
        }
        units_loaded_more(cx, &loaded, &new);
        seed_units_named(cx, base, &new);
        mark_slots(cx, &new);
    }
    // The program's definitions are also the classes, structs and interfaces live code has
    // values of: the passes that build the program (readonly erasure writing the solved error
    // sets into field types, the layouts) read their definitions.
    let mut live = cx.lazy.live.live.clone();
    live.extend(cx.lazy.live.adts.iter().copied());
    live.extend(cx.lazy.live.ifaces.iter().copied());
    if let Some(v) = std::env::var_os("VELT_UNITS_REACH_STATS") {
        eprintln!(
            "velt-units: live walk: {} defs of {}",
            live.len(),
            cx.info.len()
        );
        // `2`: the live std definitions per module, most first.
        if v == "2" {
            let mut per: rustc_hash::FxHashMap<&str, usize> = Default::default();
            for d in &live {
                let m = match &cx.info[d.0 as usize] {
                    DefInfo::Fn(f) => f.module,
                    DefInfo::Global(g) => g.module,
                    DefInfo::Adt(a) => a.module,
                    _ => continue,
                };
                *per.entry(cx.modules[m].path.as_str()).or_default() += 1;
            }
            let mut per: Vec<_> = per.into_iter().collect();
            per.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
            for (m, n) in per {
                eprintln!("velt-units:   {n:5} {m}");
            }
        }
    }
    live
}

/// Does the walk reach std code that reads a member of an `any`, in a program whose own code was
/// not found to (`AnyDefs::members`)? The program has the member slots then, and what is live
/// the methods they list.
fn reaches_members(cx: &Ctx) -> bool {
    let live = &cx.lazy.live;
    walk_base(cx).is_some()
        && cx.any.is_some_and(|a| !a.members)
        && (cx.unit_sums.member_readers)
            .any(|d| live.live.contains(&d) && !live.waiting.contains(&d))
}

/// In a walk of std's unit, is `t` a std class of a module the walk has not loaded? Std's unit
/// holds velt/math whatever the program does: `BigInt` is live for the program once the walk
/// loads its module, as lazy std loads it.
pub(super) fn unloaded_type(cx: &Ctx, t: crate::hir::TyId) -> bool {
    if !cx.lazy.live.units {
        return false;
    }
    let module = match cx.ty.kind(t) {
        crate::hir::TyKind::Adt(d, _) => match &cx.info[d.0 as usize] {
            DefInfo::Adt(a) => a.module,
            _ => return false,
        },
        _ => return false,
    };
    !(cx.lazy.live.units_loaded.get(module).copied()).unwrap_or(true)
}

/// With `VELT_UNITS_REACH_STATS` set, print the constructs the hooks demanded are for: those of
/// the live code, or in a check by units, of the code lazy std would have checked.
pub(super) fn print_constructs(cx: &mut Ctx) {
    if std::env::var_os("VELT_UNITS_REACH_STATS").is_none() {
        return;
    }
    if cx.units {
        units_live_set(cx);
    }
    let present = match cx.units {
        true => cx.lazy.units_live_constructs,
        false => cx.lazy.live.present,
    };
    let names: Vec<&str> = (velt_common::std_hooks::Construct::ALL.iter())
        .filter(|c| present & c.bit() != 0)
        .map(|c| c.name())
        .collect();
    eprintln!("velt-units: constructs present: {}", names.join(", "));
}

/// Mark what reporting the errors live functions throw needs, with those in `seen` seen already:
/// the types' classes, and the formatting hooks. Lazy std learns of those inference finds in a
/// round of its own (`constructs::too_late`); here the program's build walks again
/// ([`walk_throws`]). Whether any was new.
fn mark_thrown(cx: &mut Ctx, seen: &mut FxHashSet<crate::hir::TyId>) -> bool {
    let live: Vec<DefId> = cx.lazy.live.live.iter().copied().collect();
    let mut thrown: Vec<crate::hir::TyId> = (live.into_iter())
        .filter(|d| matches!(cx.info[d.0 as usize], DefInfo::Fn(_)))
        .filter_map(|d| cx.fn_throws(d))
        .filter(|&t| seen.insert(t))
        .collect();
    thrown.sort();
    // A union's value is one of its members.
    for i in 0..thrown.len() {
        thrown.extend(cx.union_members(thrown[i]).into_iter().flatten());
    }
    let before = (cx.lazy.live.adts.len(), cx.lazy.live.present);
    for &t in &thrown {
        let bit = super::constructs::format_bit(cx, t);
        cx.lazy.live.present |= bit;
    }
    super::live_types(cx, thrown);
    before != (cx.lazy.live.adts.len(), cx.lazy.live.present)
}

/// At the start of the program's build, find the std code it has ([`units_live_set`]) again,
/// with what inference found its functions to throw.
pub(crate) fn walk_throws(cx: &mut Ctx) {
    if walk_base(cx).is_some() {
        cx.lazy.units_live_memo = None;
        units_live_set(cx);
    }
    cx.units_walk.building = true;
}

/// Mark the bodies of the generated functions' instances (`Binding::bound`) whose generated
/// function is live: whether any was new.
fn mark_generated(cx: &mut Ctx) -> bool {
    let bodies: Vec<DefId> = (cx.gen.binding.bound.iter())
        .filter(|((g, _), body)| cx.lazy.live.live.contains(g) && !cx.lazy.live.live.contains(body))
        .map(|(_, body)| *body)
        .collect();
    let mut any = false;
    for d in bodies {
        any |= mark(cx, d);
    }
    any
}

/// Mark the module slots and the C exports of the modules `of` holds (by module index): what a
/// loaded module runs or offers whether or not code calls it, as lazy std seeds them. Std's slots
/// are its unit's (`Summaries::slots`); the program's own order (`Ctx::module_slots`, made after
/// the first walks) has only those of the std it links, so it gives the program's.
fn mark_slots(cx: &mut Ctx, of: &[bool]) {
    let in_of = |m: usize| of.get(m).copied().unwrap_or(true);
    let base = program_base(cx);
    let own = cx.module_slots.iter().filter(|d| d.0 >= base);
    // A slot made for a value of std's (`Objects::class_values`) is in a std module though the
    // program's code made it: live with the code that reads it.
    let value = |d: &DefId| cx.objects.class_values.iter().any(|(_, g)| g == d);
    // Lowering initializes a slot whether or not code reads it: a check nothing lowers has std's
    // where its code reads them (`roots::seed`), and in the set the walk gives (`add_slots`).
    let lowers = crate::body::lazy_std::lowers(cx);
    let slots = cx.unit_sums.slots.iter().filter(|_| lowers);
    let mut found: Vec<DefId> = slots
        .chain(own.filter(|d| !value(d)))
        .filter(|&&d| cx.global(d).is_some_and(|g| in_of(g.module)))
        .copied()
        .collect();
    let mut exported: FxHashSet<DefId> = (cx.c_exports.iter())
        .map(|e| e.def)
        .filter(|&d| fn_module(cx, d).is_some_and(in_of) && !crate::std_known::unseen(cx, d))
        .collect();
    crate::entries::leave_exports(cx, &mut exported);
    let from = found.len();
    found.extend(exported);
    found[from..].sort_unstable();
    for d in found {
        mark(cx, d);
    }
}

/// What lazy std would have checked of std's unit for this program
/// ([`walk_units_program`]), for the analyses whose answer depends on the std code a program
/// has (lazy std's: the code it checked), leaving the check's state as it was.
pub(crate) fn units_live_set(cx: &mut Ctx) -> FxHashSet<DefId> {
    // The passes that ask (generated code's demand, local async, `any`'s members) ask after the
    // bodies are checked: the walk's answer changes only with definitions added since
    // (`Lazy::units_live_memo`).
    let sizes = (cx.defs.len(), cx.info.len());
    if let Some((defs, info, set)) = &cx.lazy.units_live_memo {
        if (*defs, *info) == sizes {
            return set.clone();
        }
    }
    let set = walk_units_live_set(cx);
    let base = program_base(cx);
    let mut std_defs: Vec<usize> = (set.iter())
        .filter(|d| d.0 < base)
        .map(|d| d.0 as usize)
        .collect();
    std_defs.sort_unstable();
    cx.units_walk.defs = Some(((sizes.0, sizes.1, set.len()), std_defs));
    cx.lazy.units_live_memo = Some((sizes.0, sizes.1, set.clone()));
    set
}

/// The units walk leaves the bodies `held` unread, though live, until they are checked for the
/// program ([`walk_bodies_again`]) or no longer held.
pub(crate) fn hold_bodies(cx: &mut Ctx, held: FxHashSet<DefId>) {
    cx.units_walk.held = held;
}

/// The bodies `checked` were checked, or checked again with more in them: the next
/// [`units_live_set`] goes on from where the last one ended, and reads those it reached.
pub(crate) fn walk_bodies_again(cx: &mut Ctx, checked: Vec<DefId>) {
    let walk = &mut cx.units_walk;
    for d in &checked {
        walk.held.remove(d);
    }
    if let Some(w) = &mut walk.state {
        let live = &mut w.lazy.live;
        for d in checked {
            if live.live.contains(&d) && !live.todo.contains(&d) {
                live.todo.push(d);
            }
        }
    }
    cx.lazy.units_live_memo = None;
}

/// The next [`units_live_set`] walks from the roots: a body the last one read changed.
pub(crate) fn forget_walk(cx: &mut Ctx) {
    cx.units_walk.state = None;
    cx.lazy.units_live_memo = None;
}

/// Before an analysis whose answer depends on the std code a program has asks [`walks`]: in the
/// app's stage of a check by units, find that code ([`units_live_set`]).
pub(crate) fn prepare_walk(cx: &mut Ctx) {
    if walk_base(cx).is_some() {
        units_live_set(cx);
    }
}

/// Does an analysis whose answer depends on the std code a program has read definition `d`'s
/// body? In the app's stage of a check by units std's unit holds all of std, of which only what
/// lazy std would have checked is the program's ([`units_live_set`], found by
/// [`prepare_walk`]); otherwise every body the check has.
pub(crate) fn walks(cx: &Ctx, d: DefId) -> bool {
    walk_base(cx).is_none_or(|base| {
        d.0 >= base
            || (cx.lazy.units_live_memo.as_ref()).is_none_or(|(_, _, live)| live.contains(&d))
    })
}

/// Where the program's definitions start for the live walk of a check by units: std's unit ends
/// at `Ctx::unit_base` in the app's stage. In a check of both units in one context the passes
/// after the bodies check std's own code too, so all of it is theirs; an analysis whose answer
/// is the program's ([`program_walk`]) takes std to end at `Ctx::both_std_end` (#5128). `None`
/// in any other check: every body there is the program's.
pub(crate) fn walk_base(cx: &Ctx) -> Option<u32> {
    match cx.units_stage {
        crate::units::Stage::App => Some(cx.unit_base),
        crate::units::Stage::Both if cx.program_walk && cx.both_std_end > 0 => {
            Some(cx.both_std_end)
        }
        _ => None,
    }
}

/// Runs `f`, a pass that also decides something of std's own code (the closures it marks), and
/// reports what the program's code does: in a check of both units in one context, over all of std
/// first with its reports dropped (std's own, as the app's stage of `VELT_UNITS=2` has them from
/// std's stage), then over the std code the program has ([`program_walk`], #5128). What the
/// first pass's reporting changes besides the reports (what it took to report and noted as
/// reported) is kept by `save` before it and put back by `restore` after it, so the program's
/// pass reports as if it were the only one.
pub(crate) fn std_then_program<S>(
    cx: &mut Ctx,
    f: fn(&mut Ctx),
    save: fn(&mut Ctx) -> S,
    restore: fn(&mut Ctx, S),
) {
    if cx.units && cx.units_stage == crate::units::Stage::Both && cx.both_std_end > 0 {
        let reported = cx.diags.len();
        let kept = save(cx);
        f(cx);
        cx.diags.truncate(reported);
        restore(cx, kept);
    }
    program_walk(cx, f);
}

/// Runs `f`, an analysis whose answer depends on the std code the program has, with the live
/// walk applying to it in a check of both units in one context too ([`walk_base`]): there it
/// sees what lazy std would have loaded for the program, as in the app's stage, not all of std.
pub(crate) fn program_walk<T>(cx: &mut Ctx, f: impl FnOnce(&mut Ctx) -> T) -> T {
    let both = cx.units && cx.units_stage == crate::units::Stage::Both && cx.both_std_end > 0;
    let before = cx.program_walk;
    if both {
        cx.program_walk = true;
        // The walk's memo is the program's: none from a pass that saw all of std.
        forget_walk(cx);
    }
    let out = f(cx);
    if both {
        cx.program_walk = before;
        forget_walk(cx);
    }
    out
}

/// Runs `f`, which asks what live code does (`Lazy::live`), such as which types it converts an `any`
/// to: in a check by units, with the state the program's walk ended in, as the check's own has
/// nothing of it ([`units_live_set`]).
pub(super) fn as_walked<T>(cx: &mut Ctx, f: impl FnOnce(&mut Ctx) -> T) -> T {
    if !cx.units || cx.units_stage == crate::units::Stage::Std {
        return f(cx);
    }
    program_walk(cx, |cx| {
        if walk_base(cx).is_none() {
            return f(cx);
        }
        units_live_set(cx);
        let Some(mut walked) = cx.units_walk.state.as_ref().map(|w| w.lazy.clone()) else {
            return f(cx);
        };
        // What the walk reached, for `f` to ask ([`walks`]).
        walked.units_live_memo = cx.lazy.units_live_memo.clone();
        let saved = std::mem::replace(&mut cx.lazy, *walked);
        let out = f(cx);
        cx.lazy = saved;
        out
    })
}

/// [`walk_base`], or `Ctx::unit_base` where there is none.
fn program_base(cx: &Ctx) -> u32 {
    walk_base(cx).unwrap_or(cx.unit_base)
}

/// Definitions by their kind, with their modules ([`UnitsWalk::by_kind`]).
pub(in crate::body::lazy_std) type ByKind = [Vec<(u32, u32)>; 8];

/// The last units walk ([`units_live_set`], `Ctx::units_walk`).
#[derive(Clone, Default)]
pub(crate) struct UnitsWalk {
    /// Its state: the next walk goes on from it over the definitions added since, instead of
    /// walking again from the roots.
    pub(in crate::body::lazy_std) state: Option<UnitsWalked>,
    /// Bodies the walk doesn't read yet ([`hold_bodies`]).
    pub(super) held: FxHashSet<DefId>,
    /// The unit's definitions of each kind (`units::kind`), each with its module, told once
    /// (`super::super::defs_of`).
    pub(in crate::body::lazy_std) by_kind: std::cell::OnceCell<ByKind>,
    /// How many modules were looked through for a `cause` and whether one names it
    /// (`class_methods::note_cause_again`).
    pub(super) cause_seen: (usize, bool),
    /// Per module, so far: does every program that holds it load it ([`import_closure`])?
    starts: Vec<bool>,
    /// What [`import_closure`] was last asked, with its answer: the modules there were and those
    /// reached.
    closure: Option<(Vec<bool>, Vec<bool>)>,
    /// The std definitions of its set (`Lazy::units_live_memo`), in order, with that memo's sizes
    /// and set length: the passes over every definition that ask `lazy_std::walked` read this list
    /// instead of asking the set of each definition.
    pub(in crate::body::lazy_std) defs: Option<((usize, usize, usize), Vec<usize>)>,
    /// The program's build has begun ([`walk_throws`]): it puts stubs for the functions the
    /// program doesn't reach and gives types their erased names, so a walk from the roots may
    /// find less than one that went on ([`check_same`]).
    building: bool,
}

/// The state a units walk ended in, which the next one goes on from.
#[derive(Clone)]
pub(crate) struct UnitsWalked {
    /// Lazy std's state at the walk's end.
    pub(super) lazy: Box<super::super::Lazy>,
    /// How many definition records there were: the walk saw those below it.
    seen: usize,
}

/// [`units_live_set`]'s walk: from the roots the first time in a context, after that going on
/// from where the last one ended ([`walk_units_more`]).
fn walk_units_live_set(cx: &mut Ctx) -> FxHashSet<DefId> {
    let saved = cx.lazy.clone();
    let mut set = match cx.units_walk.state.take() {
        Some(w) => {
            cx.lazy = *w.lazy;
            let more = walk_units_more(cx, w.seen);
            if walk_check() {
                let after = cx.lazy.clone();
                cx.lazy = saved.clone();
                let fresh = walk_units_program(cx, None);
                check_same(cx, &more, &fresh, &after);
                cx.lazy = after;
            }
            more
        }
        None => walk_units_program(cx, None),
    };
    while crate::entries::conflict(cx, &set) {
        set = walk_units_program(cx, None);
    }
    cx.units_walk.state = Some(UnitsWalked {
        lazy: Box::new(cx.lazy.clone()),
        seen: cx.info.len(),
    });
    // A hook waiting for what the program does (a record hook, a float hook, a fallback) that
    // nothing needed: lazy std leaves it unchecked, so its code is not the program's.
    let needed = |cx: &Ctx, d: &DefId| {
        let is = |h: &str| cx.prelude_fn(h) == Some(*d);
        let mut float = velt_common::std_hooks::on_demand(velt_common::std_hooks::ON_DEMAND_FLOAT);
        cx.lazy.record_hooks && super::super::RECORD_HOOKS.iter().any(|h| is(h))
            || cx.lazy.float_text && float.any(|h| is(&h))
    };
    let waiting: Vec<DefId> = (cx.lazy.live.waiting.iter())
        .filter(|d| !needed(cx, d))
        .copied()
        .collect();
    for d in waiting {
        set.remove(&d);
    }
    // What the prebuilt objects define is declared: no code of the program's.
    cx.entries.retain(|d, _| set.contains(d));
    set.retain(|d| !cx.entries.contains_key(d));
    let constructs = cx.lazy.live.present;
    let loaded = std::mem::take(&mut cx.lazy.live.units_loaded);
    cx.lazy = saved;
    cx.lazy.units_live_constructs = constructs;
    // The modules whose definitions a build with std loaded on demand has: those the program,
    // the prelude and the modules live code reached into (a demanded hook's among them) import,
    // transitively (the loader's).
    cx.lazy.units_loaded_memo = import_closure(cx, &loaded);
    if !crate::body::lazy_std::lowers(cx) {
        add_slots(cx, &mut set);
    }
    set
}

/// Adds the module slots of std's modules the program loads to `set`, what the walk of a check
/// nothing lowers found: it doesn't go through what their initializers call, as a whole-program
/// check doesn't, but they are the program's, checked with their modules whether or not code
/// reads them. The passes ask whether the program has module state (`module_state::has_state`)
/// and look at every initializer.
fn add_slots(cx: &Ctx, set: &mut FxHashSet<DefId>) {
    let loaded = |d: &&DefId| {
        let place = cx.unit_sums.places.get(d.0 as usize);
        place.is_some_and(|(_, m)| cx.lazy.units_loaded_memo.get(m as usize) == Some(&true))
    };
    let base = program_base(cx);
    set.extend(
        cx.unit_sums
            .slots
            .iter()
            .filter(|d| d.0 < base)
            .filter(loaded),
    );
}

/// `VELT_UNITS_WALK_CHECK`: every units walk that goes on from an earlier one is compared with a
/// walk from the roots, and a difference is an internal error.
fn walk_check() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VELT_UNITS_WALK_CHECK").is_some_and(|v| v != "0"))
}

/// [`walk_check`]: the walk that went on found `more` and ended in `after`; the walk from the
/// roots found `fresh` and ended in `cx.lazy`. The two are the same until the program's build
/// (`UnitsWalk::building`), and the first has all of the second from then on.
fn check_same(
    cx: &Ctx,
    more: &FxHashSet<DefId>,
    fresh: &FxHashSet<DefId>,
    after: &super::super::Lazy,
) {
    let name = |d: &DefId| match &cx.info[d.0 as usize] {
        DefInfo::Fn(f) => f.name.clone(),
        DefInfo::Global(g) => format!("{}#{}", g.qual_name, d.0),
        DefInfo::Adt(a) => format!("{}#{}", a.qual_name, d.0),
        DefInfo::Iface(i) => format!("{}#{}", i.name, d.0),
        DefInfo::Enum(e) => format!("{}#{}", e.name, d.0),
    };
    let only = |a: &FxHashSet<DefId>, b: &FxHashSet<DefId>| {
        let mut v: Vec<String> = a.difference(b).map(name).collect();
        v.sort();
        v.truncate(20);
        v
    };
    // The app's own types are the program's whether or not a walk finds them, and building the
    // program gives some another (`readonly::erase`, `layout_merge`): a walk that went on has
    // both.
    let own_type = |d: &DefId| {
        d.0 >= program_base(cx)
            && !matches!(&cx.info[d.0 as usize], DefInfo::Fn(_) | DefInfo::Global(_))
    };
    let std_and_code = |set: &FxHashSet<DefId>| -> FxHashSet<DefId> {
        set.iter().filter(|d| !own_type(d)).copied().collect()
    };
    let (f, a) = (&cx.lazy.live, &after.live);
    let (more_code, fresh_code) = (std_and_code(more), std_and_code(fresh));
    let loaded_too = |m: usize| a.units_loaded.get(m).copied().unwrap_or(false);
    // Once the build has begun the walk that went on lacks nothing; before, it has no more either.
    let same = fresh_code.is_subset(&more_code)
        && f.present & !a.present == 0
        && (f.units_loaded.iter().enumerate()).all(|(m, &l)| !l || loaded_too(m))
        && f.waiting == a.waiting
        && (cx.units_walk.building
            || more_code.len() == fresh_code.len()
                && f.present == a.present
                && f.units_loaded == a.units_loaded);
    assert!(
        same,
        "ICE: a units walk that went on differs from one from the roots: only on {:?}, only \
         fresh {:?}, constructs {:x}/{:x}, loaded same {}, waiting same {}",
        only(more, fresh),
        only(fresh, more),
        a.present,
        f.present,
        f.units_loaded == a.units_loaded,
        f.waiting == a.waiting,
    );
}

/// The modules the program's modules, the prelude's, those lowering calls into by name
/// (`super::super::called_by_name`) and the `reached` ones import, transitively: what the loader
/// loads when std is loaded on demand, by module index.
fn import_closure(cx: &mut Ctx, reached: &[bool]) -> Vec<bool> {
    let n = cx.modules.len();
    for m in cx.units_walk.starts.len()..n {
        let module = &cx.modules[m];
        let starts = !module.is_std
            || m == cx.root
            || in_prelude(module)
            || (!module.extra && super::super::called_by_name(&module.path));
        cx.units_walk.starts.push(starts);
    }
    if let Some((asked, answer)) = &cx.units_walk.closure {
        if asked == reached && answer.len() == n {
            return answer.clone();
        }
    }
    let answer = import_closure_of(cx, reached);
    cx.units_walk.closure = Some((reached.to_vec(), answer.clone()));
    answer
}

/// [`import_closure`], worked out.
fn import_closure_of(cx: &Ctx, reached: &[bool]) -> Vec<bool> {
    let n = cx.modules.len();
    let mut seen = vec![false; n];
    let mut todo: Vec<usize> = (0..n)
        .filter(|&m| cx.units_walk.starts[m] || reached.get(m).copied().unwrap_or(false))
        .collect();
    // A check that loaded all of std where no unit on disk served it: the specifiers the
    // program's own load resolved, and for a std module that load didn't have, the imports std's
    // unit keeps (as a stub's are), resolved over these modules.
    let program_load = crate::units::program_load();
    let kept: Vec<Vec<usize>> = match &program_load {
        Some(_) => {
            let mut by_path: rustc_hash::FxHashMap<&str, usize> = Default::default();
            for (i, m) in cx.modules.iter().enumerate() {
                by_path.entry(m.path.as_str()).or_insert(i);
            }
            (crate::units::imports::of_modules(&cx.modules).iter())
                .map(|i| {
                    (i.iter())
                        .filter_map(|(_, p, _)| by_path.get(p.as_str()).copied())
                        .collect()
                })
                .collect()
        }
        None => vec![],
    };
    while let Some(m) = todo.pop() {
        if std::mem::replace(&mut seen[m], true) {
            continue;
        }
        let module = &cx.modules[m];
        if let (Some(load), true) = (&program_load, module.is_std) {
            let targets: Vec<usize> = match load.get(&module.path) {
                Some(specs) => (cx.import_targets.get(m).into_iter().flatten())
                    .filter(|(spec, _)| specs.iter().any(|s| s == *spec))
                    .map(|(_, &t)| t)
                    .collect(),
                None => kept.get(m).cloned().unwrap_or_default(),
            };
            todo.extend(targets.into_iter().filter(|&t| t < n && !seen[t]));
            continue;
        }
        // A module this load loaded imports what the loader resolved of it: a re-export that
        // nothing asked a name of is left out (`SourceModule::imports`). The targets std's unit
        // kept for it name every import its source has (`units::imports`), and fill in only for a
        // stub, which has none of its own: else a check with std's unit from disk loads more
        // than one that made the unit (#2943).
        let stub = module.is_std && module.ast.items.is_empty();
        let targets = (cx.import_targets.get(m).into_iter().flatten())
            .filter(|(spec, _)| stub || module.imports.iter().any(|(s, _)| s == *spec))
            .map(|(_, &t)| t);
        todo.extend(targets.filter(|&t| t < n && !seen[t]));
    }
    seen
}

/// The modules lazy std loads before the check demands more: the program's,
/// the std modules a program module imports directly, the prelude's (`std/prelude/…`), and the
/// hooks' modules it loads with the prelude whose functions lowering calls by name with nothing
/// of them in the program: the allocator's, and the methods of a value held as `any`
/// (`velt_common::std_hooks::any_methods`). In a check that expects views, also the global
/// module of `Proxy`, which a whole-program check demands then (`object_view_demand::
/// demand_proxy`): its slot makes the class live, and with it the view maker `[PROXY_VIEW]` and
/// the traps lowering calls by name (`[PROXY_GET]`, …); without it a build by units lowered a
/// cast that makes a view with no view maker and was refused.
pub(crate) fn units_loaded_modules(cx: &Ctx) -> Vec<bool> {
    let mut loaded = program_loaded_modules(cx);
    let proxy = crate::object_view_demand::proxy_demanded(cx);
    let proxy = proxy.then_some(crate::object_view_demand::PROXY_GLOBAL);
    for path in [
        velt_common::std_module!(lang_hooks_heap),
        velt_common::std_module!(lang_hooks_any_methods),
        velt_common::std_module!(lang_hooks_any_array_methods),
        velt_common::std_module!(lang_hooks_any_string_patterns),
    ]
    .into_iter()
    .chain(proxy)
    {
        if let Some(m) = crate::collect::exports::std_module(cx, path) {
            loaded[m] = true;
        }
    }
    loaded
}

/// The modules lazy std loads for the program before its bodies are checked: those it starts from
/// ([`units_loaded_modules`]) and what they import.
pub(crate) fn first_loaded(cx: &mut Ctx) -> Vec<bool> {
    let loaded = units_loaded_modules(cx);
    import_closure(cx, &loaded)
}

/// Is `module` one of the prelude's (`std/prelude/…`) that the program loads: not a global loaded
/// on demand that it doesn't name?
fn in_prelude(module: &crate::SourceModule) -> bool {
    module.path.starts_with("std/prelude/") && !module.extra
}

/// [`units_loaded_modules`]' modules of the program, its direct imports and the prelude.
fn program_loaded_modules(cx: &Ctx) -> Vec<bool> {
    let mut loaded = vec![false; cx.modules.len()];
    for m in 0..cx.modules.len() {
        let module = &cx.modules[m];
        if module.is_std && m != cx.root {
            loaded[m] |= in_prelude(module);
            continue;
        }
        loaded[m] = true;
        for &t in cx
            .import_targets
            .get(m)
            .into_iter()
            .flat_map(|t| t.values())
        {
            if t < loaded.len() {
                loaded[t] = true;
            }
        }
    }
    loaded
}

/// [`walk_units_program`] loaded the `new` modules: the methods there of the live classes and
/// structs that are live with them ([`super::class_methods`]) are live now, and the
/// implementations there are considered again.
fn units_loaded_more(cx: &mut Ctx, loaded: &[bool], new: &[bool]) {
    cx.lazy.live.units_loaded = loaded.to_vec();
    cx.lazy.live.opened = None;
    let adts: Vec<DefId> = cx.lazy.live.adts.iter().copied().collect();
    let mut found = vec![];
    for d in adts {
        let ms = super::class_methods::with_class(cx, d);
        found.extend(ms.into_iter().filter(|&m| {
            fn_module(cx, m).is_some_and(|module| new.get(module).copied().unwrap_or(false))
        }));
    }
    for m in found {
        mark(cx, m);
    }
    let late = note_std_subclasses(cx, new);
    super::live_types_of(cx, vec![], late);
}
