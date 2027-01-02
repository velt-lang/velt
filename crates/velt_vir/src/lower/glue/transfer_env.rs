//! Transfer glue for function values (glue/transfer.rs): a closure's environment carries its
//! own transfer entry (`build_env_transfer`, the env header's third word), which moves a unique
//! environment, copies a shared one, and gives the environment captured variables' cells of
//! its own. Called with a tagged pointer, it runs the many-threads check instead (many.rs).

use velt_sema::hir::{DefId, LocalId, PassMode, TyId};

use super::transfer::NO_TRANSFER;
use crate::lower::any::TAG_OBJECT;
use crate::lower::cells::CellCheck;
use crate::lower::closure::closure_name;
use crate::lower::closure::way_back::WayBack;
use crate::lower::kept::About;
use crate::lower::operand::proj;
use crate::lower::rw_calls::LockCall;
use crate::lower::{cfunc, cint, Cx, FnLower, Work};
use crate::vir::{BinOp, Function, Local, Operand, Place, Proj, Rvalue, Terminator, Ty};

/// The tag of an environment pointer given to its transfer entry for a call's copy, beside the
/// many-threads check's low bit (many.rs). Environments are aligned to 8.
const ASK_CALL_COPY: i128 = 2;

impl<'c, 'h> FnLower<'c, 'h> {
    /// `{ code, env }`: a heap env goes through its transfer entry; a null env (no captures)
    /// or one without a transfer entry (a frame env, closure.rs) has nothing of its own to move.
    pub(super) fn transfer_closure(&mut self, place: &Place) {
        self.keep_before_transfer(place);
        let envp = proj(place, Proj::Field(1));
        let (env, bit) = self.closure_env(place);
        let done = self.new_block();
        let nn = self.non_null(env.clone());
        self.when(nn, done);
        // The transfer entry, not the drop entry, tells: a frame env that owns captures has a
        // drop entry (its frame drop) but never a transfer entry.
        let f = self.env_transfer_entry(env.clone());
        let has = self.non_null(f.clone());
        self.when(has, done);
        let new = self.call_entry(f, vec![env], vec![Ty::Ptr], Ty::Ptr);
        let new = self.retag_env(new, bit);
        self.assign(envp, Rvalue::Use(new));
        self.goto(done);
        self.switch_to(done);
    }

