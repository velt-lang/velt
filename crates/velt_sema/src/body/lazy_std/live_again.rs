//! The live set walked again after a kept check's reload (crate `kept`), and with a definition made
//! late.

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::DefId;

/// A kept check's reload (crate `kept`) checked the bodies of `defs` again, which the live set
/// walked as they were: the live code of their modules is walked again, `defs` and the closures
/// their checks made anew included, and what it reaches with it ([`super::super::reach`]). The
/// other modules' code is what it was, and what it reaches is live already. Whether that changed
/// what is live, or what lowering is told to build: anything new (std code checked or demanded
/// late, a module it cannot load) needs the cold check, which checks it in its place.
pub(crate) fn reach_again(cx: &mut Ctx, defs: &[DefId]) -> bool {
    if cx.lazy.modules.is_empty() {
        return cx.again.std_missed;
    }
    // The program's own code newly live (a closure the edit adds) is checked already; std's
    // is what the kept check may not have checked, and what lowering is told to build.
    let state = |cx: &Ctx| {
        let l = &cx.lazy.live;
        let late = &l.late;
        let std_code = |d: DefId| match &cx.info[d.0 as usize] {
            DefInfo::Fn(f) => cx.modules[f.module].is_std,
            DefInfo::Global(g) => cx.modules[g.module].is_std,
            _ => false,
        };
        let std_live = (l.live.iter()).filter(|&&d| std_code(d)).count();
        (
            (
                std_live,
                l.present,
                l.demanded,
                l.prints_float,
                (l.prints_containers, l.error_prints.found),
                l.waiting.len(),
            ),
            (cx.info.len(), cx.loads_added.len(), cx.lazy.record_hooks),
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
    let before = state(cx);
    let edited: Vec<usize> = defs.iter().filter_map(|&d| module_of(cx, d)).collect();
    walk_again(cx, defs, |m| edited.contains(&m));
    let changed = state(cx) != before || cx.again.std_missed;
    #[cfg(debug_assertions)]
    if !changed {
        let live = cx.lazy.live.live.clone();
        walk_again(cx, defs, |_| true);
        assert!(
            state(cx) == before && !cx.again.std_missed && cx.lazy.live.live == live,
            "ICE: code of a module without an edit reaches more after it"
        );
    }
    changed
}

/// The bodies `defs` were checked again in the round that checked them first (`crate::asked_facts`):
/// their live code is walked again, and what it reaches checked, as after the first check.
pub(crate) fn walk_checked(cx: &mut Ctx, defs: &[DefId]) {
    if cx.lazy.modules.is_empty() {
        return super::super::reach(cx);
    }
    let of: Vec<usize> = defs.iter().filter_map(|&d| module_of(cx, d)).collect();
    walk_again(cx, defs, |m| of.contains(&m));
}

/// The module `d`, a function or a variable, is in.
fn module_of(cx: &Ctx, d: DefId) -> Option<usize> {
    match &cx.info[d.0 as usize] {
        DefInfo::Fn(f) => Some(f.module),
        DefInfo::Global(g) => Some(g.module),
        _ => None,
    }
}

/// Walks `defs` and the program's live code of the modules `of` again.
fn walk_again(cx: &mut Ctx, defs: &[DefId], of: impl Fn(usize) -> bool) {
    let mut todo: Vec<DefId> = (cx.lazy.live.live.iter().copied())
        .filter(|&d| super::program_code(cx, d) && module_of(cx, d).is_some_and(&of))
        .collect();
    todo.extend(defs.iter().copied());
    todo.sort_unstable_by_key(|d| d.0);
    todo.dedup();
    for d in todo {
        cx.lazy.live.live.insert(d);
        cx.lazy.live.todo.push(d);
    }
    super::super::reach(cx);
}

/// Make `d` live, a definition made once the bodies are checked: [`super::super::reach`] walks it.
pub(crate) fn mark_live(cx: &mut Ctx, d: DefId) {
    if !cx.lazy.modules.is_empty() {
        super::mark(cx, d);
    }
}
