//! Which definitions of std's unit a pass over every definition reads, in the app's stage of a
//! check by units (#2943): std's unit holds every std module, and reading one of its definitions
//! decodes it. A pass whose answer depends on the std code a program has reads what the units
//! walk reached ([`walked`], [`super::walks`]); one over every definition of a kind reads those of
//! the modules lazy std would have loaded, told by the unit's summary without reading the others
//! ([`defs_of`], `units::Summaries::places`).

use rustc_hash::FxHashSet;

use crate::ctx::{Ctx, Item};
use crate::defs::DefInfo;
use crate::hir::DefId;

/// The definitions below `n` an analysis whose answer depends on the std code a program has
/// reads ([`super::walks`]), for a loop over every definition that asks before it reads one:
/// reading a definition of std's unit decodes it. A list, so the loop may write `cx`.
pub(crate) fn walked(cx: &Ctx, n: usize) -> Vec<usize> {
    // The walk's std definitions, listed in order with its memo (`units_live_set`): this list
    // and the definitions from the unit's base on, without asking the set of each definition.
    let listed = match (&cx.lazy.units_live_memo, &cx.units_walk.defs) {
        (Some((defs, info, set)), Some((key, list))) if *key == (*defs, *info, set.len()) => {
            Some(list)
        }
        _ => None,
    };
    match listed.zip(super::walk_base(cx)) {
        Some((list, base)) => {
            let base = (base as usize).min(n);
            let below = list.partition_point(|&i| i < base);
            (list[..below].iter().copied()).chain(base..n).collect()
        }
        None => (0..n)
            .filter(|&i| super::walks(cx, DefId(i as u32)))
            .collect(),
    }
}

/// Is definition `d` one the program has: in the app's stage of a check by units, one of a
/// module lazy std would have loaded, or an object type of a shape the program writes too
/// ([`defs_of`]), told by the unit's summary without reading it; otherwise every definition.
pub(crate) fn exists(cx: &Ctx, d: DefId) -> bool {
    if cx.units_stage != crate::units::Stage::App
        || d.0 >= cx.unit_base
        || cx.lazy.units_live_memo.is_none()
    {
        return true;
    }
    match cx.unit_sums.places.get(d.0 as usize) {
        Some(_) if cx.shared_shapes.contains(&d) => true,
        Some(&(_, m)) if m != crate::units::NO_MODULE => {
            (cx.lazy.units_loaded_memo.get(m as usize).copied()).unwrap_or(true)
        }
        _ => true,
    }
}

/// Is module `m` one the program has: in the app's stage of a check by units once the walk is
/// prepared, one lazy std would have loaded; otherwise every module. Its scope is then read
/// without decoding the others' (`Ctx::scopes`).
pub(crate) fn module_exists(cx: &Ctx, m: usize) -> bool {
    cx.units_stage != crate::units::Stage::App
        || cx.lazy.units_live_memo.is_none()
        || cx.lazy.units_loaded_memo.get(m).copied().unwrap_or(true)
}

/// The definitions of kind `kind` (`units::kind`) a pass over every definition of that kind
/// reads, in definition order. In the app's stage of a check by units: std's of the modules lazy
/// std would have loaded for the program (found by `prepare_walk`; every one before it), by the
/// unit's summary, and the object types of the other modules whose shape the program writes too
/// (`Ctx::shared_shapes`), then the app's. Otherwise every definition of that kind.
pub(crate) fn defs_of(cx: &Ctx, kind: u8) -> Vec<usize> {
    defs_of_modules(cx, kind, &|m| module_exists(cx, m))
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
            k == kind
                && (m == crate::units::NO_MODULE
                    || keep(m as usize)
                    || cx.shared_shapes.contains(&DefId(i as u32)))
        })
        .collect();
    // A unit without places (none should be): read its definitions.
    out.extend((places.len()..base).filter(|&i| of_kind(i)));
    out.extend((base..cx.info.len()).filter(|&i| of_kind(i)));
    out
}

