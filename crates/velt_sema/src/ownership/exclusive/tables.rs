//! What the exclusive-access check goes by beside the body it is at: made by the whole check, kept for a
//! reload's (`super::again`).

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use super::fn_values::FnValues;
use super::reentrant_kept::Walks;
use super::uses::{self, Aliases, Collector};
use super::{let_borrow, overlap, reentrant, runs_code, stores};
use crate::ctx::Ctx;
use crate::defs::{DefInfo, FnKind};
use crate::hir::{Capture, Def, DefId, FnDef, PassMode};
use crate::value_params::ValueParams;

/// What the check goes by beside the body it is at: found over the whole program.
pub(super) struct Tables {
    pub(super) stores: Rc<stores::Stores>,
    pub(super) value_params: Rc<ValueParams>,
    pub(super) replaced: overlap::Replaced,
    pub(super) written: runs_code::CodeWritten,
    pub(super) values: FnValues,
    /// The captures the closures that may be called again while they run got a cell for, or are counted.
    pub(super) again: reentrant::Again,
}

impl Tables {
    /// `keep`: what the walks for the captures went by, for a reload.
    pub(super) fn of(cx: &mut Ctx, fns: &[DefId], keep: Option<&mut Walks>) -> Tables {
        let stores = stores::param_stores(cx);
        let again = reentrant::captures(cx, &stores, fns, keep);
        again.put(cx);
        Tables::from(cx, stores, again)
    }

    /// Those but for the captures.
    pub(super) fn found(cx: &mut Ctx) -> Tables {
        let stores = stores::param_stores(cx);
        Tables::from(cx, stores, Default::default())
    }

    /// Those but for the captures, of an edit after which `reach`, with the closures of each, are the functions
    /// that are other than in the program of `self` and those that reach one: asked of these alone. `None`: over
    /// the whole program. `gone`: others that are no functions any more. `ran`: what `Ctx::runs_code` and `Ctx::reaches_writes` were.
    pub(super) fn again(
        &self,
        cx: &mut Ctx,
        ran: super::stores_again::Reaching,
        reach: &[DefId],
        gone: &[DefId],
    ) -> Option<Tables> {
        let value_params = {
            let bodies: Vec<(DefId, &FnDef)> = (reach.iter())
                .filter_map(|d| match &cx.defs[d.0 as usize] {
                    Some(Def::Fn(f)) => Some((*d, f)),
                    _ => None,
                })
                .collect();
            let is_method = |name: &str| {
                cx.info.iter().any(|i| match i {
                    DefInfo::Adt(a) => a.methods.contains_key(name),
                    DefInfo::Iface(i) => i.methods.iter().any(|m| m.name == name),
                    _ => false,
                })
            };
            let calls = let_borrow::Checking(cx);
            ValueParams::again(&self.value_params, &bodies, &calls, is_method)?
        };
        let stores = super::stores_again::again(cx, &self.stores, ran, reach)?;
        let values = (self.values).again(cx, gone.iter().chain(reach).copied());
        Some(Tables {
            replaced: overlap::Replaced::of(cx, &stores, &values),
            values,
            written: runs_code::borrowed_code_written(cx),
            stores: Rc::new(stores),
            value_params: Rc::new(value_params),
            again: Default::default(),
        })
    }

    /// The first function of which these tables, those of a reload, say something else than those found over the
    /// whole program, and what: for a compiler that compares (`kept_rules::checks`). `cx` has the sets of these
    /// tables, and has them after it. `of_the_edit`: what code not known where it runs may write was asked of
    /// the edited program.
    pub(super) fn differs(&self, cx: &mut Ctx, of_the_edit: bool) -> Option<String> {
        let sets = (cx.runs_code.clone(), cx.reaches_writes.clone());
        let whole = Tables::found(cx);
        let (runs, reaches) = (
            std::mem::replace(&mut cx.runs_code, sets.0),
            std::mem::replace(&mut cx.reaches_writes, sets.1),
        );
        let paths = |t: &Tables, d: DefId| {
            t.stores.of_fn(d).map(|p| {
                let mut p: Vec<String> = p.iter().map(|p| format!("{p:?}")).collect();
                p.sort_unstable();
                p
            })
        };
        let other = self.replaced != whole.replaced || self.written != whole.written;
        if of_the_edit && other {
            return Some("what code not known where it runs may write".into());
        }
        let all = crate::body::lazy_std::walked(cx, cx.defs.len());
        all.into_iter().find_map(|i| {
            let d = DefId(i as u32);
            let Some(Def::Fn(f)) = &cx.defs[i] else {
                return None;
            };
            let what = match () {
                _ if paths(self, d) != paths(&whole, d) => "what it replaces",
                _ if cx.runs_code.contains(&d) != runs.contains(&d) => "the code it runs",
                _ if cx.reaches_writes.contains(&d) != reaches.contains(&d) => "what it writes",
                _ if self.value_params.of_args(d, f.params.len())
                    != whole.value_params.of_args(d, f.params.len()) =>
                {
                    "its params"
                }
                _ => return None,
            };
            Some(format!("{what}, of `{}`", cx.fn_info(d).name))
        })
    }

    fn from(cx: &Ctx, stores: stores::Stores, again: reentrant::Again) -> Tables {
        let values = FnValues::of(cx);
        let replaced = overlap::Replaced::of(cx, &stores, &values);
        let written = runs_code::borrowed_code_written(cx);
        let value_params = {
            // In a check by units, std's code the program has (`lazy_std::walks`, made ready by
            // `param_stores`), asked before a definition is read (reading decodes it).
            let walked = crate::body::lazy_std::walked(cx, cx.defs.len());
            let fns = walked.into_iter().filter_map(|i| match &cx.defs[i] {
                Some(Def::Fn(f)) => Some((DefId(i as u32), f)),
                _ => None,
            });
            Rc::new(crate::value_params::compute(fns, &let_borrow::Checking(cx)))
        };
        Tables {
            stores: Rc::new(stores),
            value_params,
            replaced,
            written,
            values,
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
