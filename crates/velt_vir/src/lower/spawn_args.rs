//! What one spawned call gives its task: its arguments, its receiver or the function value called,
//! and an async closure's captures. All are evaluated first, as for any other call, and then handed
//! over as one transfer (transfer.rs, std's transfer map), so an object two of them reach is one
//! object in the task too (#6555): `spawn(f(c, c))` gets one copy of `c`, twice.

use velt_sema::hir::{self, DefId, PassMode, TyId, TyKind};

use super::boxing::ShareKind;
use super::operand::proj;
use super::spawn_reach::{Meets, Reach};
use super::FnLower;
use crate::vir::{BinOp, Const, Local, Operand, Place, Proj, Rvalue, Ty};

/// The receiver of a spawned call through a vtable or an interface, or the function value called,
/// as the call reads it. The arguments are evaluated before it is handed over.
pub(super) struct SpawnedOn {
    /// The value, still the caller's; a function value is in a temporary of its own.
    value: Operand,
    ty: TyId,
    /// The transfer that copied it with the arguments, which the call goes on with: the closure
    /// called copies what it captured when its state is made (`FnLower::park_call`).
    open: Option<AsOne>,
}

impl SpawnedOn {
    pub(super) fn new(value: Operand, ty: TyId) -> SpawnedOn {
        let open = None;
        SpawnedOn { value, ty, open }
    }
}

/// Values that are copied for a task as one.
pub(super) struct AsOne {
    /// Those that may reach an object another reaches.
    meeting: Vec<(Operand, TyId)>,
    /// Only when this is true (`None`: always).
    when: Option<Local>,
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

    /// `f` transfers a value of type `ty` given to a `spawn`. The transfer itself marks one whose
    /// type holds no `any` ([`FnLower::xfer_given`]); the program's own `spawn` hands over the
    /// others as what they are too.
    pub(super) fn given_any(&mut self, ty: TyId, f: impl FnOnce(&mut Self)) {
        let own = self.sub(ty);
        match !self.in_std() && self.cx.holds_any(own) {
            true => self.xfer_given(ty, f),
            false => f(self),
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
            let (i, v, ty) = (*i, v.clone(), *ty);
            self.given_any(ty, |lw| vals[i] = Some(lw.transfer_value(v, ty)));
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
            self.given_any(*ty, |lw| lw.transfer_root_in_place(t.clone(), *ty));
        }
        self.xfer_end();
        for (i, t, _) in temps {
            self.take_temp(&t);
            vals[i] = Some(Operand::Copy(t));
        }
    }

    /// Hands over what a spawned call of unknown code gets: a copy of `on`'s receiver and of each of
    /// `args` (values of the given types, still the caller's), which
    /// [`transfer_copy`](Self::transfer_copy) makes, and the function value `on` is, moved when
    /// this was its last use. As one transfer where two of them may reach one object
    /// (spawn_reach.rs).
    pub(super) fn transfer_copies(&mut self, on: &mut SpawnedOn, args: &mut [(Operand, TyId)]) {
        if self.dead() {
            return;
        }
        let mut all = vec![(on.value.clone(), on.ty)];
        for (v, ty) in args.iter() {
            all.push((v.clone(), self.sub(*ty)));
        }
        let one = self.as_one(&all);
        if let Some(one) = &one {
            self.when_one(one, |lw| {
                lw.xfer_begin();
                // An object two of them are has one reference counted where its last use is one of
                // them: the copy glue looks up what others hold too.
                for (v, ty) in &one.meeting {
                    lw.hold_share(v.clone(), *ty, one.when);
                }
            });
        }
        match self.cx.kind(on.ty) {
            // The callee's state takes its captures from the environment (an async closure copies
            // them, or shares a resource that cannot be copied, async_fn/ctor.rs `take_capture`),
            // so it gets an environment of the task's own: the function value itself when this was
            // its last use (sema made the callee a soft move; a unique environment moves), else a
            // copy.
            TyKind::Closure(_) | TyKind::FnPtr { .. } => {
                let at = self.place_of(on.value.clone(), on.ty);
                let ty = on.ty;
                self.given_any(ty, |lw| lw.transfer_root_in_place(at, ty));
            }
            _ => on.value = self.transfer_copy(on.value.clone(), on.ty),
        }
        for (v, ty) in args {
            let (from, ty) = (v.clone(), *ty);
            self.given_any(ty, |lw| *v = lw.transfer_copy(from, ty));
        }
        match self.cx.kind(on.ty) {
            TyKind::Closure(_) | TyKind::FnPtr { .. } => on.open = one,
            _ => {
                if let Some(one) = &one {
                    self.when_one(one, |lw| lw.xfer_end());
                }
            }
        }
    }

