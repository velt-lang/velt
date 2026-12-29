//! The live definitions, for lowering to check itself against, and the modules of definitions.

use super::*;

/// The live definitions for lowering to check against (`hir::Program::live`), when it does, with
/// the definitions made since [`finish`]: the forwarders of an interface converted to another
/// (`Ctx::upcast_tables`), made once ownership is settled, so that a hook can no longer be
/// checked. Each reads a field or a getter and calls what it holds, so they demand nothing; this
/// asserts it. A release compiler doesn't walk them.
pub(crate) fn live_defs(cx: &mut Ctx, unchecked: &FxHashSet<DefId>) -> Option<FxHashSet<DefId>> {
    // A build by units: std's definitions the units walk finds (`units_live_set`), and every
    // definition of the app's stage, so lowering checks it builds no std code that walk missed.
    let asked = std::env::var_os("VELT_LIVE_CHECK").is_some_and(|v| v != "0");
    if cx.units && cx.units_stage == crate::units::Stage::App && asked {
        let mut live = units_walk::units_live_set(cx).set().clone();
        live.extend((cx.unit_base..cx.info.len() as u32).map(DefId));
        live.extend(cx.entries.keys());
        return Some(live.difference(unchecked).copied().collect());
    }
    if !cx.lazy.live.check || cx.lazy.modules.is_empty() {
        return None;
    }
    // A stub has a signature and no code. Not walked, and not live.
    let live = &mut cx.lazy.live;
    live.todo.retain(|d| !unchecked.contains(d));
    live.live.extend(unchecked);
    live.opened = None;
    walk_set(cx);
    let (before, now) = (cx.lazy.live.demanded, cx.lazy.live.present);
    if let Some(h) = newly_demanded(before, now).next() {
        panic!(
            "ICE: a definition made after ownership demands the hook `{}`",
            h.name
        );
    }
    Some(cx.lazy.live.live.difference(unchecked).copied().collect())
}

/// The module of function `f`.
pub(in crate::body::lazy_std) fn fn_module(cx: &Ctx, f: DefId) -> Option<usize> {
    match cx.info.get(f.0 as usize) {
        Some(DefInfo::Fn(i)) => Some(i.module),
        _ => None,
    }
}

/// May method `m` of `owner` (a class or struct, if any) be live in a walk
/// of std's unit ([`Live::units_loaded`])? Lazy std has an extension's or implementation's
/// methods only once it loaded their module: `std/test/suite`'s `extend<T> T` gives every type a
/// `[SETTLE]` method, which a program that never imports `velt/test` hasn't. A class's own
/// methods are in its module, which is there with it.
pub(in crate::body::lazy_std) fn loaded_for(cx: &Ctx, m: DefId, owner: Option<DefId>) -> bool {
    let loaded = &cx.lazy.live.units_loaded;
    if loaded.is_empty() {
        return true;
    }
    let Some(module) = fn_module(cx, m) else {
        return true;
    };
    let owner_module = owner.and_then(|o| match cx.info.get(o.0 as usize) {
        Some(DefInfo::Adt(a)) => Some(a.module),
        _ => None,
    });
    owner_module == Some(module) || loaded.get(module).copied().unwrap_or(true)
}
