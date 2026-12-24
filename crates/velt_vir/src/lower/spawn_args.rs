//! What one spawned call gives its task: its arguments, its receiver or the function value called,
//! and an async closure's captures. All are evaluated first, as for any other call, and then handed
//! over as one transfer (transfer.rs, std's transfer map), so an object two of them reach is one
//! object in the task too (#6555): `spawn(f(c, c))` gets one copy of `c`, twice.

use velt_sema::hir::{self, PassMode, TyId, TyKind};

use super::boxing::ShareKind;
use super::operand::proj;
use super::FnLower;
use crate::vir::{Operand, Place, Proj, Rvalue, Ty};

/// The receiver of a spawned call through a vtable or an interface, or the function value called,
/// as the call reads it. The arguments are evaluated before it is handed over.
pub(super) struct SpawnedOn {
    /// The value, still the caller's; a function value is in a temporary of its own.
    value: Operand,
    ty: TyId,
}

impl SpawnedOn {
    pub(super) fn new(value: Operand, ty: TyId) -> SpawnedOn {
        SpawnedOn { value, ty }
    }
}

impl FnLower<'_, '_> {
    /// Does the state of an async call own its argument `a`, passed with `mode` (suspend.rs
    /// `async_arg`)?
    pub(super) fn state_owns(&mut self, a: &hir::Expr, mode: PassMode) -> bool {
        match self.vty(a.ty) {
            Ty::Unit => false,
            Ty::Agg(_) => !matches!(mode, PassMode::Borrow | PassMode::BorrowMut),
            _ => mode == PassMode::Owned || mode == PassMode::Copy && self.needs_drop(a.ty),
        }
    }

    /// Transfers `vals`, the values the state of a spawned call or async closure takes, as one;
    /// `owned` has the type of each the state owns (`None`: borrowed or a plain copy).
    pub(super) fn transfer_given(&mut self, vals: &mut [Option<Operand>], owned: &[Option<TyId>]) {
        if self.dead() {
            return;
        }
        let mut given: Vec<(usize, Operand, TyId)> = vec![];
        for (i, (v, ty)) in vals.iter().zip(owned).enumerate() {
            let (Some(v), Some(ty)) = (v, ty) else {
                continue;
            };
            let ty = self.sub(*ty);
            if self.cx.root_transfers(ty) {
                given.push((i, v.clone(), ty));
            }
        }
        if let [(i, v, ty)] = given.as_slice() {
            vals[*i] = Some(self.transfer_value(v.clone(), *ty));
            return;
        }
        // Owned by these temporaries while the transfers run, as in `transfer_value`.
        let mut temps: Vec<(usize, Place, TyId)> = vec![];
        for (i, v, ty) in given {
            let vt = self.cx.ty(ty);
            let t = self.copy_to_temp(v, vt);
            self.own_temp(t, ty);
            temps.push((i, Place::local(t), ty));
        }
        if temps.is_empty() {
            return;
        }
        self.xfer_begin();
        for (_, t, ty) in &temps {
            self.transfer_root_in_place(t.clone(), *ty);
        }
        self.xfer_end();
        for (i, t, _) in temps {
            self.take_temp(&t);
            vals[i] = Some(Operand::Copy(t));
        }
    }

    /// Hands over what a spawned call of unknown code gets, as one transfer: a copy of `on`'s
    /// receiver and of each of `args` (values of the given types, still the caller's), which
    /// [`transfer_copy`](Self::transfer_copy) makes, and the function value `on` is, moved when
    /// this was its last use.
    pub(super) fn transfer_copies(&mut self, on: &mut SpawnedOn, args: &mut [(Operand, TyId)]) {
        if self.dead() {
            return;
        }
        self.note_one_object(on.ty, args);
        let mut n = usize::from(self.cx.root_transfers(on.ty));
        for (_, ty) in args.iter() {
            let ty = self.sub(*ty);
            n += usize::from(self.cx.root_transfers(ty));
        }
        if n > 1 {
            // An object two of them are has one reference counted where its last use is one of them:
            // the copy glue looks up what others hold too.
            self.xfer_begin();
            self.hold_share(on.value.clone(), on.ty);
            for (v, ty) in args.iter() {
                let ty = self.sub(*ty);
                self.hold_share(v.clone(), ty);
            }
        }
        match self.cx.kind(on.ty) {
            // The callee's state takes its captures from the environment (an async closure copies
            // them, or shares a resource that cannot be copied, async_fn/ctor.rs `take_capture`),
            // so it gets an environment of the task's own: the function value itself when this was
            // its last use (sema made the callee a soft move; a unique environment moves), else a
            // copy.
            TyKind::Closure(_) | TyKind::FnPtr { .. } => {
                let at = self.place_of(on.value.clone(), on.ty);
                self.transfer_root_in_place(at, on.ty);
            }
            _ => on.value = self.transfer_copy(on.value.clone(), on.ty),
        }
        for (v, ty) in args {
            *v = self.transfer_copy(v.clone(), *ty);
        }
        if n > 1 {
            self.xfer_end();
        }
    }

    /// Two of the values may be one object (`f(c, c)`), though nothing else in the program shares one
    /// of its type: it is counted for this call, or each would be copied as the only one. They may
    /// have a type each: `C` and `C | null`, a class and its base, an interface.
    fn note_one_object(&mut self, on: TyId, args: &[(Operand, TyId)]) {
        let mut tys = vec![];
        for t in std::iter::once(on).chain(args.iter().map(|a| a.1)) {
            let mut t = self.sub(t);
            while let TyKind::Option(inner, _) = self.cx.kind(t) {
                t = inner;
            }
            tys.push(t);
        }
        for (i, &a) in tys.iter().enumerate() {
            for &b in &tys[i + 1..] {
                let any_class =
                    |cx: &super::Cx, t| cx.is_class(t) || matches!(cx.kind(t), TyKind::Dyn(..));
                if a == b || any_class(self.cx, a) && any_class(self.cx, b) {
                    for t in [a, b] {
                        if matches!(self.cx.share_kind(t), ShareKind::Object | ShareKind::Value) {
                            self.cx.note_share(t);
                        }
                    }
                }
            }
        }
    }

    /// Holds another reference to `v`, of type `ty`, until the transfer under way ends. Not to a
    /// function value: the one called moves with its environment where this was its last use.
    fn hold_share(&mut self, v: Operand, ty: TyId) {
        let shares = !matches!(
            self.cx.share_kind(ty),
            ShareKind::Plain | ShareKind::Promise | ShareKind::Closure
        );
        if !shares || self.cx.uncopyable(ty) || !self.cx.root_transfers(ty) {
            return;
        }
        let share = self.share_value(v, ty);
        match self.cx.ty(ty) {
            // The transfer releases it. A release here would make a pair with the share that the
            // optimizer takes out, as nothing in between is seen to read the count.
            Ty::Ptr => {
                self.defer_release(share, ty);
            }
            _ => {
                self.own_value(share, ty);
            }
        }
    }

    /// The first argument of the call on `on`, handed over: the object, an interface value's data
    /// or a function value's environment.
    pub(super) fn spawned_first(&mut self, on: SpawnedOn) -> Operand {
        let field = match self.cx.kind(on.ty) {
            TyKind::Closure(_) | TyKind::FnPtr { .. } => 1,
            TyKind::Dyn(..) => 0,
            _ => return self.rvalue_temp(Ty::Ptr, Rvalue::Use(on.value)),
        };
        let at = self.place_of(on.value, on.ty);
        let first = Operand::Copy(proj(&at, Proj::Field(field)));
        self.rvalue_temp(Ty::Ptr, Rvalue::Use(first))
    }
}