    /// `call`, the call of the function value handed over with its arguments, whose environment is
    /// `env`: a transfer still `open` is parked for it, and ends after. `throws`: it may leave by
    /// an error, as no async closure's does; the transfer ends before it then.
    pub(super) fn park_call(
        &mut self,
        open: Option<AsOne>,
        env: Operand,
        throws: bool,
        call: impl FnOnce(&mut Self) -> Operand,
    ) -> Operand {
        let Some(one) = open.filter(|_| !self.dead() && self.has_xfer()) else {
            return call(self);
        };
        if throws {
            self.when_one(&one, |lw| lw.xfer_end());
            return call(self);
        }
        self.when_one(&one, |lw| lw.park_transfer(env.clone(), true));
        let out = call(self);
        if !self.dead() {
            self.when_one(&one, |lw| lw.end_parked(env));
        }
        out
    }

    /// May something async closure `def` copies of what it captured be, or lead to, what one of its
    /// arguments does?
    pub(super) fn captures_meet_args(&mut self, def: DefId) -> bool {
        let f = self.cx.fn_def(def);
        let kept = |c: &hir::Capture| c.mode == PassMode::Owned;
        let captured: Vec<TyId> = (f.captures.iter().filter(|c| kept(c)))
            .map(|c| f.body.locals[c.inner.0 as usize].ty)
            .collect();
        let given: Vec<TyId> = (f.params.iter())
            .filter(|p| f.captures.iter().all(|c| c.inner != p.local))
            .map(|p| p.ty)
            .collect();
        let mut reach = |tys: Vec<TyId>| -> Vec<Reach> {
            (tys.into_iter())
                .map(|t| self.sub(t))
                .collect::<Vec<_>>()
                .into_iter()
                .map(|t| self.cx.reached_objects(t))
                .collect()
        };
        let (captured, given) = (reach(captured), reach(given));
        captured.iter().any(|c| {
            given.iter().any(|g| match (c, g) {
                // A function's type doesn't say what it holds.
                (Reach::Function, x) | (x, Reach::Function) => x.some(),
                _ => c.meets(g) != Meets::No,
            })
        })
    }

    /// The transfer `on` was copied in, when it is still open.
    pub(super) fn open_of(on: &mut SpawnedOn) -> Option<AsOne> {
        on.open.take()
    }