/// In the app's stage of a check by units, the stub ([`crate::ctx::Ctx::std_stubs`]) in place of
/// each std function of a module the program loads that its walk doesn't reach
/// ([`super::walks`]), as a whole-program check holds one for each function lazy std leaves
/// unchecked; the functions stubbed. Neither the function nor its record is decoded: a program
/// that reads none of them pays for none.
pub(crate) fn units_stubs(cx: &mut Ctx) -> Vec<DefId> {
    if cx.units && cx.units_stage == crate::units::Stage::Both && cx.both_std_end > 0 {
        return super::program_walk(cx, one_context_stubs);
    }
    if cx.units_stage != crate::units::Stage::App || cx.lazy.check_all {
        return vec![];
    }
    super::prepare_walk(cx);
    let n = (cx.unit_base as usize)
        .min(cx.unit_sums.places.len())
        .min(cx.std_stubs.len());
    let mut out = vec![];
    for i in 0..n {
        let (kind, m) = cx.unit_sums.places[i];
        let d = DefId(i as u32);
        let whole = || (cx.lazy.modules.get(m as usize)).is_some_and(|l| l.whole);
        if kind != crate::units::kind::FN
            || m == crate::units::NO_MODULE
            || !exists(cx, d)
            || super::walks(cx, d)
            || !cx.std_stubs.holds(i)
            || whole()
        {
            continue;
        }
        // Nothing lowers a check's program: the function is absent, its stub not decoded.
        if cx.lazy.check_only {
            cx.defs.mark_absent(i);
            out.push(d);
            continue;
        }
        let stub = cx.std_stubs[i].clone();
        if let Some(stub) = stub {
            cx.defs.put_stub(i, stub);
            out.push(d);
        }
    }
    out
}

/// In a check of both units in one context (#5128), whether definition `d` is std's, of a module
/// the program doesn't load (the last walk's `Lazy::units_loaded_memo`, [`one_context_stubs`]): its
/// functions are absent there, and a class of it has no values (`finalize::build_defs`), as
/// [`exists`] says of the app's stage of `VELT_UNITS=2`.
pub(crate) fn one_context_unloaded(cx: &Ctx, d: DefId) -> bool {
    if !(cx.units && cx.units_stage == crate::units::Stage::Both && cx.both_std_end > 0) {
        return false;
    }
    if d.0 >= cx.both_std_end {
        return false;
    }
    let m = match &cx.info[d.0 as usize] {
        DefInfo::Adt(a) => a.module,
        DefInfo::Fn(f) => f.module,
        DefInfo::Global(g) => g.module,
        _ => return false,
    };
    module_unloaded(cx, m)
}

/// Is std module `m` one the last units walk found the program doesn't load?
fn module_unloaded(cx: &Ctx, m: usize) -> bool {
    !cx.lazy.units_loaded_memo.get(m).copied().unwrap_or(true)
}

