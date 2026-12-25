//! The self-check of the units walks (`VELT_UNITS_WALK_CHECK`): a walk that goes on from where the
//! last one ended finds what one from the roots does.

use rustc_hash::FxHashSet;

use super::{program_base, walk_units_on, walk_units_program, UnitsWalked};
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::DefId;

/// `VELT_UNITS_WALK_CHECK`: every units walk that goes on from an earlier one is compared with a
/// walk from the roots, and what a pass takes from std's unit with what it finds itself; a
/// difference is an internal error.
pub(crate) fn walk_check() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VELT_UNITS_WALK_CHECK").is_some_and(|v| v != "0"))
}

/// [`walk_check`]: the walk that went on found `more` and ended in `after`; the walk from the
/// roots found `fresh` and ended in `cx.lazy`. The two are the same until the program's build
/// (`UnitsWalk::building`), and the first has all of the second from then on.
pub(super) fn check_same(
    cx: &Ctx,
    more: &FxHashSet<DefId>,
    fresh: &FxHashSet<DefId>,
    after: &super::super::super::Lazy,
) {
    let only = |a: &FxHashSet<DefId>, b: &FxHashSet<DefId>| {
        let mut v: Vec<String> = a.difference(b).map(|d| shown(cx, d)).collect();
        v.sort();
        v.truncate(20);
        v
    };
    let std_and_code = |set: &FxHashSet<DefId>| -> FxHashSet<DefId> {
        set.iter().filter(|d| !own_type(cx, d)).copied().collect()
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

/// [`walk_check`]: the program's definitions once its types are erased, which a pass that asks
/// before any is added gets without a walk, have every type a walk from the roots finds.
pub(super) fn check_erased(cx: &mut Ctx) {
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

/// Keeps what the stub about to replace function `i` of std's unit replaces, where the walk had
/// reached it, for [`check_surplus`].
pub(in crate::body::lazy_std) fn note_stubbed(cx: &mut Ctx, i: usize) {
    let reached = |w: &UnitsWalked| w.lazy.live.live.contains(&DefId(i as u32));
    if walk_check() && cx.units_walk.state.as_ref().is_some_and(reached) {
        let def = cx.defs[i].clone();
        cx.units_walk.stubbed.push((i, def));
    }
}

/// [`walk_check`]: once the build has begun, the walk that went on, which found `more` and ended
/// in `after`, may have more than one from the roots, but only for what the build took away: a
/// walk from the roots over the bodies it put stubs for, and from the types it renamed, finds
/// all of `more`.
pub(super) fn check_surplus(
    cx: &mut Ctx,
    more: &FxHashSet<DefId>,
    after: &super::super::super::Lazy,
) {
    let mut stubbed = std::mem::take(&mut cx.units_walk.stubbed);
    let swap = |cx: &mut Ctx, stubbed: &mut Vec<(usize, Option<crate::hir::Def>)>| {
        for (i, def) in stubbed {
            let now = cx.defs[*i].clone();
            if let Some(def) = std::mem::replace(def, now) {
                cx.defs.put_stub(*i, def);
            }
        }
    };
    swap(cx, &mut stubbed);
    walk_units_program(cx, None);
    let mut met: Vec<crate::hir::TyId> = after.live.types.iter().copied().collect();
    met.sort_unstable();
    met.retain(|&t| cx.erase_type(t) != t);
    super::super::live_types(cx, met);
    // What it printed by an old name.
    let mut printed: Vec<crate::hir::TyId> = after.live.held.roots.iter().copied().collect();
    printed.sort_unstable();
    printed.retain(|&t| cx.erase_type(t) != t);
    cx.lazy.live.texts.extend(printed);
    let loaded = cx.lazy.live.units_loaded.clone();
    let all = walk_units_on(cx, loaded);
    swap(cx, &mut stubbed);
    cx.units_walk.stubbed = stubbed;
    let mut surplus: Vec<String> = (more.difference(&all))
        .filter(|d| !own_type(cx, d))
        .map(|d| shown(cx, d))
        .collect();
    surplus.sort();
    surplus.truncate(20);
    let (f, a) = (&cx.lazy.live, &after.live);
    let loaded_too = |m: usize| f.units_loaded.get(m).copied().unwrap_or(false);
    assert!(
        surplus.is_empty()
            && a.present & !f.present == 0
            && (a.units_loaded.iter().enumerate()).all(|(m, &l)| !l || loaded_too(m)),
        "ICE: a units walk that went on has more than the build took away: {surplus:?}, \
         constructs {:x}/{:x}",
        a.present,
        f.present,
    );
}

/// The name of definition `d` in what [`walk_check`] says.
fn shown(cx: &Ctx, d: &DefId) -> String {
    match &cx.info[d.0 as usize] {
        DefInfo::Fn(f) => f.name.clone(),
        DefInfo::Global(g) => format!("{}#{}", g.qual_name, d.0),
        DefInfo::Adt(a) => format!("{}#{}", a.qual_name, d.0),
        DefInfo::Iface(i) => format!("{}#{}", i.name, d.0),
        DefInfo::Enum(e) => format!("{}#{}", e.name, d.0),
    }
}

/// Is `d` a type of the app's own? They are the program's whether or not a walk finds them, and
/// building the program gives some another (`readonly::erase`, `layout_merge`): a walk that went
/// on has both.
fn own_type(cx: &Ctx, d: &DefId) -> bool {
    d.0 >= program_base(cx)
        && !matches!(&cx.info[d.0 as usize], DefInfo::Fn(_) | DefInfo::Global(_))
}