    /// Whether two of `all` may reach one object. Asked when the call runs where only two pointers
    /// tell, or whether a function value has an environment (null when it captured nothing).
    fn as_one(&mut self, all: &[(Operand, TyId)]) -> Option<AsOne> {
        let mut given = vec![];
        for (v, ty) in all {
            if self.cx.root_transfers(*ty) {
                let reach = self.cx.reached_objects(*ty);
                given.push((v.clone(), *ty, reach));
            }
        }
        let mut meets = vec![false; given.len()];
        let mut certain = false;
        // Pairs that may be the same object, and no more.
        let mut same = vec![];
        for i in 0..given.len() {
            for j in i + 1..given.len() {
                let m = given[i].2.meets(&given[j].2);
                if m == Meets::No {
                    continue;
                }
                (meets[i], meets[j]) = (true, true);
                self.note_one_object(given[i].1, given[j].1);
                match m {
                    Meets::IfSame => same.push((i, j)),
                    _ => certain = true,
                }
            }
        }
        let fns: Vec<bool> = given
            .iter()
            .map(|g| matches!(g.2, Reach::Function))
            .collect();
        // With a function value among them, any of the others may be in its environment.
        let any_fn = fns.contains(&true) && given.iter().filter(|g| g.2.some()).count() > 1;
        if !certain && same.is_empty() && !any_fn {
            return None;
        }
        let when = (!certain).then(|| {
            let flag = self.temp(Ty::Bool);
            let no = Operand::Const(Const::Bool(false), Ty::Bool);
            self.assign(Place::local(flag), Rvalue::Use(no));
            for (i, j) in same {
                let a = self.given_pointer(&given[i].0, given[i].1);
                let b = self.given_pointer(&given[j].0, given[j].1);
                let one = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, a, b));
                self.set_when(one, flag);
            }
            for (g, _) in given.iter().zip(&fns).filter(|(_, f)| any_fn && **f) {
                let at = self.place_of(g.0.clone(), g.1);
                let env = Operand::Copy(proj(&at, Proj::Field(1)));
                let env = self.rvalue_temp(Ty::Ptr, Rvalue::Use(env));
                let has = self.non_null(env);
                self.set_when(has, flag);
            }
            flag
        });
        let meeting = (given.into_iter().zip(meets))
            .filter(|(g, m)| *m || any_fn && !matches!(g.2, Reach::Function))
            .map(|(g, _)| (g.0, g.1))
            .collect();
        Some(AsOne { meeting, when })
    }

    fn set_when(&mut self, cond: Operand, flag: Local) {
        let done = self.new_block();
        self.when(cond, done);
        self.assign(Place::local(flag), Rvalue::Use(Self::ctrue()));
        self.goto(done);
        self.switch_to(done);
    }

    /// The pointer to the object `v` of type `ty` is: an interface value's data, or itself.
    fn given_pointer(&mut self, v: &Operand, ty: TyId) -> Operand {
        let v = match self.cx.kind(ty) {
            TyKind::Dyn(..) => {
                let at = self.place_of(v.clone(), ty);
                Operand::Copy(proj(&at, Proj::Field(0)))
            }
            _ => v.clone(),
        };
        self.rvalue_temp(Ty::Ptr, Rvalue::Use(v))
    }

    /// Runs `then` where the values are copied as one.
    fn when_one(&mut self, one: &AsOne, then: impl FnOnce(&mut Self)) {
        let Some(flag) = one.when else {
            return then(self);
        };
        let done = self.new_block();
        self.when(Operand::Copy(Place::local(flag)), done);
        then(self);
        self.goto(done);
        self.switch_to(done);
    }

    /// Values of types `a` and `b` may be one object (`f(c, c)`), though nothing else in the program
    /// shares one of its type: it is counted for this call, or each would be copied as the only
    /// one. They may have a type each: `C` and `C | null`, a class and its base, an interface.
    fn note_one_object(&mut self, a: TyId, b: TyId) {
        for mut t in [a, b] {
            while let TyKind::Option(inner, _) = self.cx.kind(t) {
                t = inner;
            }
            if matches!(self.cx.share_kind(t), ShareKind::Object | ShareKind::Value) {
                self.cx.note_share(t);
            }
        }
    }

    /// Holds another reference to `v`, of type `ty`, until the transfer under way ends. Not to a
    /// function value: the one called moves with its environment where this was its last use.
    /// `when`: only where that is true.
    fn hold_share(&mut self, v: Operand, ty: TyId, when: Option<Local>) {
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
            vt => {
                let at = self.copy_to_temp(share, vt);
                match when {
                    Some(flag) => self.own_flagged(Place::local(at), ty, flag),
                    None => self.own_temp(at, ty),
                }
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
