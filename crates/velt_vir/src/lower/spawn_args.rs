//! What one spawned call gives its task: its arguments, its receiver or the function value called,
//! and an async closure's captures. All are evaluated first, as for any other call, and then handed
//! over as one transfer (transfer.rs, std's transfer map), so an object two of them reach is one
//! object in the task too (#6555): `spawn(f(c, c))` gets one copy of `c`, twice.

use velt_sema::hir::{self, DefId, PassMode, TyId, TyKind};

use super::boxing::ShareKind;
use super::operand::proj;
use super::spawn_reach::{Meets, Reach};
use super::{cint, DropEntry, FnLower, ScopeKind};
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

    pub(super) fn ty(&self) -> TyId {
        self.ty
    }
}

/// The arguments of a spawned call, still the caller's, with their types and places in the call.
pub(super) type GivenArgs = Vec<((Operand, TyId), usize)>;

/// Values that are copied for a task as one.
pub(super) struct AsOne {
    /// Those that may reach an object another reaches.
    meeting: Vec<(Operand, TyId)>,
    /// Only when this is true (`None`: always).
    when: Option<Local>,
    /// Also where the function called has no environment, for what the transfer was told (`xfer_done`).
    told: bool,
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
    /// `captured`: which of them the call has without naming them, what a closure captured or the object a
    /// method runs on; a closure in those is reported where its maker still holds it.
    pub(super) fn transfer_given(
        &mut self,
        vals: &mut [Option<Operand>],
        owned: &[Option<TyId>],
        captured: impl Fn(usize) -> bool,
    ) {
        let done = self.let_go_now();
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
        if let ([(i, v, ty)], true) = (given.as_slice(), done.is_empty()) {
            let (i, v, ty) = (*i, v.clone(), *ty);
            vals[i] = Some(match captured(i) {
                true => self.transfer_captured(v, ty),
                false => self.transfer_spawned(v, ty),
            });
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
        self.xfer_done(&done);
        for (i, t, ty) in &temps {
            match captured(*i) {
                true => self.xfer_captured(*ty, |lw| lw.transfer_root_in_place(t.clone(), *ty)),
                false => self.xfer_given(*ty, |lw| lw.transfer_root_in_place(t.clone(), *ty)),
            }
        }
        self.xfer_end();
        for (i, t, _) in temps {
            self.take_temp(&t);
            vals[i] = Some(Operand::Copy(t));
        }
    }

    /// Begins the arguments of a spawned call. The temporaries made while they are worked out go
    /// before the transfer ([`Self::end_given`]): `new Map([["f", f]])` holds `f` only as long as
    /// the array is needed, and a closure still held when the transfer asks is reported (#7373).
    pub(super) fn start_given(&mut self) {
        self.push_scope(ScopeKind::Temps);
    }

    /// What a call runs on, the receiver or function value that `on` works out: of a spawned one
    /// (`transfer`) without the temporaries made for it, as its arguments ([`Self::start_given`]):
    /// `make(counter())(1)` is done with the counter `make` was given.
    pub(super) fn given_on(
        &mut self,
        (transfer, ty): (bool, TyId),
        on: impl FnOnce(&mut Self) -> Operand,
    ) -> Operand {
        if !transfer {
            return on(self);
        }
        self.start_given();
        let v = on(self);
        let tied = !self.owned_temp(&v);
        self.end_given(&[(v.clone(), ty)], &[], tied);
        v
    }

    /// May a promise be in what a spawned call through a function value, an interface or a class
    /// gets: `on` it runs on, or an argument of one of the types `args`?
    pub(super) fn promise_given(&mut self, on: TyId, args: &[TyId]) -> bool {
        let mut all = vec![self.sub(on)];
        for &a in args {
            all.push(self.sub(a));
        }
        self.cx.reaches_promise(all)
    }

    /// How many temporaries the innermost scope owns.
    pub(super) fn temps_owned(&self) -> usize {
        self.scopes.last().map_or(0, |s| s.drops.len())
    }

    /// Is `v` a temporary a scope owns?
    fn owned_temp(&self, v: &Operand) -> bool {
        let Operand::Copy(p) = v else { return false };
        (self.scopes.iter())
            .any(|s| (s.drops.iter()).any(|d| matches!(d, DropEntry::Temp(t, _) if t == p)))
    }

    /// Argument `v` of type `ty`, as [`Self::end_given`] may leave it, evaluated when the scope
    /// owned `before` temporaries; `None`: it may lie in one of those made for it since (`mk().b`).
    /// A plain value is read out of them here.
    pub(super) fn given_apart(&mut self, v: &Operand, ty: TyId, before: usize) -> Option<Operand> {
        let ty = self.sub(ty);
        if self.dead() || self.temps_owned() <= before || self.owned_temp(v) {
            return Some(v.clone());
        }
        if self.cx.needs_drop(ty) {
            return None;
        }
        Some(self.read_given(v, ty))
    }

    /// `v`, of type `ty`, read where it is part of something.
    pub(super) fn read_given(&mut self, v: &Operand, ty: TyId) -> Operand {
        let vt = self.cx.ty(ty);
        match v {
            Operand::Copy(p) if vt != Ty::Unit && !p.proj.is_empty() => {
                Operand::Copy(Place::local(self.copy_to_temp(v.clone(), vt)))
            }
            _ => v.clone(),
        }
    }

    /// Ends what [`Self::start_given`] began, with the arguments `given` evaluated: releases the
    /// temporaries but those that are an argument, which the scope around has now. `tied`: an
    /// argument may lie in one of them, so all stay until the statement ends.
    /// `never`: what the arguments keep for the callee's parameters (never_args.rs).
    pub(super) fn end_given(&mut self, given: &[(Operand, TyId)], never: &[Place], tied: bool) {
        let given =
            |t: &Place| (given.iter()).any(|(v, _)| matches!(v, Operand::Copy(p) if p == t));
        let keeps = |d: &DropEntry| match d {
            DropEntry::Temp(t, _) => given(t) || never.contains(t),
            _ => false,
        };
        let n = self.scopes.len();
        let drops = std::mem::take(&mut self.scopes[n - 1].drops);
        let (stay, go): (Vec<_>, Vec<_>) = drops.into_iter().partition(|d| tied || keeps(d));
        self.scopes[n - 1].drops = go;
        self.scopes[n - 2].drops.extend(stay);
        self.pop_scope();
    }

    /// Hands over what a spawned call of unknown code gets: `on`'s receiver and each of `args`
    /// (values of the given types, still the caller's), moved where it is a temporary the caller
    /// owns, else a copy, which [`transfer_copy`](Self::transfer_copy) makes, and the function
    /// value `on` is, moved when this was its last use. As one transfer where two of them may
    /// reach one object (spawn_reach.rs). `done`: the variables in cells that this function is done
    /// with (`let_go_now`).
    pub(super) fn transfer_copies(
        &mut self,
        on: &mut SpawnedOn,
        args: &mut [(Operand, TyId)],
        done: &[hir::LocalId],
    ) {
        if self.dead() {
            return;
        }
        let mut all = vec![(on.value.clone(), on.ty)];
        for (v, ty) in args.iter() {
            all.push((v.clone(), self.sub(*ty)));
        }
        let mut one = self.as_one(&all);
        let shares = one.as_ref().and_then(|o| o.when);
        if !done.is_empty() {
            // What the transfer is told of the function's variables goes for all of them.
            let meeting = one.map_or(vec![], |o| o.meeting);
            one = Some(AsOne {
                meeting,
                when: None,
                told: true,
            });
        }
        if let Some(one) = &one {
            self.when_one(one, |lw| {
                lw.xfer_begin();
                lw.xfer_done(done);
                // An object two of them are has one reference counted where its last use is one of
                // them: the copy glue looks up what others hold too.
                // One the caller owns by itself is a reference more already.
                for (v, ty) in &one.meeting {
                    if lw.owned_temp(v) {
                        continue;
                    }
                    lw.hold_share(v.clone(), *ty, shares);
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
                self.xfer_captured(ty, |lw| lw.transfer_root_in_place(at, ty));
            }
            _ => on.value = self.transfer_arg(on.value.clone(), on.ty),
        }
        for (v, ty) in args {
            let (from, ty) = (v.clone(), *ty);
            self.xfer_given(ty, |lw| *v = lw.transfer_arg(from, ty));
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

    /// Hands over `v`, of type `ty`, for a spawned call that borrows it: the temporary the caller
    /// owns itself, or a copy.
    fn transfer_arg(&mut self, v: Operand, ty: TyId) -> Operand {
        let ty = self.sub(ty);
        match &v {
            Operand::Copy(p) if self.owned_temp(&v) && !self.dead() => {
                if self.cx.root_transfers(ty) {
                    self.transfer_root_in_place(p.clone(), ty);
                }
                v
            }
            _ => self.transfer_copy(v, ty),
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
        let env = match one.told {
            // Parked for none, it would not be parked.
            true => {
                let env = self.as_usize(env);
                let none = Rvalue::Binary(BinOp::Eq, env.clone(), cint(0, Ty::U64));
                let none = self.rvalue_temp(Ty::Bool, none);
                let none = self.as_usize(none);
                self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::BitOr, env, none))
            }
            false => env,
        };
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
        Some(AsOne {
            meeting,
            when,
            told: false,
        })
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
