//! Whether live code may build an object with keys its type lacks (`crate::extra_keys`, #5360),
//! which demands the hooks that keep them ([`Construct::ExtraKeys`]).

use rustc_hash::FxHashSet;
use velt_common::std_hooks::Construct;

use crate::any_iface_sites::taken::Targets;
use crate::any_iface_sites::KeySources;
use crate::ctx::Ctx;
use crate::extra_keys::named;
use crate::hir::{DefId, TyId, TyKind};

use super::{kind_bit, program_code, Walk};

/// Notes the types the program's own code converts an `any` to (`conversions`) whose objects may
/// keep extra keys.
pub(super) fn note_targets(cx: &mut Ctx, conversions: &[TyId]) {
    for &t in conversions {
        if !cx.lazy.live.extra_targets.contains(&t) && crate::extra_keys::may_keep(cx, t) {
            cx.lazy.live.extra_targets.push(t);
        }
    }
}

/// Notes [`Construct::ExtraKeys`] once a conversion of the program's own code may build an object
/// with keys its type lacks (`crate::extra_keys`): only what live code holds as `any` tells.
pub(super) fn note_demand(cx: &mut Ctx) {
    let live = &cx.lazy.live;
    let bit = Construct::ExtraKeys.bit();
    if live.present & bit != 0 {
        return;
    }
    // Or a copy of a class instance the program shows (`crate::object_copies::whole_copies`).
    if cx.object_impls.views.extends || named::any(cx) || !cx.whole.to.is_empty() {
        cx.lazy.live.present |= bit;
        return;
    }
    // Nothing is converted from an `any` where live code has none yet. (What goes into an interface
    // value is among `dyn_held` too, as every `Map`'s iterator does.)
    if cx.lazy.live.kinds & super::DYNAMIC == 0 {
        return;
    }
    // Where conversions make views of the object, which have every key, only a record's fill
    // builds one (velt_vir `any_view.rs`, `any_record.rs`), and a spread of a view.
    let only_views = live.makes_proxies || cx.nothing_slots;
    if only_views && !cx.objects.record_fills && !spreads_keeper(cx) {
        return;
    }
    if let Some((targets, held, written)) = live_targets(cx) {
        let keyed = has_keyed_types(cx);
        if crate::extra_keys::may_exceed(cx, targets, held, &written, keyed) {
            cx.lazy.live.present |= bit;
        }
    }
}

/// Do the program's objects keep a key their type lacks, as far as live code tells? Otherwise a write of one
/// through an `any` stops.
pub(crate) fn keeps_keys(cx: &mut Ctx) -> bool {
    super::units_walk::as_walked(cx, |cx| {
        cx.lazy.live.present & Construct::ExtraKeys.bit() != 0
    })
}

/// Does the program convert an `any` to object types and spread an object of a type that may keep
/// extra keys: a view of what the `any` held?
fn spreads_keeper(cx: &Ctx) -> bool {
    let views = &cx.object_impls.views;
    let keeps = |&t: &TyId| !cx.declared_by_std(t) && crate::extra_keys::may_keep(cx, t);
    (views.expected && !views.spreads.is_empty())
        || (views.unboxes() && views.spreads.iter().any(keeps))
}

/// What live code converts an `any` to whose objects may keep extra keys, if anything, what it
/// holds as `any` and the keys it writes through one.
#[allow(clippy::type_complexity)] // three lists for one caller each
fn live_targets(cx: &mut Ctx) -> Option<(Targets, Vec<TyId>, Vec<Option<String>>)> {
    let live = &cx.lazy.live;
    let (own, written) = (live.extra_targets.clone(), live.any_written.clone());
    let held: Vec<TyId> = cx.lazy.dyn_held.iter().copied().collect();
    let mut targets = crate::any_iface_sites::taken::targets(cx, &held, &written);
    (targets.types).retain(|&t| crate::extra_keys::may_keep(cx, t));
    targets.types.extend(own);
    (!targets.is_none()).then_some((targets, held, written))
}

/// The object types whose objects may have extra keys, as far as live code tells once every body
/// is checked, for the generators (`crate::generated::model`): none in a program that keeps none.
///
/// The classes a view adds a field to are among them, as far as the round knows: who looks a class up
/// here asks `Ctx::may_gain_field` first, or says so (`view_refusal::early::told_all_fields`).
pub(crate) fn live_keepers(cx: &mut Ctx) -> FxHashSet<DefId> {
    super::units_walk::as_walked(cx, keepers_now)
}

fn keepers_now(cx: &mut Ctx) -> FxHashSet<DefId> {
    if cx.lazy.live.present & Construct::ExtraKeys.bit() == 0 {
        return FxHashSet::default();
    }
    let mut out = match live_targets(cx) {
        Some((targets, held, written)) => {
            let keyed = has_keyed_types(cx);
            crate::extra_keys::keepers(cx, targets, held, &written, keyed)
        }
        None => crate::extra_keys::whole_keepers(cx),
    };
    // The classes a view adds a field to an instance of (#7208).
    if !cx.object_impls.views.added_classes.is_empty() {
        let all = (0..cx.info.len() as u32).map(DefId);
        out.extend(all.filter(|&d| cx.gains_field(d)));
    }
    out
}

