//! The self-check of the units walks (`VELT_UNITS_WALK_CHECK`): a walk that goes on from where the
//! last one ended finds what one from the roots does.

use rustc_hash::FxHashSet;
use velt_common::std_hooks::Construct;

use super::{program_base, walk_units_live_set, walk_units_on, walk_units_program, UnitsWalked};
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::DefId;

/// `VELT_UNITS_WALK_CHECK`: every units walk that goes on from an earlier one is compared with a
/// walk from the roots, and a difference is an internal error.
pub(crate) fn walk_check() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VELT_UNITS_WALK_CHECK").is_some_and(|v| v != "0"))
}

/// What only lowering asks of a program's types, where the walks before its build settled that the
/// program does without: a walk told so doesn't ask again.
#[derive(Clone, Copy, Default)]
pub(in crate::body::lazy_std) struct Settled {
    /// Live code prints no error (`errors.rs`).
    pub(in crate::body::lazy_std) no_error: bool,
    /// No object needs the cycle collector (`counted.rs`).
    pub(in crate::body::lazy_std) no_collector: bool,
    /// No object that is printed holds itself (`constructs::may_cycle`).
    pub(in crate::body::lazy_std) none_circular: bool,
}

/// [`walk_check`]: the walk from the roots, to compare with the one that went on and ended in
/// `after`. Once the program's build has erased its types, it is told what is [`Settled`], as a
/// whole check settles it before too. The erased types say something else: what a callback throws is
/// a type argument like any other (`E` of `Array.map`, the `ReferenceError` of a constant read too
/// early), which a printed `T` may seem to be, and two record types are one.
pub(super) fn walk_from_roots(cx: &mut Ctx, after: &super::super::super::Lazy) -> FxHashSet<DefId> {
    if cx.units_walk.building {
        cx.units_walk.settled = Settled {
            no_error: !after.live.error_prints.found,
            no_collector: after.live.present & Construct::Cycles.bit() == 0,
            none_circular: !after.cycles,
        };
    }
    let fresh = walk_units_program(cx, None);
    cx.units_walk.settled = Settled::default();
    fresh
}

/// [`walk_check`]: the walk that went on found `more` and ended in `after`; the walk from the
/// roots found `fresh` and ended in `cx.lazy`. The two are the same until bodies are replaced
/// ([`replaced`]), and the first has all of the second from then on.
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
    // The walk that went on lacks nothing; until a body it read is replaced it has no more either.
    let same = fresh_code.is_subset(&more_code)
        && f.present & !a.present == 0
        && (f.units_loaded.iter().enumerate()).all(|(m, &l)| !l || loaded_too(m))
        && f.waiting == a.waiting
        && (replaced(cx)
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

/// [`walk_check`]: `set`, the answer kept of the last walk, which nothing noted has changed since,
/// is the one a walk that goes on finds now. It isn't where a pass changed a fact the walk asks for
/// that `Facts` doesn't have.
pub(super) fn check_kept(cx: &mut Ctx, set: &FxHashSet<DefId>) {
    if cx.units_walk.code_left_out || cx.units_walk.bodies_taken {
        return;
    }
    let (walk, lazy, entries) = (cx.units_walk.clone(), cx.lazy.clone(), cx.entries.clone());
    let present = |cx: &Ctx| cx.units_walk.state.as_ref().map(|w| w.lazy.live.present);
    let before = present(cx);
    // What inference found functions to throw since is for the program's build, which walks again
    // ([`super::walk_throws`]).
    cx.units_walk.as_thrown = !cx.units_walk.building;
    let found = walk_units_live_set(cx);
    let after = present(cx);
    let missing: Vec<String> = (found.difference(set))
        .filter(|d| !own_type(cx, d))
        .map(|d| shown(cx, d))
        .take(20)
        .collect();
    (cx.units_walk, cx.lazy, cx.entries) = (walk, lazy, entries);
    assert!(
        missing.is_empty() && before == after,
        "ICE: the units walk's answer kept is not the program's any more: lacks {missing:?}, \
         constructs {before:x?}/{after:x?}"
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

/// Has something the walk read been replaced: by the program's build, which has begun, or by a
/// check of one of std's bodies for the program?
pub(super) fn replaced(cx: &Ctx) -> bool {
    cx.units_walk.building || !cx.units_walk.replaced.is_empty()
}

/// Keeps the bodies of `of`, of std's unit, that the walk has read and that are about to be
/// replaced (by a stub, or checked again for the program), for [`check_surplus`].
pub(crate) fn note_replaced(cx: &mut Ctx, of: &[DefId]) {
    if !walk_check() {
        return;
    }
    for &d in of {
        let read = |w: &UnitsWalked| w.lazy.live.live.contains(&d);
        let i = d.0 as usize;
        let walk = &cx.units_walk;
        if walk.state.as_ref().is_some_and(read)
            && !walk.held.contains(&d)
            && !walk.replaced.iter().any(|&(r, _)| r == i)
        {
            let def = cx.defs[i].clone();
            cx.units_walk.replaced.push((i, def));
        }
    }
}

/// [`walk_check`]: once something is [`replaced`], the walk that went on, which found `more` and
/// ended in `after`, may have more than one from the roots, but only for what was taken away: a
/// walk from the roots over the bodies as they were, and from the types the build renamed, finds
/// all of `more`.
///
/// All that a value of a renamed type may ask for by either name counts as taken away, whether or not
/// a body has such a value: code too many for one of those types alone (views, line breaking, the
/// type's own members) is not noticed here.
pub(super) fn check_surplus(
    cx: &mut Ctx,
    more: &FxHashSet<DefId>,
    after: &super::super::super::Lazy,
) {
    let mut stubbed = std::mem::take(&mut cx.units_walk.replaced);
    let held = std::mem::take(&mut cx.units_walk.held);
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
    // By both names: the walk was given the new one too ([`super::types_erased`]).
    let renamed: Vec<crate::hir::TyId> = met.iter().map(|&t| cx.erase_type(t)).collect();
    // What a value of the old one asks for: line breaking where it may hold containers, a view
    // where it is no scalar (`string | typeof KEY` is a `string | symbol` now).
    super::super::constructs::note_prints(cx, met.iter().map(|&t| (t, false)), false);
    if super::super::constructs::may_view(cx, &met, &[]) {
        cx.lazy.live.present |= Construct::View.bit();
    }
    super::super::live_types(cx, met);
    super::super::live_types(cx, renamed);
    // What it printed by an old name.
    let mut printed: Vec<crate::hir::TyId> = after.live.held.roots.iter().copied().collect();
    printed.sort_unstable();
    printed.retain(|&t| cx.erase_type(t) != t);
    cx.lazy.live.texts.extend(printed);
    let loaded = cx.lazy.live.units_loaded.clone();
    let all = walk_units_on(cx, loaded);
    swap(cx, &mut stubbed);
    cx.units_walk.replaced = stubbed;
    cx.units_walk.held = held;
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
