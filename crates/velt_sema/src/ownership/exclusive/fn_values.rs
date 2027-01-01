//! What the program's function values (closures, named functions and methods used as values) write of their params
//! and captures: a call through a function value does not raise its caller's modes, so a param handed to one stays
//! `Borrow` while the callee writes it (`LocalDef::mutable`, or a method's `this` inferred `BorrowMut`; #4580).
//!
//! Each tells it by its own body and modes, so a reload asks those alone that an edit made others
//! ([`FnValues::again`]): reading a body that was put away unpacks it.

use rustc_hash::{FxHashMap, FxHashSet};

use super::runs_code::{param_bounds, FnValueWrites};
use crate::ctx::Ctx;
use crate::defs::{DefInfo, FnKind};
use crate::hir::{Def, DefId, PassMode, TyId};

#[derive(Clone, Default)]
pub(super) struct FnValues {
    /// Those that write something, with the types of what they write.
    writes: FxHashMap<DefId, Vec<TyId>>,
    /// The functions made values by their names that were asked.
    named: FxHashSet<DefId>,
}

fn is_closure(cx: &Ctx, d: DefId) -> bool {
    matches!(&cx.info[d.0 as usize], DefInfo::Fn(f) if f.kind == FnKind::Closure)
}

impl FnValues {
    /// Of the whole program.
    pub(super) fn of(cx: &Ctx) -> FnValues {
        let mut out = FnValues::default();
        let named = || cx.fn_values.iter().map(|(d, ..)| *d);
        // By units, of std's unit the functions made values and its closures, as its summary lists
        // them (reading every definition decodes it).
        match cx.units_stage {
            crate::units::Stage::App => {
                let base = cx.unit_base;
                let of_unit = (named().chain(cx.unit_sums.closures.iter().copied()))
                    .filter(|d| d.0 < base && crate::body::lazy_std::exists(cx, *d));
                let own = (base..cx.defs.len() as u32).map(DefId);
                of_unit.for_each(|d| out.ask(cx, d));
                (own.filter(|d| is_closure(cx, *d))).for_each(|d| out.ask(cx, d));
            }
            _ => {
                let all = (0..cx.defs.len() as u32).map(DefId);
                (all.filter(|d| is_closure(cx, *d))).for_each(|d| out.ask(cx, d));
            }
        }
        out.ask_named(cx);
        out
    }

    /// Of an edit after which `other` alone are others than in the program of `self`.
    pub(super) fn again(&self, cx: &Ctx, other: impl Iterator<Item = DefId>) -> FnValues {
        let mut out = self.clone();
        for d in other {
            out.writes.remove(&d);
            out.named.remove(&d);
            if is_closure(cx, d) {
                out.ask(cx, d);
            }
        }
        out.ask_named(cx);
        out
    }

    fn ask_named(&mut self, cx: &Ctx) {
        for (d, ..) in &cx.fn_values {
            if self.named.insert(*d) {
                self.ask(cx, *d);
            }
        }
    }

    /// Written: marked `mutable` when its function was demoted for being a value, or still
    /// `BorrowMut` (a generic function's value goes through a wrapper, which keeps it).
    fn ask(&mut self, cx: &Ctx, d: DefId) {
        let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            return;
        };
        let info = cx.fn_info(d);
        let (locals, modes) = (&f.body.locals, &info.params);
        let first = f.params.len().saturating_sub(modes.len());
        let this = (info.this.as_ref()).is_some_and(|t| t.mode == PassMode::BorrowMut);
        let written: Vec<TyId> = (f.params.iter().enumerate())
            .filter(|(k, p)| {
                locals.get(p.local.0 as usize).is_some_and(|l| l.mutable)
                    || (k.checked_sub(first).and_then(|k| modes.get(k)))
                        .is_some_and(|m| m.mode == PassMode::BorrowMut)
            })
            .map(|(_, p)| p.ty)
            .chain(f.self_ty.filter(|_| this))
            .collect();
        if !written.is_empty() {
            self.writes.insert(d, written);
        }
    }

    /// What those write that `keep` says: each type with the type arguments of its instance, which it may write: a
    /// named function used as a value counts once per instance (`bumpT` as a `(x: C) => number` writes a `C`).
    /// Where the instance is not known, a type parameter a written type mentions stands for its
    /// bound ([`param_bounds`]): returned apart, the interfaces bounding one with their arguments.
    pub(super) fn writes(&self, cx: &Ctx, keep: impl Fn(DefId) -> bool) -> FnValueWrites {
        let mut named: FxHashMap<DefId, Vec<&Vec<TyId>>> = FxHashMap::default();
        for (d, args, _) in &cx.fn_values {
            if self.writes.contains_key(d) {
                named.entry(*d).or_default().push(args);
            }
        }
        let (mut out, mut ifaces) = (vec![], vec![]);
        let mut all: Vec<(&DefId, &Vec<TyId>)> = self.writes.iter().collect();
        all.sort_unstable_by_key(|(d, _)| **d);
        let none = vec![];
        for (&d, written) in all {
            let instances = match named.remove(&d) {
                Some(args) => args,
                None if is_closure(cx, d) => vec![&none],
                // No value any more.
                None => continue,
            };
            if !keep(d) {
                continue;
            }
            for args in instances {
                param_bounds(cx, d, written, args, &mut out, &mut ifaces);
                out.extend(written.iter().map(|&t| (t, args.clone())));
            }
        }
        (out, ifaces)
    }
}
