//! Whether live code may build an object with keys its type lacks (`crate::extra_keys`, #5360),
//! which demands the hooks that keep them ([`Construct::ExtraKeys`]).

use velt_common::std_hooks::Construct;

use crate::any_iface_sites::KeySources;
use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

use super::{def_name, program_code, Walk};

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
    if live.extra_targets.is_empty() || live.present & bit != 0 {
        return;
    }
    // Where conversions make views of the object, which have every key, only a record's fill
    // builds one (velt_vir `any_view.rs`, `any_record.rs`).
    if (live.makes_proxies || cx.nothing_slots) && !cx.objects.record_fills {
        return;
    }
    let (targets, written) = (live.extra_targets.clone(), live.any_written.clone());
    let held: Vec<TyId> = cx.lazy.dyn_held.iter().copied().collect();
    if crate::extra_keys::may_exceed(cx, targets, held, &written) {
        cx.lazy.live.present |= bit;
    }
}

/// Notes what `d`, walked into `w` (its values held as `any` from `into_any` on), writes through
/// `any`, and whether it makes a proxy: as lowering counts them (velt_vir `note_proxy_new`), those
/// `Proxy`'s own module makes don't count.
pub(super) fn note_dynamic(cx: &mut Ctx, d: DefId, w: &mut Walk, into_any: usize) {
    let mut written = std::mem::take(&mut w.any_written);
    if !program_code(cx, d) {
        KeySources::std_writes(&mut written);
    }
    for k in written {
        if !cx.lazy.live.any_written.contains(&k) {
            cx.lazy.live.any_written.push(k);
        }
    }
    if cx.lazy.live.makes_proxies {
        return;
    }
    let Some(proxy) = cx.prelude_adt("Proxy") else {
        return;
    };
    let held = w.into_any[into_any..].iter();
    let makes = held
        .clone()
        .any(|(t, _)| matches!(cx.ty.kind(*t), TyKind::Adt(a, _) if *a == proxy));
    cx.lazy.live.makes_proxies = makes
        && !def_name(cx, d).is_some_and(|n| n.starts_with(velt_common::std_module!(lang_proxy)));
}