    /// What a call of a `shared` function runs on, from its environment `env`'s transfer `entry`:
    /// a copy for the caller to drop, or null when the code copies what it captured itself.
    pub(in crate::lower) fn env_call_copy(&mut self, entry: Operand, env: Operand) -> Operand {
        let asked = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Binary(BinOp::PtrAdd, env, cint(ASK_CALL_COPY, Ty::I64)),
        );
        self.call_entry(entry, vec![asked], vec![Ty::Ptr], Ty::Ptr)
    }

    /// Prologue of an environment's transfer entry: returns from the entry when `p` has the tag
    /// asking for a call's copy.
    fn answer_asked(&mut self, p: Operand, ask: i128, answer: impl FnOnce(&mut Self, Operand)) {
        let bits = self.rvalue_temp(Ty::U64, Rvalue::Cast(p.clone(), Ty::U64));
        let low = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::BitAnd, bits, cint(ask, Ty::U64)),
        );
        let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, low, cint(0, Ty::U64)));
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(is, yes, no);
        self.switch_to(yes);
        let untagged = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Binary(BinOp::PtrAdd, p, cint(-ask, Ty::I64)),
        );
        answer(self, untagged);
        self.switch_to(no);
    }

    /// The transfer entry of heap env `env`: it follows the drop and clone entries
    /// (closure.rs `ENV_HEADER`).
    pub(in crate::lower) fn env_transfer_entry(&mut self, env: Operand) -> Operand {
        let (word, _) = self.cx.size_align(Ty::Ptr);
        let tp = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Binary(BinOp::PtrAdd, env, cint(2 * i128::from(word), Ty::I64)),
        );
        let tpp = self.operand_place(tp, Ty::Ptr);
        self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Use(Operand::Copy(proj(&tpp, Proj::Deref(Ty::Ptr)))),
        )
    }

    /// Prologue answering for a call's copy: the environment copied, with one transfer scope for the
    /// whole environment, so an object reached twice is copied once and a cycle is copied as a cycle
    /// (std's transfer map); null for an async closure that copies for itself (`copy` false).
    fn answer_call_copy(
        &mut self,
        here: Operand,
        def: DefId,
        targs: &[TyId],
        caps: &[(u32, PassMode, TyId)],
        copy: bool,
    ) {
        let owned: Vec<TyId> = (caps.iter())
            .filter(|(_, mode, _)| *mode == PassMode::Owned)
            .map(|c| c.2)
            .collect();
        let counted: Vec<TyId> = (owned.iter().copied())
            .filter(|&ty| self.cx.holds_counted(ty))
            .collect();
        let copier = cfunc(self.cx.func(Work::EnvClone(def, targs.to_vec())));
        self.answer_asked(here, ASK_CALL_COPY, |lw, e| {
            let copy = match copy {
                true => {
                    // Each owned capture is a transfer root, whether this pass counts its
                    // parts or not (`Cx::root_transfers`).
                    for t in &owned {
                        lw.cx.note_transfer(*t);
                    }
                    if !counted.is_empty() {
                        lw.xfer_begin();
                    }
                    let copy = lw.call_entry(copier, vec![e], vec![Ty::Ptr], Ty::Ptr);
                    if !counted.is_empty() {
                        lw.xfer_end();
                    }
                    copy
                }
                false => cint(0, Ty::Ptr),
            };
            lw.terminate(Terminator::Return(copy));
        });
    }

    /// `(env: ptr) -> ptr` of closure `(def, targs)`: a shared env is first deep-copied (its
    /// clone entry; the sender's reference released); then the env — now unique — has its
    /// owned captures transferred and every captured variable's cell made its own (a cell the
    /// creator still shares is copied: the task's assignments stay in the task, as with any
    /// copy).
    pub(in crate::lower) fn build_env_transfer(
        cx: &'c mut Cx<'h>,
        def: DefId,
        targs: &[TyId],
    ) -> Function {
        let mut lw = FnLower::bare(cx, targs.to_vec());
        let env = lw.new_local(Ty::Ptr, Some("env".into()));
        let ea = lw.cx.env_agg(def, targs);
        let out = lw.temp(Ty::Ptr);
        lw.assign(
            Place::local(out),
            Rvalue::Use(Operand::Copy(Place::local(env))),
        );
        let caps = lw.value_captures(def);
        let cells = lw.cell_captures(def);
        let sym = format!(
            "_Genv_transfer_{}",
            lw.cx.instance_symbol(&closure_name(lw.cx.hir, def), targs)
        );
        if let Some(name) = lw.weak_capture_name(def) {
            // Its slot belongs to this task's weak core (weak_captures.rs). Sema rejects the
            // visible cases (velt_sema weak_threads.rs); this is a function value it cannot see.
            let msg = format!(
                "a function value that captured the `weak` variable `{name}` cannot go to another thread (`spawn`, a channel, `shared(...)` or a `Mutex`'s value): a `weak` variable belongs to the task that set it"
            );
            lw.check_if_tagged(env, |lw, _| lw.walk_panic(&msg));
            lw.panic_msg(&msg);
            lw.terminate(Terminator::Return(Operand::Copy(Place::local(out))));
            return lw.finish(sym, vec![Ty::Ptr], Ty::Ptr);
        }
        let uncopyable = caps
            .iter()
            .find(|(_, mode, ty)| *mode == PassMode::Owned && lw.cx.uncopyable(*ty))
            .map(|c| c.2);
        // Calls from several threads at once would also share a captured promise between
        // tasks: one held this way is awaited on one task (#212).
        let unshareable = caps.iter().find_map(|(_, mode, ty)| {
            (*mode == PassMode::Owned)
                .then(|| lw.cx.unshareable_part(*ty).map(|_| *ty))
                .flatten()
        });
        // A local async closure's calls share what it captured (async_fn/ctor.rs
        // `take_capture`): calls from several threads would update the counts at once. Sema
        // keeps such closures away from these places (ownership/local_async); this catches a
        // path it does not follow. A function in `shared(...)` (the strict walk) is called on a
        // copy of its environment, which this entry makes (`answer_call_copy`): only a captured
        // variable's cell, which a copy still shares, stops it there.
        let shares = lw.cx.fn_def(def).shares_captures;
        let local_cells = shares && !cells.is_empty();
        let local = shares
            && caps
                .iter()
                .any(|(_, mode, ty)| *mode == PassMode::Owned && lw.cx.holds_counted(*ty));
        let sync = !lw.cx.fn_def(def).is_async || lw.cx.fn_def(def).is_generator;
        let here = Operand::Copy(Place::local(env));
        // Only a program that calls a function in `shared(...)` asks for a call's copy, so only
        // its environments' entries have the answer. A local async closure shares what it captured
        // with each call instead of copying it, so its call in `shared(...)` gets a copy here, as a
        // sync function's does. A stopgap until shared state stops being copied per call (#2726).
        if lw.cx.boxing.shared_fns.get() {
            lw.answer_call_copy(here, def, targs, &caps, sync || shares);
        }
        // A function in `shared(...)` (the strict walk, many.rs) runs each call on a copy, so a
        // change it makes would be lost.
        let changes = lw.cx.hir.changes_held().contains(&def) || (sync && !cells.is_empty());
        let (caps2, cells2) = (caps.clone(), cells.clone());
        // An environment leads back to itself only through what it captured that reaches a
        // function value (a closure capturing this one), many.rs.
        let reenters = (caps.iter().filter(|c| c.1 == PassMode::Owned).map(|c| c.2))
            .chain(cells.iter().map(|c| c.1))
            .collect::<Vec<_>>()
            .into_iter()
            .any(|t| lw.cx.reaches_fn(t));
        lw.check_if_tagged(env, move |lw, e| {
            lw.walk_visit_entry(reenters, e.clone());
            if changes {
                lw.panic_if_strict(
                    "a function that changes or shares a variable it captured is in `shared(...)`: each call runs on a copy of what it captured, so the change would be lost; keep what changes in a `shared(...)`, or put the function in a `Mutex`",
                );
            }
            if let Some(t) = unshareable {
                lw.end_walk_scope();
                lw.panic_many_threads(t);
            }
            if local_cells || (local && !lw.many_strict) {
                lw.walk_panic(
                    "an async closure that changes or shares what it captured is shared between threads (`shared(...)`, a `Mutex`'s value, or an HTTP handler): its calls would use the captured values from several threads at once; capture `shared` values instead",
                );
            }
            let ep = lw.operand_place(e, Ty::Ptr);
            let base = proj(&ep, Proj::Deref(Ty::Agg(ea)));
            for &(field, mode, ty) in &caps2 {
                if mode == PassMode::Owned {
                    lw.many_check(proj(&base, Proj::Field(field)), ty);
                }
            }
            for &(field, ty) in &cells2 {
                let vt = lw.cx.ty(ty);
                let cell = lw.rvalue_temp(
                    Ty::Ptr,
                    Rvalue::Use(Operand::Copy(proj(&base, Proj::Field(field)))),
                );
                let cp = lw.operand_place(cell, Ty::Ptr);
                lw.many_check(proj(&cp, Proj::Deref(vt)), ty);
            }
            lw.walk_leave(reenters);
        });
        let callers = callers_captures(lw.cx, def);
        // In a transfer that keeps what code outside the reads holds (`unless_kept`), an env
        // whose every capture it would keep stays as it is, also one other values share: a
        // `read` callback's closure (`add`, capturing the caller's `out`) that a closure it
        // stores calls (`kept.push(() => add())`). Its clone would copy what it captured, and
        // the stored closure would change the copy (#3126).
        let kept_whole = (caps.iter()).all(|&(field, mode, ty)| {
            mode != PassMode::Owned
                || !lw.cx.reaches_lock_set(ty)
                || callers.contains(&field) && lw.callers_own_type(ty)
        }) && (cells.iter())
            .all(|&(field, ty)| callers.contains(&field) || !lw.cx.reaches_lock_set(ty));
        if kept_whole {
            let keeps = lw.temp(Ty::U8);
            lw.xfer_keeps(Place::local(keeps));
            let kept = Rvalue::Binary(
                BinOp::Ne,
                Operand::Copy(Place::local(keeps)),
                cint(0, Ty::U8),
            );
            let kept = lw.rvalue_temp(Ty::Bool, kept);
            let (stays, go) = (lw.new_block(), lw.new_block());
            lw.branch(kept, stays, go);
            lw.switch_to(stays);
            lw.terminate(Terminator::Return(Operand::Copy(Place::local(env))));
            lw.switch_to(go);
        }
        // What it changes would be changed on a copy here (closure_left.rs).
        let watched = lw.watched(def, targs, &caps, &cells, false);
        lw.watch(env, watched, false);
        let (unique, shared) = (lw.new_block(), lw.new_block());
        let one = lw.count_is_one(Operand::Copy(Place::local(env)));
        lw.branch(one, unique, shared);
        lw.switch_to(shared);
        // A transfer that keeps (`unless_kept`) stays on this thread, and the reader still
        // uses a shared env (a closure the callback calls and a closure it stores both hold
        // `take`): it goes on as itself. What the reader made in it stays the reader's, counted
        // by read mode's counts (`mine`, which `take` changes: a clone would give the stored
        // closure a copy, and a move would stop the reader's next change, #3126); the caller's
        // objects read mode holds uncounted get the caller's reference (`keep_callers`).
        let cloning = lw.new_block();
        let keeps = lw.temp(Ty::U8);
        lw.xfer_keeps(Place::local(keeps));
        let kept = Rvalue::Binary(
            BinOp::Ne,
            Operand::Copy(Place::local(keeps)),
            cint(0, Ty::U8),
        );
        let kept = lw.rvalue_temp(Ty::Bool, kept);
        let in_use = lw.new_block();
        lw.branch(kept, in_use, cloning);
        lw.switch_to(in_use);
        let base = proj(&Place::local(env), Proj::Deref(Ty::Agg(ea)));
        // Also a function value the reader made that it captured (`b = () => a()`, with `a`
        // capturing the caller's `v`): it goes on as itself too, and what its env holds of the
        // caller's is counted the same way, once (#3126).
        let uncounted: Vec<(u32, TyId, bool)> = (caps.iter())
            .filter(|&&(field, mode, ty)| {
                mode == PassMode::Owned
                    && lw.cx.reaches_lock_set(ty)
                    && match callers.contains(&field) {
                        true => !lw.callers_own_type(ty),
                        false => lw.fn_value_type(ty),
                    }
            })
            .map(|&(field, _, ty)| (field, ty, callers.contains(&field)))
            .collect();
        if !uncounted.is_empty() {
            // When every one is the caller's and a test of its value finds it the caller's own
            // (callers_own.rs `callers_value_own`), the env goes on as it is, as on the code outside
            // the reads, without the record below.
            let decided =
                (uncounted.iter()).all(|&(_, ty, callers)| callers && lw.decided_inside(ty));
            let after = lw.new_block();
            if decided {
                for &(field, ty, _) in &uncounted {
                    let slot = proj(&base, Proj::Field(field));
                    let own = lw.callers_value_own(&slot, ty);
                    let next = lw.new_block();
                    lw.branch(own, next, after);
                    lw.switch_to(next);
                }
                lw.terminate(Terminator::Return(Operand::Copy(Place::local(env))));
            } else {
                lw.goto(after);
            }
            lw.switch_to(after);
            // Once per env in these reads: a second closure kept with it (`fs.push(() => take())`
            // twice) finds the caller's objects counted already (read_mode.velt `lkKeptAgain`).
            let again = lw.temp(Ty::U8);
            let ev = Operand::Copy(Place::local(env));
            lw.rw_call(LockCall::LkKeptAgain, vec![ev], Some(Place::local(again)));
            let seen = Rvalue::Binary(
                BinOp::Eq,
                Operand::Copy(Place::local(again)),
                cint(1, Ty::U8),
            );
            let seen = lw.rvalue_temp(Ty::Bool, seen);
            let (done, first) = (lw.new_block(), lw.new_block());
            lw.branch(seen, done, first);
            lw.switch_to(first);
            for (field, ty, callers) in uncounted {
                let slot = proj(&base, Proj::Field(field));
                match callers {
                    true => lw.keep_callers_capture(slot, ty),
                    false => lw.transfer_in_place(slot, ty),
                }
            }
            lw.goto(done);
            lw.switch_to(done);
        }
        lw.terminate(Terminator::Return(Operand::Copy(Place::local(env))));
        lw.switch_to(cloning);
        if let Some(t) = uncopyable {
            // The function value is still used here (or held elsewhere), so the task would
            // need a copy of its environment.
            let why = lw.uncopyable_why(t);
            let name = lw.cx.type_name(t);
            lw.panic_msg(&format!(
                "cannot copy a function value that captured a `{name}` for another task: the function value is still used here, and {why}"
            ));
        }
        // An environment that holds itself (an arrow in a field of the object it captured, or
        // through an array of functions) ends: its copy in this transfer takes the place of the
        // sender's reference.
        let way = lw.env_way_back(def);
        let ev = Operand::Copy(Place::local(env));
        let give = ev.clone();
        let base = proj(&Place::local(env), Proj::Deref(Ty::Agg(ea)));
        let drop = cfunc(lw.cx.func(Work::EnvDrop(def, targs.to_vec())));
        // Given twice, it is looked up twice: the count stays above 1 until the transfer ends.
        let twice = lw.known_twice(def);
        let found = lw.return_env_copy_then(ev, &base, way, drop, |lw| match twice {
            true => lw.release_env_later(give),
            false => lw.release_count(give),
        });
        let clone = cfunc(lw.cx.func(Work::EnvClone(def, targs.to_vec())));
        let ev = Operand::Copy(Place::local(env));
        let new = lw.call_entry(clone, vec![ev.clone()], vec![Ty::Ptr], Ty::Ptr);
        lw.assign(Place::local(out), Rvalue::Use(new));
        if let (true, Some(found)) = (twice, found) {
            // Not looked up: nothing else in this transfer leads to it.
            let known = Rvalue::Binary(BinOp::Ne, found, cint(NO_TRANSFER, Ty::Ptr));
            let known = lw.rvalue_temp(Ty::Bool, known);
            let (later, now) = (lw.new_block(), lw.new_block());
            lw.branch(known, later, now);
            lw.switch_to(later);
            lw.release_env_later(ev.clone());
            lw.goto(unique);
            lw.switch_to(now);
        }
        lw.release_count(ev);
        lw.goto(unique);
        lw.switch_to(unique);
        let base = proj(&Place::local(out), Proj::Deref(Ty::Agg(ea)));
        for (field, mode, ty) in caps {
            if mode != PassMode::Owned {
                continue;
            }
            let slot = proj(&base, Proj::Field(field));
            // The caller's object as any object, or one that holds none of the lock set's: a
            // kept closure shares it with the caller (`unless_kept`). A copy of a counted object
            // outside the lock set (`out: N[]` beside an `RwLock<{ items: number[] }>`) would
            // be changed in its place (`fs.push(() => out.push(new N()))` in a closure a `read`
            // callback's call borrows, #3126).
            let shares = lw.callers_own_type(ty) || !lw.cx.reaches_lock_set(ty);
            match callers.contains(&field) && shares {
                true => lw.unless_kept(|lw| lw.transfer_in_place(slot, ty)),
                false if callers.contains(&field) => lw.kept_or_not(
                    |lw| lw.keep_callers_capture(slot.clone(), ty),
                    |lw| lw.transfer_in_place(slot.clone(), ty),
                ),
                // What the reader holds of the caller's otherwise (an element of its array a
                // `forEach` callback takes, `ss.forEach((s) => fs.push(() => s.get()))`): an
                // object of a class outside the lock set is counted as any object, so a kept
                // closure shares it; an interface value or a record holding one is decided as
                // the caller's capture is (`keep_callers_capture`).
                false if lw.outside_object(ty) => {
                    lw.unless_kept(|lw| lw.transfer_in_place(slot, ty))
                }
                false if lw.decided_inside(ty) => lw.kept_or_not(
                    |lw| lw.keep_callers_capture(slot.clone(), ty),
                    |lw| lw.transfer_in_place(slot.clone(), ty),
                ),
                false => lw.transfer_in_place(slot, ty),
            }
        }
        for (field, ty) in cells {
            let slot = proj(&base, Proj::Field(field));
            match callers.contains(&field) {
                true => lw.unless_kept(|lw| lw.own_cell(slot, ty)),
                false => lw.own_cell(slot, ty),
            }
        }
        lw.terminate(Terminator::Return(Operand::Copy(Place::local(out))));
        lw.finish(sym, vec![Ty::Ptr], Ty::Ptr)
    }

    /// Prologue of an environment's clone entry: returns the copy of `env` (its fields at `base`)
    /// made in this transfer, if there is one, where it may lead back to itself (`way`). What
    /// `find_copy` answered, for `record_copy`; `None` where nothing was asked. `drop`: the
    /// closure's own drop entry.
    pub(in crate::lower) fn return_env_copy(
        &mut self,
        env: Operand,
        base: &Place,
        way: WayBack,
        drop: Operand,
    ) -> Option<Operand> {
        self.return_env_copy_then(env, base, way, drop, |_| {})
    }

    /// `return_env_copy`, running `give_up` before it returns one.
    fn return_env_copy_then(
        &mut self,
        env: Operand,
        base: &Place,
        way: WayBack,
        drop: Operand,
        give_up: impl FnOnce(&mut Self),
    ) -> Option<Operand> {
        let (props, twice) = (matches!(way, WayBack::Props), matches!(way, WayBack::Twice));
        let fields = match way {
            WayBack::Never => return None,
            WayBack::Maybe | WayBack::Props | WayBack::Twice => vec![],
            WayBack::Objects(fields) => fields,
        };
        let found = self.temp(Ty::Ptr);
        let go = self.new_block();
        if !fields.is_empty() {
            // As outside a transfer: nothing is recorded.
            self.assign(Place::local(found), Rvalue::Use(cint(NO_TRANSFER, Ty::Ptr)));
            let look = self.new_block();
            for f in fields {
                let desc = Operand::Copy(proj(&proj(base, Proj::Field(f)), Proj::Field(1)));
                let tag = self.any_tag_of(desc);
                let object = cint(TAG_OBJECT as i128, Ty::U64);
                let is = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, tag, object));
                let next = self.new_block();
                self.branch(is, look, next);
                self.switch_to(next);
            }
            self.goto(go);
            self.switch_to(look);
        }
        if props {
            self.assign(Place::local(found), Rvalue::Use(cint(NO_TRANSFER, Ty::Ptr)));
            let now = Operand::Copy(proj(base, Proj::Field(0)));
            let own = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, now, drop));
            let look = self.new_block();
            self.branch(own, go, look);
            self.switch_to(look);
        }
        if twice {
            self.assign(Place::local(found), Rvalue::Use(cint(NO_TRANSFER, Ty::Ptr)));
            let alone = self.xfer_is_fn(env.clone());
            let look = self.new_block();
            self.branch(alone, go, look);
            self.switch_to(look);
        }
        self.xfer_find(env, Place::local(found));
        let f = Operand::Copy(Place::local(found));
        let n = self.cast_to(f.clone(), Ty::Ptr, Ty::U64);
        let is_copy = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Gt, n, cint(NO_TRANSFER, Ty::U64)),
        );
        let hit = self.new_block();
        self.branch(is_copy, hit, go);
        self.switch_to(hit);
        self.retain(f.clone());
        give_up(self);
        self.terminate(Terminator::Return(f.clone()));
        self.switch_to(go);
        Some(f)
    }

    /// One reference to the shared env `env` given up: others hold it.
    pub(super) fn release_count(&mut self, env: Operand) {
        // An environment that may be weakly held (`Boxing::weak_envs`) is not unique when its
        // count word isn't 1 but may still hold its last reference, which only its release can
        // give up: its own drop entry, which takes the three-way sequence (and is the one a
        // function property put in front of it, std/lang/hooks/fn_props.velt).
        if self.cx.boxing.weak_envs.get() {
            let hdr = self.cx.closure_agg();
            let ep = self.operand_place(env.clone(), Ty::Ptr);
            let drop = self.rvalue_temp(
                Ty::Ptr,
                Rvalue::Use(Operand::Copy(proj(
                    &proj(&ep, Proj::Deref(Ty::Agg(hdr))),
                    Proj::Field(0),
                ))),
            );
            self.call_entry(drop, vec![env], vec![Ty::Ptr], Ty::Unit);
            return;
        }
        let c = self.count_place(env);
        let n = self.rvalue_temp(
            Ty::U64,
            Rvalue::Binary(BinOp::Sub, Operand::Copy(c.clone()), cint(1, Ty::U64)),
        );
        self.assign(c, Rvalue::Use(n));
    }

    /// `f` (making a captured variable's cell, or a captured object of the code outside every
    /// read, this env's own: `callers_captures`), except in a transfer that keeps what that code
    /// holds (std's `xferKeeps`): a `read` callback storing the closure into that
    /// code's containers. The closure stays on this thread, beside the variable, so it shares
    /// the variable's cell and the variable's object as in JavaScript. A copy would change only
    /// its own value (`later = () => out.pop()`: the caller's `out` kept its elements), and
    /// keeping the object would count its parts once more, which it holds counted already.
    pub(super) fn unless_kept(&mut self, f: impl FnOnce(&mut Self)) {
        let keeps = self.temp(Ty::U8);
        self.xfer_keeps(Place::local(keeps));
        let kept = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(
                BinOp::Ne,
                Operand::Copy(Place::local(keeps)),
                cint(0, Ty::U8),
            ),
        );
        let (own, done) = (self.new_block(), self.new_block());
        self.branch(kept, done, own);
        self.switch_to(own);
        f(self);
        self.goto(done);
        self.switch_to(done);
    }

    /// `kept` in a transfer that keeps (`xferKeeps`), else `other`.
    fn kept_or_not(&mut self, kept: impl FnOnce(&mut Self), other: impl FnOnce(&mut Self)) {
        let keeps = self.temp(Ty::U8);
        self.xfer_keeps(Place::local(keeps));
        let k = Rvalue::Binary(
            BinOp::Ne,
            Operand::Copy(Place::local(keeps)),
            cint(0, Ty::U8),
        );
        let k = self.rvalue_temp(Ty::Bool, k);
        let (yes, no, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(k, yes, no);
        self.switch_to(yes);
        kept(self);
        self.goto(done);
        self.switch_to(no);
        other(self);
        self.goto(done);
        self.switch_to(done);
    }

    /// [`Self::own_cell`] of the env copy being made, in a transfer to another task: not in one
    /// that keeps what the caller holds (`unless_kept`), nor in a copy that stays on this thread,
    /// where a copy of a closure shares its variables.
    pub(in crate::lower) fn own_cell_in_transfer(&mut self, slot: Place, ty: TyId) {
        self.when_leaving(|lw| lw.unless_kept(|lw| lw.own_cell(slot, ty)));
    }

    /// In the clone entry of closure `def`, for a copy that goes to another task: what the maker
    /// `env` still changes is reported as where it crosses by itself (closure_left.rs). The
    /// copy's own transfer entry finds variables of its own. Of a closure that may lead back to
    /// itself (`ring`) only the variables' cells are reported: the object it captured and the
    /// environment hold each other, so they always look held.
    pub(in crate::lower) fn watch_copied(
        &mut self,
        def: DefId,
        targs: &[TyId],
        env: Local,
        caps: &[(u32, PassMode, TyId)],
        ring: bool,
    ) {
        let cells = self.cell_captures(def);
        let watched = self.watched(def, targs, caps, &cells, ring);
        self.watch(env, watched, true);
    }

    /// The cell pointer at `slot` (holding a `ty`), made this env's own: transferred in place
    /// when nothing else references it, else replaced by a new cell with a copy of the value.
    ///
    /// A cell two environments in this transfer share is copied once (std's transfer map), so
    /// their copies share one variable as the originals do: looked up before the count, which
    /// the first copy lowered.
    pub(super) fn own_cell(&mut self, slot: Place, ty: TyId) {
        let vt = self.cx.ty(ty);
        let cell = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(slot.clone())));
        let (unique, shared, done) = (self.new_block(), self.new_block(), self.new_block());
        let (hit, look) = (self.new_block(), self.new_block());
        let found = self.temp(Ty::Ptr);
        self.xfer_find(cell.clone(), Place::local(found));
        let f = Operand::Copy(Place::local(found));
        let n = self.cast_to(f.clone(), Ty::Ptr, Ty::U64);
        let is_copy = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(BinOp::Gt, n, cint(NO_TRANSFER, Ty::U64)),
        );
        self.branch(is_copy, hit, look);
        // A copy of this transfer already, made with the env's own copy: the env's own as it is.
        self.switch_to(hit);
        let same = Rvalue::Binary(BinOp::Eq, f.clone(), cell.clone());
        let same = self.rvalue_temp(Ty::Bool, same);
        let other = self.new_block();
        self.branch(same, done, other);
        // Copied for another environment already: share that copy, and give up this reference
        // when the transfer ends, so the cell's address is no other's in the map meanwhile.
        self.switch_to(other);
        self.retain(f.clone());
        self.assign(slot.clone(), Rvalue::Use(f.clone()));
        let release = Work::Glue(super::Glue::CellRelease, ty);
        let release = cfunc(self.cx.func_direct(release, self.mode));
        let deferred = self.xfer_defer(cell.clone(), release);
        let now = self.new_block();
        self.branch(deferred, done, now);
        self.switch_to(now);
        self.release_cell_ptr(cell.clone(), ty);
        self.goto(done);
        self.switch_to(look);
        let one = self.cell_is_unique(cell.clone(), ty);
        self.branch(one, unique, shared);
        self.switch_to(shared);
        let cp = self.operand_place(cell.clone(), Ty::Ptr);
        let value = proj(&cp, Proj::Deref(vt));
        let new = self.shared_copy(cell.clone(), ty, false, |lw, _| {
            let fresh = lw.counted_alloc(vt);
            let fp = lw.operand_place(fresh.clone(), Ty::Ptr);
            // Known as the copy before its value is copied: a function in it may have captured
            // the variable too (`self = f`, with `f` reading `self`).
            let empty = lw.zero_value(vt);
            lw.assign(proj(&fp, Proj::Deref(vt)), Rvalue::Use(empty));
            lw.record_copy(f.clone(), cell.clone(), fresh.clone());
            let copy = lw.thread_copy(Operand::Copy(value.clone()), ty);
            lw.store(proj(&fp, Proj::Deref(vt)), copy);
            lw.cell_check(CellCheck::Copy, vec![fresh.clone(), cell.clone()]);
            fresh
        });
        self.assign(slot, Rvalue::Use(new));
        self.goto(done);
        self.switch_to(unique);
        self.cell_check(CellCheck::Give, vec![cell.clone()]);
        if self.cx.cycle_cell(ty) {
            self.untrack_sent(cell.clone());
        }
        let cp = self.operand_place(cell, Ty::Ptr);
        self.transfer_in_place(proj(&cp, Proj::Deref(vt)), ty);
        self.goto(done);
        self.switch_to(done);
    }
}

