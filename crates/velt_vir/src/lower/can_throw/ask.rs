//! What lowering asks: does this instance throw, does a value of this type?

use std::rc::Rc;

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, DefId, TyId, TyKind};

use super::{CanThrow, Source};
use crate::lower::record;
use crate::lower::Cx;

/// How many instances an answer looks through before it is the function's own for any type
/// arguments (a generic function that calls itself at ever deeper ones).
const INSTANCES: usize = 400;

/// `VELT_CAN_THROW=0`: what a type says may be thrown is (to compare both).
fn off() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var_os("VELT_CAN_THROW").is_some_and(|v| v == "0"))
}

impl Cx<'_> {
    pub(in crate::lower) fn can_throw(&mut self) -> Rc<CanThrow> {
        if let Some(c) = &self.can_throw {
            return c.clone();
        }
        let c = Rc::new(CanThrow::of(self.hir.program()));
        self.can_throw = Some(c.clone());
        c
    }

    /// Does a value of the function type `t`, whose type says it may, throw?
    pub(in crate::lower) fn value_throws(&mut self, t: TyId) -> bool {
        if off() {
            return true;
        }
        record::answer("value_throws", t, || {
            let c = self.can_throw();
            c.value(self.hir.program(), &self.types, t)
        })
    }

    /// Does the instance `d<targs>`, whose type says it may, throw?
    pub(in crate::lower) fn instance_throws(&mut self, d: DefId, targs: &[TyId]) -> bool {
        if off() {
            return true;
        }
        if let Some(&yes) = self.instances_throw.get(&(d, targs.to_vec())) {
            return yes;
        }
        let _apart = record::apart();
        let yes = self.find_instance_throws(d, targs);
        self.instances_throw.insert((d, targs.to_vec()), yes);
        yes
    }

    fn find_instance_throws(&mut self, d: DefId, targs: &[TyId]) -> bool {
        let c = self.can_throw();
        if let Some(&t) = c.closures.get(&d) {
            return self.made_type_throws(t, targs);
        }
        let for_any = |d: DefId| c.fns.get(d.0 as usize).copied().unwrap_or(true);
        if !for_any(d) || c.fixed.contains(&d) || self.fn_def(d).generics == 0 {
            return for_any(d);
        }
        // Everything the instance may run is looked through: what throws in none of it doesn't.
        let mut seen = FxHashSet::default();
        let mut open = vec![Source::Fn(d, targs.to_vec())];
        while let Some(s) = open.pop() {
            if !seen.insert(s.clone()) {
                continue;
            }
            if seen.len() > INSTANCES {
                return true;
            }
            let (found, args) = match s {
                Source::Always => return true,
                Source::Slot(i, s) => match c.slots.contains(&(i, s)) {
                    true => return true,
                    false => continue,
                },
                Source::Value(t) => match self.made_type_throws(t, &[]) {
                    true => return true,
                    false => continue,
                },
                Source::Fn(f, args) => {
                    if let Some(&t) = c.closures.get(&f) {
                        match self.made_type_throws(t, &args) {
                            true => return true,
                            false => continue,
                        }
                    }
                    if !for_any(f) {
                        continue;
                    }
                    let n = match self.hir.def(f) {
                        hir::Def::Fn(f) => f.generics as usize,
                        _ => continue,
                    };
                    if n == 0 || n != args.len() || c.fixed.contains(&f) {
                        return true;
                    }
                    // Its type may say that this instance doesn't.
                    let own = self.fn_def(f).throws;
                    let own = own.map(|e| self.subst(e, &args));
                    if self.error_ty(own).is_none() {
                        continue;
                    }
                    (c.sources.get(&f), args)
                }
                Source::Inits(a, args) => {
                    let args = args.unwrap_or_default();
                    match c.inits.get(&a) {
                        Some(found) => (Some(found), args),
                        None => match c.inits_throw.contains(&a) {
                            true => return true,
                            false => continue,
                        },
                    }
                }
            };
            for s in found.into_iter().flatten() {
                let mut at = |ts: &[TyId]| ts.iter().map(|&t| self.subst(t, &args)).collect();
                open.push(match s {
                    Source::Fn(f, ts) => Source::Fn(*f, at(ts)),
                    Source::Inits(a, Some(ts)) => Source::Inits(*a, Some(at(ts))),
                    Source::Inits(a, None) => Source::Inits(*a, Some(args.clone())),
                    Source::Value(t) => Source::Value(self.subst(*t, &args)),
                    s => s.clone(),
                });
            }
        }
        false
    }

    /// Does a value of the type `t` for `targs` throw? Its canonical type says (types.rs).
    fn made_type_throws(&mut self, t: TyId, targs: &[TyId]) -> bool {
        let t = self.subst(t, targs);
        match self.kind(t) {
            TyKind::FnPtr { throws, .. } => self.error_ty(Some(throws)).is_some(),
            _ => true,
        }
    }

    /// Does slot `slot` of the interface `iface`, whose type says it may, throw?
    pub(in crate::lower) fn slot_can_throw(&mut self, iface: DefId, slot: u32) -> bool {
        if off() {
            return true;
        }
        record::answer("slot_can_throw", (iface, slot), || {
            self.can_throw().slots.contains(&(iface, slot))
        })
    }
}