/// Those of [`live_keepers`] whose objects the program's own code gives such keys: the ones it
/// converts an `any` to and the ones it writes a key to (`crate::extra_keys::named`), with what they
/// are spread into. Without what std's generic code may convert, which would be every object type.
pub(crate) fn own_keepers(cx: &mut Ctx) -> FxHashSet<DefId> {
    super::units_walk::as_walked(cx, |cx| {
        let live = &cx.lazy.live;
        let (types, written) = (live.extra_targets.clone(), live.any_written.clone());
        let held: Vec<TyId> = cx.lazy.dyn_held.iter().copied().collect();
        let (targets, keyed) = (Targets { types, any: false }, has_keyed_types(cx));
        crate::extra_keys::own_keepers(cx, targets, held, &written, keyed)
    })
}

/// Does the program's own code make an object of what an `any` holds, or a copy of a class instance with
/// fields its type hides (`object_copies::whole_copies`): does it convert an `any` to an object type, write through one, or hold a function as one, whose arguments are converted? [`live_keepers`]
/// counts std's generic conversions as such too, and what its regexes write (`lastIndex`), which
/// programs without an `any` have.
pub(crate) fn takes_dynamic(cx: &Ctx) -> bool {
    let live = &cx.lazy.live;
    let function = |t: &TyId| matches!(cx.ty.kind(*t), TyKind::FnPtr { .. } | TyKind::Closure(_));
    !live.extra_targets.is_empty()
        || !cx.whole.to.is_empty()
        || (live.any_written.iter()).any(|k| k.as_deref() != Some("lastIndex"))
        || cx.lazy.dyn_held.iter().any(function)
}

/// Is `d` a function of std's `Reflect`, which writes for its caller (`Reflect.set(o, k, v)`)?
fn of_reflect(cx: &Ctx, d: DefId) -> bool {
    let owner = match &cx.info[d.0 as usize] {
        crate::defs::DefInfo::Fn(f) => f.owner,
        _ => None,
    };
    owner.is_some() && owner == cx.prelude_adt("Reflect")
}

/// Has live code a record or a map?
pub(crate) fn has_keyed_types(cx: &Ctx) -> bool {
    let map = kind_bit(&TyKind::Map(TyId(0), TyId(0)));
    let record = cx.prelude_adt("Record");
    let live = &cx.lazy.live;
    live.kinds & map != 0 || record.is_some_and(|r| live.adts.contains(&r))
}

/// The types of the values the walk `w` found put into an `any` or an interface value are held
/// by live code (`Lazy::dyn_held`, and for `crate::extra_keys::named`).
pub(super) fn note_held(cx: &mut Ctx, w: &Walk) {
    let held = w.into_any.iter().map(|&(t, _)| t);
    cx.lazy.dyn_held.extend(held.clone());
    cx.note_held_any(held);
}

/// Notes what `d`, walked into `w` (its values held as `any` from `into_any` on), writes through
/// `any`, and whether it is the program's own code and makes a proxy. std's code may hold one in
/// a program that makes none (a promise, `JSON.parse`), whose conversions make no views then. What
/// `d` names is from `refs` on.
pub(super) fn note_dynamic(cx: &mut Ctx, d: DefId, w: &mut Walk, (into_any, refs): (usize, usize)) {
    super::counted::note_captures(cx, d);
    let own = program_code(cx, d);
    let mut written = std::mem::take(&mut w.any_written);
    if !own {
        KeySources::std_writes(&mut written);
    }
    // What the program's own code writes may reach any object it holds as an `any`; std's writes
    // reach std's objects (a regex's `lastIndex`). A function of `Reflect` writes for its caller:
    // the program's code, or std's proxies, which every program that makes one has.
    if own {
        if !written.is_empty() {
            cx.added_keys.own_write();
        }
        for r in &w.refs[refs..] {
            if of_reflect(cx, *r) {
                cx.added_keys.names_reflect(*r);
            }
        }
    } else if !written.is_empty() && of_reflect(cx, d) {
        cx.added_keys.reflect_writes(d);
    }
    for k in written {
        if !cx.lazy.live.any_written.contains(&k) {
            cx.lazy.live.any_written.push(k);
        }
    }
    if !own || cx.lazy.live.makes_proxies {
        return;
    }
    if let Some(proxy) = cx.prelude_adt("Proxy") {
        let is = |t: TyId| matches!(cx.ty.kind(t), TyKind::Adt(a, _) if *a == proxy);
        if !w.into_any[into_any..].iter().any(|&(t, _)| is(t)) {
            return;
        }
        cx.lazy.live.makes_proxies = true;
        // The glue of a typed proxy converts an argument or a field from `any` to each member of
        // a union, whether or not other code has a value of it (`live_types_of` for later ones).
        let seen: Vec<TyId> = cx.lazy.live.types.iter().copied().collect();
        for t in seen {
            w.types.extend(cx.union_members(t).into_iter().flatten());
        }
    }
}
