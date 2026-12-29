//! Which definitions of std's unit a pass over every definition reads, in the app's stage of a
//! check by units (#2943): std's unit holds every std module, and reading one of its definitions
//! decodes it. A pass whose answer depends on the std code a program has reads what the units
//! walk reached ([`walked`], [`super::walks`]); one over every definition of a kind reads those of
//! the modules lazy std would have loaded, told by the unit's summary without reading the others
//! ([`defs_of`], `units::Summaries::places`).

use rustc_hash::FxHashSet;

use crate::ctx::{Ctx, Item};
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
/// ([`defs_of`]), or a function a prebuilt object defines for it (`entries::take_from_unit`), told
/// by the unit's summary without reading it; otherwise every definition.
pub(crate) fn exists(cx: &Ctx, d: DefId) -> bool {
    if cx.units_stage != crate::units::Stage::App
        || d.0 >= cx.unit_base
        || cx.lazy.units_live_memo.is_none()
    {
        return true;
    }
    match cx.unit_sums.places.get(d.0 as usize) {
        Some(_) if cx.shared_shapes.contains(&d) || cx.entries.contains_key(&d) => true,
        Some((_, m)) if m != crate::units::NO_MODULE => {
            (cx.lazy.units_loaded_memo.get(m as usize).copied()).unwrap_or(true)
        }
        _ => true,
    }
}

/// Of the definitions below `n` of std's unit, which the program doesn't have ([`exists`]): what each
/// module says of all of its own, but for the few asked by name.
pub(crate) fn not_there(cx: &Ctx, n: usize) -> Vec<bool> {
    if cx.units_stage != crate::units::Stage::App || cx.lazy.units_live_memo.is_none() {
        return vec![false; n];
    }
    let loaded = &cx.lazy.units_loaded_memo;
    let of_module = |m: u32| m != crate::units::NO_MODULE && loaded.get(m as usize) == Some(&false);
    let mut out: Vec<bool> = (cx.unit_sums.places.iter().take(n))
        .map(|(_, m)| of_module(m))
        .collect();
    out.resize(n, false);
    for d in cx.shared_shapes.iter().chain(cx.entries.keys()) {
        if let Some(a) = out.get_mut(d.0 as usize) {
            *a = false;
        }
    }
    debug_assert!((0..n).all(|i| out[i] != exists(cx, DefId(i as u32))));
    out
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
        // The object types are listed already.
        if kind == crate::units::kind::ADT {
            return cx.adt_defs().iter().map(|d| d.0 as usize).collect();
        }
        return (0..cx.info.len()).filter(|&i| of_kind(i)).collect();
    }
    let base = cx.unit_base as usize;
    let places = &cx.unit_sums.places;
    let of_unit = cx.units_walk.by_kind.get_or_init(|| {
        let mut by_kind: super::live::ByKind = Default::default();
        for (i, (k, m)) in places.iter().enumerate().take(base) {
            by_kind[usize::from(k) % by_kind.len()].push((i as u32, m));
        }
        by_kind
    });
    let mut out: Vec<usize> = (of_unit[usize::from(kind)].iter())
        .filter(|&&(i, m)| {
            m == crate::units::NO_MODULE || keep(m as usize) || cx.shared_shapes.contains(&DefId(i))
        })
        .map(|&(i, _)| i as usize)
        .collect();
    // A unit without places (none should be): read its definitions.
    out.extend((places.len()..base).filter(|&i| of_kind(i)));
    out.extend((base..cx.info.len()).filter(|&i| of_kind(i)));
    out
}

/// In the app's stage of a check by units, the stub ([`crate::ctx::Ctx::std_stubs`]) in place of
/// each std function of a module the program loads that its walk doesn't reach
/// ([`super::walks`]), as a whole-program check holds one for each function lazy std leaves
/// unchecked; the functions stubbed. Neither the function nor its record is decoded, and of most
/// stubs the name alone, by which lowering finds a hook ([`crate::hir::FnDef::name_only`]).
pub(crate) fn units_stubs(cx: &mut Ctx) -> Vec<DefId> {
    if cx.units_stage != crate::units::Stage::App || cx.lazy.check_all {
        return vec![];
    }
    super::prepare_walk(cx);
    let n = (cx.unit_base as usize)
        .min(cx.unit_sums.places.len())
        .min(cx.std_stubs.len());
    let mut out = vec![];
    let absent = not_there(cx, n);
    let signed = signature_read(cx, n);
    for i in (0..n).filter(|&i| !absent[i] && !crate::finalize::left(i)) {
        let Some((kind, m)) = cx.unit_sums.places.get(i) else {
            break;
        };
        let d = DefId(i as u32);
        let whole = || (cx.lazy.modules.get(m as usize)).is_some_and(|l| l.whole);
        if kind != crate::units::kind::FN
            || m == crate::units::NO_MODULE
            || super::walks(cx, d)
            || !cx.std_stubs.holds(i)
            || whole()
        {
            continue;
        }
        super::note_replaced(cx, &[d]);
        // Nothing lowers a check's program: the function is absent, its stub not decoded.
        if cx.lazy.check_only {
            cx.defs.mark_absent(i);
            out.push(d);
            continue;
        }
        let name = (!signed[i]).then(|| cx.std_stubs.fn_name(i)).flatten();
        let stub = match name {
            Some(name) => Some(crate::hir::Def::Fn(crate::hir::FnDef::name_only(
                name, cx.ty.unit,
            ))),
            None => cx.std_stubs.owned(i),
        };
        if let Some(stub) = stub {
            cx.defs.put_stub(i, stub);
            out.push(d);
        }
    }
    out
}

/// Of the definitions below `n`, the functions whose signature lowering reads though nothing the program
/// reaches calls them: a call through an interface is lowered by the modes of all its implementations
/// and of its default (velt_vir `join_impl_modes`), and what a prebuilt object defines is called by its
/// signature and is none of the code the walk reaches.
fn signature_read(cx: &Ctx, n: usize) -> Vec<bool> {
    let mut out = vec![false; n];
    let mut read = |d: DefId| {
        if let Some(o) = out.get_mut(d.0 as usize) {
            *o = true;
        }
    };
    cx.entries.keys().for_each(|&d| read(d));
    for imp in &cx.impls {
        imp.methods.iter().for_each(|&d| read(d));
    }
    for i in defs_of(cx, crate::units::kind::IFACE) {
        if let Some(i) = cx.iface(DefId(i as u32)) {
            i.methods
                .iter()
                .filter_map(|m| m.default)
                .for_each(&mut read);
        }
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

/// `anyTagText`, where no live code asks for it: the program never names `Symbol.toStringTag`
/// (`Ctx::writes_string_tag`), so none of its objects has a tag, and lowering, which looks for this
/// function for any object a tag may have been written to, writes the text by itself. A check of all
/// of std leaves nothing out.
pub(crate) fn unasked_tag_text(cx: &mut Ctx) -> Option<DefId> {
    let d = match cx.std_def(velt_common::std_hook!(any_tag_text)) {
        Some(Item::Def(d)) => d,
        _ => return None,
    };
    let live = match cx.units && cx.units_stage == crate::units::Stage::App {
        true => super::units_live_set(cx).contains(&d),
        false => !super::deferred(cx, d) || cx.lazy.live.live.contains(&d),
    };
    (!live).then_some(d)
}
