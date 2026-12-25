//! The live set walked again after a kept check's reload (crate `kept`).

use crate::ctx::Ctx;
use crate::defs::{BodyState, DefInfo};
use crate::hir::DefId;

/// A kept check's reload (crate `kept`) checked the bodies of `defs` again, which the live set
/// walked as they were: the program's live code is walked again, `defs` included, and what it
/// reaches with it ([`super::super::reach`]). Whether that changed what is live, or what lowering is
/// told to build: anything new (std code checked or demanded late, a module it cannot load)
/// needs the cold check, which checks it in its place.
pub(crate) fn reach_again(cx: &mut Ctx, defs: &[DefId]) -> bool {
    let program: Vec<DefId> = (cx.lazy.live.live.iter().copied())
        .filter(|&d| super::program_code(cx, d))
        .collect();
    reach_these(cx, defs, program)
}

/// [`reach_again`] over a kept program whose other code is as the walk left it: only `defs` are
/// walked again.
pub(crate) fn reach_edited(cx: &mut Ctx, defs: &[DefId]) -> bool {
    reach_these(cx, defs, vec![])
}

/// Walks `todo` and `defs` again: whether that changed what is live or built ([`reach_again`]).
fn reach_these(cx: &mut Ctx, defs: &[DefId], mut todo: Vec<DefId>) -> bool {
    if cx.lazy.modules.is_empty() {
        return cx.std_missed;
    }
    // The program's own code newly live (a closure the edit adds) is checked already; std's
    // is what the kept check may not have checked, and what lowering is told to build.
    let state = |cx: &Ctx| {
        let l = &cx.lazy.live;
        let late = &l.late;
        (
            (
                l.present,
                l.demanded,
                l.prints_float,
                l.prints_containers,
                l.waiting.len(),
            ),
            (cx.info.len(), cx.loads_added.clone(), cx.lazy.record_hooks),
            (late.defs.len(), late.constructs, late.record_conversion),
            (
                late.tasks,
                late.module_state,
                late.promises,
                late.host_text,
                late.hooks.len(),
            ),
        )
    };
    let was = cx.lazy.live.live.clone();
    let before = state(cx);
    todo.extend(defs.iter().copied());
    todo.sort_unstable_by_key(|d| d.0);
    todo.dedup();
    for d in todo {
        cx.lazy.live.live.insert(d);
        cx.lazy.live.todo.push(d);
    }
    super::super::reach(cx);
    let after = state(cx);
    // Std code newly live that the kept check checked for something else is in its program as
    // it is; any other has only a stub there.
    let missing = (cx.lazy.live.live.iter()).find(|d| {
        !was.contains(d)
            && match &cx.info[d.0 as usize] {
                DefInfo::Fn(f) => cx.modules[f.module].is_std && f.state != BodyState::Done,
                DefInfo::Global(g) => cx.modules[g.module].is_std && g.state != BodyState::Done,
                _ => false,
            }
    });
    if let Some(d) = missing {
        if std::env::var_os("VELT_WARM_UNIT").is_some() {
            eprintln!("unit: live code: {:?}", cx.try_fn(*d).map(|f| &f.name));
        }
        return true;
    }
    if std::env::var_os("VELT_WARM_UNIT").is_some() && after != before {
        eprintln!("unit: live code: {before:?} then {after:?}");
    }
    after != before || cx.std_missed
}

/// The live set as it is.
pub(crate) fn live_now<'a>(cx: &'a Ctx) -> impl Iterator<Item = DefId> + 'a {
    cx.lazy.live.live.iter().copied()
}
