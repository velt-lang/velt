//! The names live code notes for `stdUsed` (`noteStdUse`, and what the check notes itself:
//! [`super::ANY_BIGINT`], [`super::ANY_COLLECTIONS`], [`super::OWN_TO_JSON`]), and the definitions with
//! a block that waits for one.

use super::OWN_TO_JSON;
use crate::ctx::Ctx;
use crate::hir::DefId;

/// Record the `noteStdUse` names a walk found, and the definitions whose `if (stdUsed(name) …)`
/// blocks it left out: such a definition is walked again, whole, once live code notes its name
/// (lowering compiles the block only then, `velt_vir` `std_used`; what lowering notes is in code
/// it builds, which is live, so it never compiles a block this left out).
pub(super) fn note_std_uses(cx: &mut Ctx, noted: Vec<String>, guarded: Vec<(String, DefId)>) {
    let own_json = noted.iter().any(|n| n == OWN_TO_JSON);
    if own_json && !cx.lazy.live.std_noted.contains(OWN_TO_JSON) {
        cx.note_dyn_members(None);
    }
    let live = &mut cx.lazy.live;
    let mut new = false;
    for n in noted {
        new |= live.std_noted.insert(n);
    }
    live.std_guarded.extend(guarded);
    if new
        || live
            .std_guarded
            .iter()
            .any(|(n, _)| live.std_noted.contains(n))
    {
        let (now, still): (Vec<_>, Vec<_>) = std::mem::take(&mut live.std_guarded)
            .into_iter()
            .partition(|(n, _)| live.std_noted.contains(n));
        live.std_guarded = still;
        live.todo.extend(now.into_iter().map(|(_, d)| d));
    }
}

/// Notes the facts std's prebuilt object notes in its code, which no walk sees (`crate::entries`).
pub(crate) fn note_facts(cx: &mut Ctx, facts: &[String]) {
    note_std_uses(cx, facts.to_vec(), vec![]);
}

/// [`note_facts`], for each entry met: nothing where they are noted.
pub(crate) fn note_new_facts(cx: &mut Ctx, facts: &[String]) {
    let noted = &cx.lazy.live.std_noted;
    if !facts.iter().all(|f| noted.contains(f)) {
        note_facts(cx, facts);
    }
}

/// Makes the hooks `hooks` live, as those a construct demands (`crate::entries`).
pub(crate) fn mark_hooks(cx: &mut Ctx, hooks: &[DefId]) {
    for &d in hooks {
        super::mark(cx, d);
    }
}

/// Walks live definition `d` again: its body is another than the one walked (`crate::entries`).
pub(crate) fn walk_again(cx: &mut Ctx, d: DefId) {
    if cx.lazy.live.live.contains(&d) {
        cx.lazy.live.todo.push(d);
    }
}
