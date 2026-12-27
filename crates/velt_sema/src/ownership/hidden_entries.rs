//! The rest entries of hidden arrows and wrappers (`hir::FnWrapped::Entry`,
//! `body/expr/hidden_entry.rs`) run on their closure's environment, so they capture as it does.
//! The passes before this one find closures where their enclosing body makes them (an entry is
//! made nowhere: it is never a value of its own), and change a closure's capture modes
//! (`local_closures`, `fn_values`) or make its captured variables cells (`cells`). This pass,
//! after them, gives each entry its closure's capture modes and cells.

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::hir::{Def, DefId, FnWrapped, LocalId, PassMode};

/// Give each rest entry its closure's capture modes, escaping and cells (module docs).
pub(crate) fn sync_hidden_entries(cx: &mut Ctx) {
    let base = match cx.units_stage {
        crate::units::Stage::App => cx.unit_base,
        _ => 0,
    };
    let mut pairs: Vec<(DefId, DefId)> = (cx.generic_fns.wrappers.iter())
        .filter_map(|(e, w)| match w {
            // One of std's unit has them from that unit's own check, which wrote them down.
            FnWrapped::Entry(s) if e.0 >= base => Some((*s, *e)),
            _ => None,
        })
        // Those of a finished unit have them from its own check.
        .filter(|(_, e)| !cx.is_frozen(*e))
        .collect();
    pairs.sort_unstable();
    let mut cells: FxHashMap<DefId, FxHashSet<LocalId>> = FxHashMap::default();
    for (s, e) in pairs {
        let Some(Def::Fn(sf)) = &cx.defs[s.0 as usize] else {
            continue;
        };
        let caps: Vec<(PassMode, bool)> = (sf.captures.iter())
            .map(|c| (c.mode, sf.body.locals[c.inner.0 as usize].boxed))
            .collect();
        let escaping = cx.fn_info(s).escaping;
        let Some(Def::Fn(ef)) = &mut cx.defs[e.0 as usize] else {
            continue;
        };
        // Captures of other variables: lowering refuses the pair (an internal error).
        if ef.captures.len() != caps.len() {
            continue;
        }
        for (k, &(mode, boxed)) in caps.iter().enumerate() {
            ef.captures[k].mode = mode;
            ef.params[k].mode = mode;
            let inner = ef.captures[k].inner;
            if boxed && !ef.body.locals[inner.0 as usize].boxed {
                cells.entry(e).or_default().insert(inner);
            }
        }
        cx.fn_info_mut(e).escaping = escaping;
    }
    if !cells.is_empty() {
        super::box_cells(cx, &cells);
    }
}