/// The env fields of closure `def`'s captures that are variables of the code outside every
/// read: `def` is written in a `read` callback that captured the variable, through each `read`
/// callback around it, from code outside them (`Cx::closure_parents`); or in a closure that
/// code made and a reader calls (`Work::ByMode`), which captured the variable. Only such a
/// closure can be stored into that code's containers by a transfer that keeps what it holds: none in
/// a program without a lock set.
pub(in crate::lower) fn callers_captures(cx: &mut Cx<'_>, def: DefId) -> Vec<u32> {
    if !cx.has_lock_set() {
        return vec![];
    }
    cx.note_reader(About::Callers(def));
    let found = find_callers_captures(cx, def);
    cx.callers_captures.insert(def, found.clone());
    found
}

/// [`callers_captures`] of a program with a lock set, by the closures around `def` as they are now.
pub(in crate::lower) fn find_callers_captures(cx: &Cx<'_>, def: DefId) -> Vec<u32> {
    let f = cx.fn_def(def);
    let header = cx.env_header(def);
    let mut out = vec![];
    for (k, c) in f.captures.iter().enumerate() {
        if from_outside_reads(cx, def, c.outer) {
            out.push(header + k as u32);
        }
    }
    out
}

/// Is `var`, a variable of the function `def` is written in, captured by that function (or by
/// the closures around `def` up to one), a `read` callback, through each `read` callback around
/// it from code outside them?
fn from_outside_reads(cx: &Cx<'_>, def: DefId, mut var: LocalId) -> bool {
    let Some((Some(mut p), false)) = cx.closure_parent(def) else {
        return false;
    };
    // Through closures `def` is written in, inside the callback (`const mk = () => () => …`), or
    // with no callback around them.
    let mut through = false;
    while let Some((Some(pp), false)) = cx.closure_parent(p) {
        let Some(c) = cx.fn_def(p).captures.iter().find(|c| c.inner == var) else {
            return false;
        };
        (var, p, through) = (c.outer, pp, true);
    }
    while let Some((parent, true)) = cx.closure_parent(p) {
        let Some(c) = cx.fn_def(p).captures.iter().find(|c| c.inner == var) else {
            return false;
        };
        let Some(pp) = parent else {
            return false;
        };
        (var, p, through) = (c.outer, pp, true);
    }
    through
}
