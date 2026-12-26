//! What lowering asks: does this instance throw, does a value of this type?

use std::rc::Rc;

use velt_common::Span;
use velt_sema::hir::{DefId, TyId, TyKind};

use super::CanThrow;
use crate::lower::glue::SlotKey;
use crate::lower::record::{self, Overview};
use crate::lower::{ice, Cx, FnLower};

/// `VELT_CAN_THROW=0`: what a type says may be thrown is (to compare both).
fn off() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OFF.get_or_init(|| std::env::var_os("VELT_CAN_THROW").is_some_and(|v| v == "0"))
}

/// `VELT_CAN_THROW=why`: each instance's answer, as it is asked.
pub(super) fn explains() -> bool {
    static WHY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *WHY.get_or_init(|| std::env::var_os("VELT_CAN_THROW").is_some_and(|v| v == "why"))
}

/// `VELT_CAN_THROW=strict`: a function that throws where the answer was that it doesn't ends the
/// compiler (the goldens run so), instead of a pass more.
fn strict() -> bool {
    static STRICT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *STRICT.get_or_init(|| std::env::var_os("VELT_CAN_THROW").is_some_and(|v| v == "strict"))
}

impl Cx<'_> {
    /// An error leaves the function being lowered, which was found to throw nothing.
    pub(in crate::lower) fn miss(&mut self) {
        let Some(d) = self.cur_def else {
            ice("an error leaves code of no function, which can_throw did not find")
        };
        let name = &self.fn_def(d).name;
        if strict() || self.counted_missed.contains(&d) {
            ice(format_args!(
                "`{name}` throws, which can_throw did not find"
            ));
        }
        if explains() {
            eprintln!("can_throw: missed that {name} throws");
        }
        self.missed.insert(d);
    }

    /// Counts what the pass that ends missed, for the next one: were there any?
    pub(in crate::lower) fn count_missed(&mut self) -> bool {
        if self.missed.is_empty() {
            return false;
        }
        self.counted_missed.append(&mut self.missed);
        self.can_throw = None;
        #[cfg(test)]
        super::missing::missed();
        true
    }

    /// In a debug compiler: what the pass before found of what can throw is what this one would find.
    /// It goes by the checked program and the functions whose errors a pass missed, which are handed
    /// on with it.
    pub(in crate::lower) fn check_can_throw(&mut self) {
        let Some(had) = self.can_throw.clone().filter(|_| cfg!(debug_assertions)) else {
            return;
        };
        let o = crate::lower::record::between();
        let again = CanThrow::of(self.hir.program(o), &mut self.types, &self.counted_missed);
        if !had.same(&again) {
            ice("what can throw is another in this pass");
        }
    }

    pub(in crate::lower) fn can_throw(&mut self, o: Overview<'_>) -> Rc<CanThrow> {
        if let Some(c) = &self.can_throw {
            return c.clone();
        }
        let start = std::time::Instant::now();
        let c = Rc::new(CanThrow::of(
            self.hir.program(o),
            &mut self.types,
            &self.counted_missed,
        ));
        if std::env::var_os("VELT_LOWER_PROFILE").is_some() {
            eprintln!("velt-lower: what can throw: {:?}, {c}", start.elapsed());
        }
        self.can_throw = Some(c.clone());
        c
    }

    /// Does a value of the function type `t`, or a step of a generator of the type `t`, whose
    /// type says it may, throw?
    pub(in crate::lower) fn value_throws(&mut self, t: TyId) -> bool {
        if off() {
            return true;
        }
        record::answer("value_throws", t, |o| {
            let c = self.can_throw(o);
            let known = c.values.borrow().get(&t).copied();
            let yes = c.value(self.hir.program(o), &mut self.types, t);
            if explains() {
                let of = c.explain(self.hir.program(o), &mut self.types, t);
                eprintln!(
                    "can_throw: {t:?} {:?}: {yes} (solved: {known:?}): {of}",
                    self.kind(t)
                );
            }
            yes
        })
    }

    /// Does the instance `d<targs>`, whose type says it may, throw?
    pub(in crate::lower) fn instance_throws(&mut self, d: DefId, targs: &[TyId]) -> bool {
        if off() {
            return true;
        }
        // Whoever asks says so (record.rs), also of what is found already.
        record::answer("instance_throws", (d, targs), |o| {
            if let Some(&yes) = self.instances_throw.get(&(d, targs.to_vec())) {
                return yes;
            }
            let yes = self.find_instance_throws(o, d, targs);
            self.explain_instance(o, d, targs, yes);
            self.instances_throw.insert((d, targs.to_vec()), yes);
            yes
        })
    }

    /// Prints the answer of an instance for `VELT_CAN_THROW=why`.
    fn explain_instance(&mut self, o: Overview<'_>, d: DefId, targs: &[TyId], yes: bool) {
        if explains() {
            let c = self.can_throw(o);
            let by: Vec<_> = c.by.get(&d).into_iter().flatten().copied().collect();
            let types = |ts: &[TyId]| {
                ts.iter()
                    .map(|t| format!("{:?}", self.kind(*t)))
                    .collect::<Vec<_>>()
            };
            eprintln!(
                "can_throw: {} {:?}: {yes} (whatever: {}, by {:?}, closure {})",
                self.fn_def(d).name,
                types(targs),
                c.throws(d),
                types(&by),
                c.closures.contains_key(&d),
            );
        }
    }

    /// May the body of the async function `d` throw? Its promise's type says so of every one's in
    /// a program with one error type for all (promise_payloads.rs), and its layout goes by that.
    pub(in crate::lower) fn body_throws(&mut self, d: DefId) -> bool {
        off() || record::answer("body_throws", d, |o| self.can_throw(o).bodies.contains(&d))
    }

    /// The function type of closure `d`, in its own terms.
    pub(in crate::lower) fn closure_type(&mut self, d: DefId) -> Option<TyId> {
        record::answer("closure_type", d, |o| {
            self.can_throw(o).closures.get(&d).copied()
        })
    }

    /// Did velt_sema count the operation at `at` as one that throws by itself?
    pub(in crate::lower) fn counted_throwing(&mut self, at: Span) -> bool {
        record::answer("counted_throwing", at, |o| {
            self.hir.program(o).throwing_ops.contains(&at)
        })
    }

    /// Has the generator function `d` a `finally` that may throw ([`scan::finally_may_throw`])?
    pub(in crate::lower) fn finally_may_throw(&mut self, d: DefId) -> bool {
        record::answer("finally_may_throw", d, |o| {
            super::finally_may_throw(self.hir.program(o), &self.fn_def(d).body.block)
        })
    }

    fn find_instance_throws(&mut self, o: Overview<'_>, d: DefId, targs: &[TyId]) -> bool {
        let c = self.can_throw(o);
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
            TyKind::Adt(_, args) if args.len() > 1 => {
                self.error_ty(Some(args[1])).is_some() && self.value_throws(t)
            }
            _ => true,
        }
    }

    /// Does slot `slot` of the interface `iface`, whose type says it may, throw?
    pub(in crate::lower) fn slot_can_throw(&mut self, iface: DefId, slot: u32) -> bool {
        if off() {
            return true;
        }
        record::answer("slot_can_throw", (iface, slot), |o| {
            self.can_throw(o).slots.contains(&(iface, slot))
        })
    }

    /// The code of `d<targs>` goes where callers know only the type `place`, by which it throws
    /// as `says`. They must agree: a caller that expects a plain result has no place for an error,
    /// and the function would write over its frame. A wrong answer stops the compiler here, in
    /// every build.
    pub(in crate::lower) fn meets(
        &mut self,
        d: DefId,
        targs: &[TyId],
        says: Option<TyId>,
        place: &str,
    ) {
        let own = self.call_sig(d, targs).1;
        if own.is_some() != says.is_some() {
            let (yes, no) = match own {
                Some(_) => ("throws", "one that doesn't"),
                None => ("doesn't throw", "one that does"),
            };
            ice(format_args!(
                "`{}` {yes}, and {place} takes it for {no} (can_throw)",
                self.fn_def(d).name
            ));
        }
    }

    /// [`meets`](Self::meets) of the methods of class `cls`'s table and those they override, whose
    /// callers ask the method of the class they know.
    pub(in crate::lower) fn overrides_meet(&mut self, cls: TyId) {
        let TyKind::Adt(d, _) = self.kind(cls) else {
            return;
        };
        let Some(base) = self.bases_of(cls).first().copied() else {
            return;
        };
        let TyKind::Adt(b, _) = self.kind(base) else {
            return;
        };
        let (own, over) = (&self.adt_def(d).vtable, &self.adt_def(b).vtable);
        for (&m, &o) in own.iter().zip(over).filter(|(m, o)| m != o) {
            let targs = self.method_targs(o, base);
            let says = self.call_sig(o, &targs).1;
            let targs = self.method_targs(m, cls);
            self.meets(m, &targs, says, "a class's table");
        }
    }

    /// [`meets`](Self::meets) of method `m`, in slot `slot` of the table of implementation `index`
    /// for `ty`.
    pub(in crate::lower) fn slot_meets(
        &mut self,
        index: u32,
        slot: u32,
        m: (DefId, &[TyId]),
        ty: TyId,
    ) {
        let iargs = self.impl_iface_args(index, ty);
        let iface = self.hir.imp(index).iface;
        self.entry_meets(&(iface, iargs, slot), m);
    }

    /// What slot `slot` of implementation `index` for `ty` throws where its method `m` is a
    /// generator, whose call throws nothing (solve.rs leaves it out of the slot's answer).
    pub(in crate::lower) fn slot_adds_errors(
        &mut self,
        index: u32,
        slot: u32,
        m: DefId,
        ty: TyId,
    ) -> Option<TyId> {
        if !self.fn_def(m).is_generator {
            return None;
        }
        let iargs = self.impl_iface_args(index, ty);
        let iface = self.hir.imp(index).iface;
        self.slot_throws(iface, slot, &iargs)
    }

    /// [`meets`](Self::meets) of the code `d<targs>` in a table's slot.
    pub(in crate::lower) fn entry_meets(&mut self, key: &SlotKey, (d, targs): (DefId, &[TyId])) {
        let says = self.slot_throws(key.0, key.2, &key.1);
        self.meets(d, targs, says, "an interface's table");
    }
}

impl FnLower<'_, '_> {
    /// `d<targs>` called through a bound gives a function value where the call has one of type
    /// `ty`: both types must say the same of whether it throws (see [`Cx::meets`]).
    pub(in crate::lower) fn same_function_type(&mut self, d: DefId, targs: &[TyId], ty: TyId) {
        let (gives, has) = (self.cx.call_sig(d, targs).0, self.sub(ty));
        let throws = |cx: &mut Cx<'_>, t: TyId| match cx.kind(t) {
            TyKind::FnPtr { throws, .. } => Some(cx.error_ty(Some(throws)).is_some()),
            _ => None,
        };
        let (Some(gives), Some(has)) = (throws(self.cx, gives), throws(self.cx, has)) else {
            return;
        };
        if gives != has {
            ice(format_args!(
                "the function `{}` gives is taken for one that {} (can_throw)",
                self.cx.fn_def(d).name,
                if has { "throws" } else { "doesn't throw" }
            ));
        }
    }
}
