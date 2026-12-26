//! The live definitions, for lowering to check itself against.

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
        let mut live = units_walk::units_live_set(cx);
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

/// TRIAL (a field of `hir::Program` when it stays): the classes and the `stdUsed` names live code has.
pub static LIVE_SAID: std::sync::Mutex<Option<(Vec<String>, FxHashSet<DefId>)>> =
    std::sync::Mutex::new(None);

pub(crate) fn say_live(cx: &Ctx) {
    let live = &cx.lazy.live;
    let said = (live.std_noted.iter().cloned().collect(), live.adts.clone());
    *LIVE_SAID.lock().expect("ICE: LIVE_SAID") = Some(said);
}
