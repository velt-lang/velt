//! What lowering asks: does this instance throw, does a value of this type?

use std::rc::Rc;

use velt_sema::hir::{DefId, TyId, TyKind};

use super::CanThrow;
use crate::lower::record;
use crate::lower::Cx;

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
        let start = std::time::Instant::now();
        let c = Rc::new(CanThrow::of(self.hir.program(), &mut self.types));
        if std::env::var_os("VELT_LOWER_PROFILE").is_some() {
            eprintln!("velt-lower: what can throw: {:?}, {c}", start.elapsed());
        }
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
            c.value(self.hir.program(), &mut self.types, t)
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
        let yes = self.find_instance_throws(d, targs);
        self.instances_throw.insert((d, targs.to_vec()), yes);
        yes
    }

    fn find_instance_throws(&mut self, d: DefId, targs: &[TyId]) -> bool {
        let c = self.can_throw();
        if let Some(&t) = c.closures.get(&d) {
            return self.made_type_throws(t, targs);
        }
        let by = c.by.get(&d).into_iter().flatten();
        c.throws(d) || by.into_iter().any(|&t| self.made_type_throws(t, targs))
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
