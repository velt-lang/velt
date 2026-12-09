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
    if let Some(e) = entry {
        mark(cx, e);
    }
    let base = cx.unit_base as usize;
    // Lazy std loads part of std ([`units_loaded_modules`]) and seeds the by-name functions of
    // what it loaded; a module live code reaches into is loaded then too (`Ctx::demand_std`).
    let mut loaded = units_loaded_modules(cx);
    cx.lazy.live.units_loaded = loaded.clone();
    // The module state of the modules loaded: a std module lazy std does not load has none
    // (`module_state::build` keeps the live slots).
    mark_slots(cx, &loaded);
    seed_units(cx, base, &loaded);
    super::super::units_restart(cx);
    // Lazy std's loop: the walk, the hooks the constructs demand, and those that wait for what
    // the program does (the executor's, the record and number-text hooks, C's exports).
    loop {
        super::super::reach(cx);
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
/// loaded module runs or offers whether or not code calls it, as lazy std seeds them.
fn mark_slots(cx: &mut Ctx, of: &[bool]) {
    let in_of = |m: usize| of.get(m).copied().unwrap_or(true);
    let mut found: Vec<DefId> = (cx.module_slots.iter())
        .filter(|&&d| cx.global(d).is_some_and(|g| in_of(g.module)))
        .copied()
        .collect();
    found.extend(
        (cx.c_exports.iter())
            .map(|e| e.def)
            .filter(|&d| fn_module(cx, d).is_some_and(in_of)),
    );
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
    cx.lazy.units_live_memo = Some((sizes.0, sizes.1, set.clone()));
    set
}

/// Before an analysis whose answer depends on the std code a program has asks [`walks`]: in the
/// app's stage of a check by units, find that code ([`units_live_set`]).
pub(crate) fn prepare_walk(cx: &mut Ctx) {
    if cx.units_stage == crate::units::Stage::App {
        units_live_set(cx);
    }
}

/// Does an analysis whose answer depends on the std code a program has read definition `d`'s
/// body? In the app's stage of a check by units std's unit holds all of std, of which only what
/// lazy std would have checked is the program's ([`units_live_set`], found by
/// [`prepare_walk`]); otherwise every body the check has.
pub(crate) fn walks(cx: &Ctx, d: DefId) -> bool {
    cx.units_stage != crate::units::Stage::App
        || d.0 >= cx.unit_base
        || (cx.lazy.units_live_memo.as_ref()).is_none_or(|(_, _, live)| live.contains(&d))
}

/// The definitions below `n` an analysis whose answer depends on the std code a program has
/// reads ([`walks`]), for a loop over every definition that asks before it reads one: reading a
/// definition of std's unit decodes it. A list, so the loop may write `cx`.
pub(crate) fn walked(cx: &Ctx, n: usize) -> Vec<usize> {
    (0..n).filter(|&i| walks(cx, DefId(i as u32))).collect()
}

/// [`units_live_set`]'s walk.
fn walk_units_live_set(cx: &mut Ctx) -> FxHashSet<DefId> {
    let saved = cx.lazy.clone();
    let mut set = walk_units_program(cx, None);
    // A hook waiting for what the program does (a record hook, a fallback) that nothing
    // needed: lazy std leaves it unchecked, so its code is not the program's.
    let needed = |cx: &Ctx, d: &DefId| {
        cx.lazy.record_hooks
            && super::super::RECORD_HOOKS
                .iter()
                .any(|h| cx.prelude_fn(h) == Some(*d))
    };
    let waiting: Vec<DefId> = (cx.lazy.live.waiting.iter())
        .filter(|d| !needed(cx, d))
        .copied()
        .collect();
    for d in waiting {
        set.remove(&d);
    }
    let constructs = cx.lazy.live.present;
    let loaded = std::mem::take(&mut cx.lazy.live.units_loaded);
    cx.lazy = saved;
    cx.lazy.units_live_constructs = constructs;
    cx.lazy.units_loaded_memo = loaded;
    set
}

/// Is definition `d` one the program has: in the app's stage of a check by units, one of a
/// module lazy std would have loaded ([`defs_of`]), told by the unit's summary without reading
/// it; otherwise every definition.
pub(crate) fn exists(cx: &Ctx, d: DefId) -> bool {
    if cx.units_stage != crate::units::Stage::App
        || d.0 >= cx.unit_base
        || cx.lazy.units_live_memo.is_none()
    {
        return true;
    }
    match cx.unit_sums.places.get(d.0 as usize) {
        Some(&(_, m)) if m != crate::units::NO_MODULE => {
            (cx.lazy.units_loaded_memo.get(m as usize).copied()).unwrap_or(true)
        }
        _ => true,
    }
}

/// The definitions of kind `kind` (`units::kind`) a pass over every definition of that kind
/// reads, in definition order. In the app's stage of a check by units, std's unit holds every
/// std module and reading a definition of it decodes it: those of the modules lazy std would
/// have loaded for the program (found by [`prepare_walk`]; every one before it), by the unit's
/// summary (`units::Summaries::places`), then the app's. Otherwise every definition of that
/// kind.
pub(crate) fn defs_of(cx: &Ctx, kind: u8) -> Vec<usize> {
    let loaded = &cx.lazy.units_loaded_memo;
    let walked = cx.lazy.units_live_memo.is_some();
    defs_of_modules(cx, kind, &|m| {
        !walked || loaded.get(m).copied().unwrap_or(true)
    })
}

/// [`defs_of`] with the modules of std's unit whose definitions are read given by `keep` (by
/// module index; a definition that keeps no module is always read).
pub(crate) fn defs_of_modules(cx: &Ctx, kind: u8, keep: &dyn Fn(usize) -> bool) -> Vec<usize> {
    let of_kind = |i: usize| crate::units::place(&cx.info[i]).0 == kind;
    if cx.units_stage != crate::units::Stage::App {
        return (0..cx.info.len()).filter(|&i| of_kind(i)).collect();
    }
    let base = cx.unit_base as usize;
    let places = &cx.unit_sums.places;
    let mut out: Vec<usize> = (0..base.min(places.len()))
        .filter(|&i| {
            let (k, m) = places[i];
            k == kind && (m == crate::units::NO_MODULE || keep(m as usize))
        })
        .collect();
    // A unit without places (none should be): read its definitions.
    out.extend((places.len()..base).filter(|&i| of_kind(i)));
    out.extend((base..cx.info.len()).filter(|&i| of_kind(i)));
    out
}

/// The modules lazy std loads before the check demands more: the program's,
/// the std modules a program module imports directly, and the prelude's (`std/prelude/…`).
pub(crate) fn units_loaded_modules(cx: &Ctx) -> Vec<bool> {
    let mut loaded = vec![false; cx.modules.len()];
    for m in 0..cx.modules.len() {
        let module = &cx.modules[m];
        if module.is_std && m != cx.root {
            loaded[m] |= module.path.starts_with("std/prelude/");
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
}