/// [`units_stubs`] in a check of both units in one context (#5128): every std function is
/// checked there, also those the program never reaches, whose error types were inferred
/// without the program's (`throws::infer_all`). As the app's stage of `VELT_UNITS=2` has them,
/// a std function or constant of a module the program doesn't load is absent
/// (`finalize::mark_absent`), and a std function with a body that the program's walk doesn't
/// reach is a stub with the error and return types it has. Lowering takes an absent or
/// unchecked std hook as not live (velt_vir `std_hook_live`), so it never lowers such a body
/// with error types the program's code no longer matches (a `Map.get` override that throws
/// called by `Record`'s keyed getter).
fn one_context_stubs(cx: &mut Ctx) -> Vec<DefId> {
    use crate::hir::Def;
    if cx.lazy.check_all {
        return vec![];
    }
    super::prepare_walk(cx);
    let loaded = |cx: &Ctx, m: usize| !module_unloaded(cx, m);
    // The C exports stay in the program's list (lowering names them by their index there); one
    // the walk doesn't reach is unchecked, and lowering leaves it out, as
    // [`units_unreached_hooks`] has std's in the app's stage of a check by units. So are the
    // executor's, the host's and module_blocks.velt's hooks the walk doesn't reach.
    let exported: FxHashSet<DefId> = cx.c_exports.iter().map(|e| e.def).collect();
    let lists = [
        super::SCHED_HOOKS,
        super::HOST_HOOKS,
        super::MODULE_HOOKS,
        super::share_off::SHARE_OFF_HOOKS,
    ];
    let hooks: FxHashSet<DefId> = (lists.iter().flat_map(|l| l.iter()))
        .filter_map(|name| match cx.std_def(name) {
            Some(Item::Def(d)) => Some(d),
            _ => None,
        })
        .collect();
    let mut out = vec![];
    for i in 0..(cx.both_std_end as usize).min(cx.info.len()) {
        let d = DefId(i as u32);
        if let DefInfo::Global(g) = &cx.info[i] {
            if !loaded(cx, g.module) {
                cx.defs.mark_absent(i);
            }
            continue;
        }
        let DefInfo::Fn(f) = &cx.info[i] else {
            continue;
        };
        if exported.contains(&d) || hooks.contains(&d) {
            if !super::walks(cx, d) {
                if !loaded(cx, f.module) {
                    cx.defs.mark_absent(i);
                }
                out.push(d);
            }
            continue;
        }
        if !loaded(cx, f.module) {
            // Which definition a "not definition N" of lowering's is (as `finalize::mark_absent`).
            if std::env::var_os("VELT_UNITS_ABSENT").is_some() {
                eprintln!("velt-units: absent {i} {}", f.name);
            }
            cx.defs.mark_absent(i);
            continue;
        }
        let whole = (cx.lazy.modules.get(f.module)).is_some_and(|l| l.whole);
        if !f.source.is_some() || whole || super::walks(cx, d) {
            continue;
        }
        // A method or accessor of a class the walk doesn't reach stays checked: lowering builds
        // the glue of every class with values (the `any` tables read each one's accessors), and
        // the walk models that only for the classes it reaches (an `any` read of an `Error`
        // reaches `DOMException.code`).
        if f.owner.is_some_and(|o| !super::walks(cx, o)) {
            continue;
        }
        let Some(Def::Fn(checked)) = cx.defs[i].as_ref() else {
            continue;
        };
        let (throws, ret) = (checked.throws, checked.ret);
        if cx.lazy.check_only {
            cx.defs.mark_absent(i);
            out.push(d);
            continue;
        }
        let mut stub = super::fn_stub(cx, d);
        if let Def::Fn(s) = &mut stub {
            s.throws = throws;
            s.ret = ret;
        }
        cx.defs.put_stub(i, stub);
        out.push(d);
    }
    out
}

/// In a build by units, the hooks lazy std leaves unchecked unless live code needs them, which
/// the units walk ([`super::units_live_set`]) did not reach: the executor's and the host's
/// ([`super::SCHED_HOOKS`], [`super::HOST_HOOKS`]), module_blocks.velt's
/// ([`super::MODULE_HOOKS`]) and the off-task hub's, and std's C exports. std's unit has their
/// bodies checked, but lowering calls a hook only where sema checked it for the program (velt_vir
/// `std_hook_live`): without this a build by units starts the executor in every program, as
/// `velt_main` arms it when its hooks are callable.
pub(crate) fn units_unreached_hooks(cx: &mut Ctx) -> FxHashSet<DefId> {
    if !cx.units || cx.units_stage != crate::units::Stage::App {
        return FxHashSet::default();
    }
    let live = super::units_live_set(cx);
    let lists = [
        super::SCHED_HOOKS,
        super::HOST_HOOKS,
        super::MODULE_HOOKS,
        super::share_off::SHARE_OFF_HOOKS,
    ];
    let mut out: FxHashSet<DefId> = (lists.iter().flat_map(|l| l.iter()))
        .filter_map(|name| match cx.std_def(name) {
            Some(Item::Def(d)) if !live.contains(&d) => Some(d),
            _ => None,
        })
        .collect();
    // std's C exports of modules the program doesn't load: lazy std has none of them, and
    // lowering leaves out an export whose function is unchecked.
    let base = cx.unit_base;
    out.extend(
        (cx.c_exports.iter())
            .map(|e| e.def)
            .filter(|d| d.0 < base && !live.contains(d)),
    );
    out
}
