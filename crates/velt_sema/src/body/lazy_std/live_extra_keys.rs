//! Whether live code may build an object with keys its type lacks (`crate::extra_keys`, #5360),
//! which demands the hooks that keep them ([`Construct::ExtraKeys`]).

use velt_common::std_hooks::Construct;

use crate::any_iface_sites::KeySources;
use crate::ctx::Ctx;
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
    if cx.object_impls.views.extends {
        cx.lazy.live.present |= bit;
        return;
    }
    // Where conversions make views of the object, which have every key, only a record's fill
    // builds one (velt_vir `any_view.rs`, `any_record.rs`).
    if (live.makes_proxies || cx.nothing_slots) && !cx.objects.record_fills {
        return;
    }
    let (own, written) = (live.extra_targets.clone(), live.any_written.clone());
    let held: Vec<TyId> = cx.lazy.dyn_held.iter().copied().collect();
    let mut targets = crate::any_iface_sites::taken::targets(cx, &held, &written);
    (targets.types).retain(|&t| crate::extra_keys::may_keep(cx, t));
    targets.types.extend(own);
    if targets.is_none() {
        return;
    }
    let keyed = has_keyed_types(cx);
    if crate::extra_keys::may_exceed(cx, targets, held, &written, keyed) {
        cx.lazy.live.present |= bit;
    }
}

/// Has live code a record or a map?
pub(crate) fn has_keyed_types(cx: &Ctx) -> bool {
    let map = kind_bit(&TyKind::Map(TyId(0), TyId(0)));
    let record = cx.prelude_adt("Record");
    let live = &cx.lazy.live;
    live.kinds & map != 0 || record.is_some_and(|r| live.adts.contains(&r))
}

/// Notes what `d`, walked into `w` (its values held as `any` from `into_any` on), writes through
/// `any`, and whether it is the program's own code and makes a proxy. std's code may hold one in
/// a program that makes none (a promise, `JSON.parse`), whose conversions make no views then.
pub(super) fn note_dynamic(cx: &mut Ctx, d: DefId, w: &mut Walk, into_any: usize) {
    let own = program_code(cx, d);
    let mut written = std::mem::take(&mut w.any_written);
    if !own {
        KeySources::std_writes(&mut written);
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
