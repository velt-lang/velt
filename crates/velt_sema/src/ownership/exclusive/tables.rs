//! What the exclusive-access check goes by beside the body it is at: made by the whole check, kept for a
//! reload's (`super::again`).

use rustc_hash::{FxHashMap, FxHashSet};

use super::uses::{self, Aliases, Collector};
use super::{let_borrow, overlap, reentrant, runs_code, stores};
use crate::ctx::Ctx;
use crate::defs::FnKind;
use crate::hir::{Capture, Def, DefId, PassMode};

/// What the check goes by beside the body it is at: found over the whole program.
pub(super) struct Tables {
    pub(super) stores: stores::Stores,
    pub(super) value_params: crate::value_params::ValueParams,
    pub(super) replaced: overlap::Replaced,
    pub(super) written: runs_code::CodeWritten,
    /// The captures the closures that may be called again while they run got a cell for, or are counted.
    pub(super) again: reentrant::Again,
}

impl Tables {
    pub(super) fn of(cx: &mut Ctx, fns: &[DefId]) -> Tables {
        let stores = stores::param_stores(cx);
        let again = reentrant::captures(cx, &stores, fns);
        again.put(cx);
        Tables::from(cx, stores, again)
    }

    /// These, with other stores of closures alone.
    pub(super) fn with(&self, stores: stores::Stores) -> Tables {
        Tables {
            stores,
            value_params: self.value_params.clone(),
            replaced: self.replaced.clone(),
            written: self.written.clone(),
            again: Default::default(),
        }
    }

    /// Those but for the captures.
    pub(super) fn found(cx: &mut Ctx) -> Tables {
        let stores = stores::param_stores(cx);
        Tables::from(cx, stores, Default::default())
    }

    fn from(cx: &Ctx, stores: stores::Stores, again: reentrant::Again) -> Tables {
        let replaced = overlap::Replaced::of(cx, &stores);
        let written = runs_code::borrowed_code_written(cx);
        let value_params = {
            // In a check by units, std's code the program has (`lazy_std::walks`, made ready by
            // `param_stores`), asked before a definition is read (reading decodes it).
            let walked = crate::body::lazy_std::walked(cx, cx.defs.len());
            let fns = walked.into_iter().filter_map(|i| match &cx.defs[i] {
                Some(Def::Fn(f)) => Some((DefId(i as u32), f)),
                _ => None,
            });
            crate::value_params::compute(fns, &let_borrow::Checking(cx))
        };
        Tables {
            stores,
            value_params,
            replaced,
            written,
            again,
        }
    }
}

/// Does a closure among `fns` capture two variables by reference? Without one, none needs
/// [`captured_names`].
pub(super) fn captures_two(cx: &Ctx, fns: &[DefId]) -> bool {
    let by_ref = |c: &&Capture| matches!(c.mode, PassMode::Borrow | PassMode::BorrowMut);
    fns.iter().any(|&d| {
        cx.fn_info(d).kind == FnKind::Closure
            && matches!(&cx.defs[d.0 as usize], Some(Def::Fn(f)) if f.captures.iter().filter(by_ref).count() > 1)
    })
}

/// [`uses::captured_names`] of the program's closures. One in a class's field initializer or a
/// `static` block is made by no function: the walk starts at it.
pub(super) fn captured_names(
    cx: &Ctx,
    fns: &[DefId],
    value_params: &crate::value_params::ValueParams,
    stores: &stores::Stores,
) -> FxHashMap<DefId, Aliases> {
    let mut out = FxHashMap::default();
    let closure = |d: DefId| cx.fn_info(d).kind == FnKind::Closure;
    let (outer, made): (Vec<DefId>, Vec<DefId>) = fns.iter().partition(|&&d| !closure(d));
    let walk = |from: Vec<DefId>, out: &mut FxHashMap<DefId, Aliases>| {
        let mut inside = FxHashSet::default();
        for d in from {
            let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
                continue;
            };
            let col = Collector {
                cx,
                locals: &f.body.locals,
                aliases: &Aliases::default(),
                held: &FxHashMap::default(),
                value_params,
                stores,
                params: &FxHashMap::default(),
                names: false,
            };
            uses::captured_names(&col, &f.body.block, out, &mut inside);
        }
        inside
    };
    let reached = walk(outer, &mut out);
    let left: Vec<DefId> = made.into_iter().filter(|d| !reached.contains(d)).collect();
    if !left.is_empty() {
        // Each of these alone knows nothing of what is around it: only the outermost count.
        let inner = walk(left.clone(), &mut FxHashMap::default());
        walk(
            left.into_iter().filter(|d| !inner.contains(d)).collect(),
            &mut out,
        );
    }
    out
}
