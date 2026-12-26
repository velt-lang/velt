//! Drop elaboration: the scope stack of drop obligations (and `finally` blocks, which run on every
//! exit edge like drops do), ownership-state tracking (static state or drop flags), and calls to
//! drop glue. Scopes are unwound innermost-first on every exit edge.

use std::rc::Rc;

use velt_sema::hir::{LocalId, TyId, TyKind};

use super::rt::Rt;
use super::{ice, DropEntry, FnLower, Glue, LState, Scope, ScopeKind, Work};
use crate::vir::{self, Const, Operand, Place, Proj, Rvalue, Ty};

/// What an exit carries out of the scopes it leaves (a returned value, an error): the place it is
/// stored at, its type, and the tag of the `Result` that place is in.
pub(super) struct Carried {
    pub place: Place,
    pub ty: TyId,
    pub tag: Option<(Place, i128)>,
    /// It is an error.
    pub error: bool,
}

/// Whether an error is what leaves the scopes around the code being lowered.
#[derive(Default)]
pub(super) struct Leaving {
    /// The `finally` block being lowered runs on the way of an error.
    pub(super) by_error: bool,
    /// The scopes are left for an error that `throw()` gave a generator, which its caller throws
    /// (async_fn/gen_send.rs `thrown_here`): no exit carries it.
    pub(super) thrown_in: bool,
}

impl FnLower<'_, '_> {
    pub(super) fn push_scope(&mut self, kind: ScopeKind) {
        self.scopes.push(Scope {
            kind,
            drops: vec![],
            pad_keep: usize::MAX,
        });
    }

    /// Leave the innermost scope normally, dropping what it still owns (and running `finally`).
    pub(super) fn pop_scope(&mut self) {
        let s = self
            .scopes
            .pop()
            .unwrap_or_else(|| ice("scope stack underflow"));
        let open = self.scopes.len();
        while self.str_datas.last().is_some_and(|d| d.2 > open) {
            self.str_datas.pop();
        }
        // A pad in the drop of an entry still drops the entries before it (cleanup.rs).
        let base = self.pads.popped.len();
        self.pads.popped.extend(s.drops.iter().cloned());
        for (j, d) in s.drops.iter().enumerate().rev() {
            self.pads.popped.truncate(base + j);
            self.drop_entry(d);
        }
        self.pads.popped.truncate(base);
        if let ScopeKind::Finally(Some(b)) = s.kind {
            let outer = std::mem::replace(&mut self.leaving.by_error, false);
            self.finally_body(&b);
            self.leaving.by_error = outer;
        }
    }

    /// [`Self::pop_scope`] of the scope that `v`, of type `ty`, was evaluated in, whose temporaries
    /// may hold the place it reads (`pairs()[0]`, `flags()[1]`): it is read before they go. The
    /// value, for what follows.
    pub(super) fn pop_temps(&mut self, v: Operand, ty: Ty) -> Operand {
        let temps = self.scopes.last().is_some_and(|s| !s.drops.is_empty());
        let v = match &v {
            Operand::Copy(p) if temps && ty != Ty::Unit && !p.proj.is_empty() => {
                Operand::Copy(Place::local(self.copy_to_temp(v, ty)))
            }
            _ => v,
        };
        self.pop_scope();
        v
    }

    /// Emit (without popping) the cleanup of every scope at index `>= depth`, innermost first.
    /// Used by `return`/`break`/`continue`/`throw`, which leave several scopes at once.
    /// A cleanup pad emitted on that edge drops only what the edge hasn't dropped yet: the
    /// entries before the one being dropped, and in a `finally` it runs none of the scopes it
    /// left (`Scope::pad_keep`, restored once the edge is emitted).
    pub(super) fn emit_drops_from(&mut self, depth: usize) {
        self.emit_exit(depth, None);
    }

    /// [`Self::emit_drops_from`] of an exit that carries `carried`, stored already: a `finally`
    /// block that jumps away releases it.
    pub(super) fn emit_exit(&mut self, depth: usize, carried: Option<Carried>) {
        self.carrying_exits += u32::from(carried.is_some());
        let kept = self.pad_kept(depth);
        for i in (depth..self.scopes.len()).rev() {
            if !self.left_by_edge(i) {
                self.leave_scope(i, carried.as_ref());
            }
        }
        self.restore_pad_kept(depth, kept);
    }

    /// Scope `i`'s part of an exit: its drops, then its `finally` block.
    pub(super) fn leave_scope(&mut self, i: usize, carried: Option<&Carried>) {
        self.emit_scope_drops(i);
        self.run_finally(i, carried);
    }

    /// The drops of every scope, innermost first, without `finally` blocks: the cleanup of an
    /// async function cancelled at a suspension point (dropping a future never runs user code).
    /// What it registered with [`own_run`](Self::own_run) runs as on any exit: the children an
    /// inline `Promise.all` started before an element that awaits go on as its stored promises
    /// do, and a rejection of theirs nobody takes is reported.
    pub(super) fn emit_cancel_drops(&mut self) {
        let kept = self.pad_kept(0);
        for i in (0..self.scopes.len()).rev() {
            self.emit_scope_drops(i);
        }
        self.restore_pad_kept(0, kept);
    }

    /// The drops of scope `i` on an exit edge, innermost first; its pads keep only the entries
    /// not dropped yet.
    fn emit_scope_drops(&mut self, i: usize) {
        // Not what an exit edge being emitted has dropped already (a cancellation while a
        // `finally` or a disposal on that edge awaits).
        let mut drops = self.scopes[i].drops.clone();
        drops.truncate(self.scopes[i].pad_keep);
        for (j, d) in drops.iter().enumerate().rev() {
            let s = &mut self.scopes[i];
            s.pad_keep = s.pad_keep.min(j);
            self.drop_entry(d);
        }
        self.scopes[i].pad_keep = 0;
    }

    /// `Scope::pad_keep` of the scopes from `depth` on, before an exit edge changes them.
    fn pad_kept(&self, depth: usize) -> Vec<usize> {
        let scopes = self.scopes.get(depth..).unwrap_or_default();
        scopes.iter().map(|s| s.pad_keep).collect()
    }

    fn restore_pad_kept(&mut self, depth: usize, kept: Vec<usize>) {
        if let Some(scopes) = self.scopes.get_mut(depth..) {
            for (s, k) in scopes.iter_mut().zip(kept) {
                s.pad_keep = k;
            }
        }
    }

    /// Inline the `finally` block of scope `i` on an early-exit edge. The block is taken out
    /// while it is lowered so an exit from inside it does not run it again.
    fn run_finally(&mut self, i: usize, carried: Option<&Carried>) {
        let ScopeKind::Finally(fin) = &mut self.scopes[i].kind else {
            return;
        };
        let Some(b) = fin.take() else { return };
        // The edge has left the scopes from `i` on (their drops are emitted): an error thrown in
        // the block goes past them, to a `catch` outside the `try` (`left_by_edge`).
        self.finally_left.push((i, self.scopes.len()));
        let thrown_in = std::mem::replace(&mut self.leaving.thrown_in, false);
        let error = thrown_in || carried.is_some_and(|c| c.error);
        let outer = std::mem::replace(&mut self.leaving.by_error, error);
        match carried.filter(|_| !self.dead()) {
            Some(c) => self.finally_carrying(&b, c),
            None => self.finally_body(&b),
        }
        self.leaving.by_error = outer;
        self.leaving.thrown_in = thrown_in;
        self.finally_left.pop();
        self.scopes[i].kind = ScopeKind::Finally(Some(b));
    }

    /// The `finally` block `b` on an exit that carries `c`: a scope around the block owns it
    /// meanwhile, so a jump out of the block drops it. An exit inside the block that carries
    /// something and is given up there (`return` in a `try` whose own `finally` breaks) may have
    /// written its place: then it goes back when the block ends.
    fn finally_carrying(&mut self, b: &velt_sema::hir::Block, c: &Carried) {
        let vt = self.cx.ty(c.ty);
        self.push_scope(ScopeKind::Block);
        let held = (vt != Ty::Unit).then(|| {
            let t = self.copy_to_temp(Operand::Copy(c.place.clone()), vt);
            self.own_temp(t, c.ty);
            Place::local(t)
        });
        let before = self.carrying_exits;
        self.finally_body(b);
        let written = self.carrying_exits != before;
        if !self.dead() {
            if let Some(t) = held {
                self.take_temp(&t);
                if written {
                    self.assign(c.place.clone(), Rvalue::Use(Operand::Copy(t)));
                }
            }
            if let Some((tag, v)) = c.tag.as_ref().filter(|_| written) {
                self.assign(tag.clone(), Rvalue::Use(super::cint(*v, Ty::U8)));
            }
        }
        self.pop_scope();
    }

    /// Does an exit that leaves the scopes from `depth` on run a `finally` block?
    pub(super) fn exit_runs_finally(&self, depth: usize) -> bool {
        (depth..self.scopes.len()).any(|i| {
            matches!(self.scopes[i].kind, ScopeKind::Finally(Some(_))) && !self.left_by_edge(i)
        })
    }

    /// Has the exit edge whose `finally` block is being lowered left scope `j` (`run_finally`)?
    /// Code in the block is outside it: no error goes to its `catch`, and no edge drops it again.
    pub(super) fn left_by_edge(&self, j: usize) -> bool {
        (self.finally_left.iter()).any(|&(lo, hi)| (lo..hi).contains(&j))
    }

    /// Lower a `finally` block (on an early exit, the scopes the edge leaves don't enclose the
    /// code in it: `left_by_edge`).
    fn finally_body(&mut self, b: &velt_sema::hir::Block) {
        // On an early exit the scopes it leaves are still open, and quiet code ended there
        // (str_data.rs): this code wasn't checked, so it knows no string's pointer.
        let known = std::mem::take(&mut self.str_datas);
        self.block(b);
        self.str_datas = known;
    }

    pub(super) fn innermost(&mut self) -> &mut Scope {
        self.scopes.last_mut().unwrap_or_else(|| ice("no scope"))
    }

    /// The innermost scope becomes responsible for dropping this local.
    pub(super) fn register_local_drop(&mut self, id: LocalId) {
        self.innermost().drops.push(DropEntry::Local(id));
    }

    /// Register a fresh owned temporary (a whole VIR local) in the innermost scope.
    pub(super) fn own_temp(&mut self, l: vir::Local, ty: TyId) {
        self.own_place(Place::local(l), ty);
    }

    /// Register an owned value at `place` (of concrete type `ty`) in the innermost scope.
    pub(super) fn own_place(&mut self, place: Place, ty: TyId) {
        if !self.dead() && self.cx.tracked(ty) {
            self.innermost().drops.push(DropEntry::Temp(place, ty));
        }
    }

    /// Register a temporary at `place` that owns a value only when `flag` is true.
    pub(super) fn own_flagged(&mut self, place: Place, ty: TyId, flag: crate::vir::Local) {
        if !self.dead() && self.cx.tracked(ty) {
            self.innermost()
                .drops
                .push(DropEntry::Flagged(place, ty, flag));
        }
    }

    /// Register the class object `new` is constructing at `place` (`DropEntry::HalfBuilt`).
    pub(super) fn own_half_built(&mut self, place: Place, ty: TyId) {
        if !self.dead() && self.cx.tracked(ty) {
            self.innermost().drops.push(DropEntry::HalfBuilt(place, ty));
        }
    }

    /// The object at `p` is constructed: from here on it drops like any owned temporary.
    pub(super) fn own_built(&mut self, p: &Place) {
        for s in self.scopes.iter_mut().rev() {
            for d in s.drops.iter_mut() {
                if let DropEntry::HalfBuilt(t, ty) = d {
                    if t == p {
                        *d = DropEntry::Temp(t.clone(), *ty);
                        return;
                    }
                }
            }
        }
    }

    /// Release an object whose construction threw: drop its fields (those not reached are
    /// still zero, which drops as nothing) and free it, without its `[Symbol.dispose]()`, as
    /// JavaScript never disposes an object `new` did not return. A counted object the
    /// constructor shared (`this` stored elsewhere) only loses this reference.
    fn drop_half_built(&mut self, p: &Place, ty: TyId) {
        let obj = Operand::Copy(p.clone());
        let free = |lw: &mut Self| lw.drop_fields_and_free(p, ty);
        if self.cx.counted(ty) {
            let weak = self.cx.weak_capable(ty);
            self.release_of(obj, ty, weak, free);
        } else {
            free(self);
        }
    }

    /// Drop the fields of the class object at `p` and free it, without its `[Symbol.dispose]()`.
    fn drop_fields_and_free(&mut self, p: &Place, ty: TyId) {
        let tys = self.cx.part_types(ty);
        for (i, &t) in tys.iter().enumerate() {
            if self.cx.needs_drop(t) {
                self.drop_part_or_free(p, ty, i as u32);
            }
        }
        self.drop_part_or_free(p, ty, tys.len() as u32);
    }

    /// Drop field `i` of the class object at `p`, or free the object after its last field, without
    /// its `[Symbol.dispose]()`: one link of its pads (cleanup.rs `object_links`).
    fn drop_part_or_free(&mut self, p: &Place, ty: TyId, i: u32) {
        match self.cx.part_types(ty).get(i as usize) {
            Some(&t) => {
                let fp = self.field_place(p, ty, i);
                self.drop_glue(fp, t);
            }
            None => self.object_free(Operand::Copy(p.clone()), ty),
        }
    }

    /// Register "drop what the pattern did not move out of `place`" in the innermost scope.
    pub(super) fn own_rest(&mut self, place: Place, ty: TyId, pat: Rc<velt_sema::hir::Pat>) {
        if !self.dead() && self.cx.tracked(ty) {
            self.innermost().drops.push(DropEntry::Rest(place, ty, pat));
        }
    }

    /// Remove a pending temporary because its ownership is being transferred. Returns whether found.
    pub(super) fn take_temp(&mut self, p: &Place) -> bool {
        for s in self.scopes.iter_mut().rev() {
            if let Some(pos) = s
                .drops
                .iter()
                .position(|d| matches!(d, DropEntry::Temp(t, _) if t == p))
            {
                s.drops.remove(pos);
                return true;
            }
        }
        false
    }

    /// Is `p` a part of a pending temporary, inside the value itself (not behind a pointer it
    /// holds)? That drops with it, so a move out of it leaves nothing there (`take_part`).
    pub(super) fn in_temp(&self, p: &Place) -> bool {
        let part = |t: &Place| {
            t.local == p.local
                && t.proj.len() < p.proj.len()
                && p.proj.starts_with(&t.proj)
                && !(p.proj[t.proj.len()..].iter()).any(|x| matches!(x, Proj::Deref(_)))
        };
        (self.scopes.iter())
            .any(|s| (s.drops.iter()).any(|d| matches!(d, DropEntry::Temp(t, _) if part(t))))
    }

    /// Register `run` in the innermost scope, as what releases something on every exit from it
    /// (an unwind included) until [`take_run`](Self::take_run) with the same `key`.
    /// The pads of the polls a resume gives the children an inline `Promise.all` started
    /// (`poll_started_first`) run `cancel` instead: one of them may be the child that panicked.
    pub(super) fn own_run(
        &mut self,
        key: vir::Local,
        run: super::cleanup::Awaited,
        cancel: super::cleanup::Awaited,
    ) {
        if !self.dead() {
            let entry = DropEntry::Run(key, run, cancel);
            self.innermost().drops.push(entry);
        }
    }

    /// Remove the entry [`own_run`](Self::own_run) registered with `key`: what it releases has
    /// another owner now.
    pub(super) fn take_run(&mut self, key: vir::Local) {
        for s in self.scopes.iter_mut().rev() {
            if let Some(pos) =
                (s.drops.iter()).position(|d| matches!(d, DropEntry::Run(k, ..) if *k == key))
            {
                s.drops.remove(pos);
                return;
            }
        }
    }

    /// Is the entry [`own_run`](Self::own_run) registered with `key` still owed (not taken, and
    /// not dropped on the exit edge being emitted)?
    pub(super) fn owes_run(&self, key: vir::Local) -> bool {
        self.scopes.iter().any(|s| {
            (s.drops.iter().take(s.pad_keep))
                .any(|d| matches!(d, DropEntry::Run(k, ..) if *k == key))
        })
    }

    /// Release what `d` stands for.
    ///
    /// An exit can leave in the middle of a borrowed argument (`p(new C(x).name)`, where the
    /// constructor throws). What the release reads is its own: retained for the argument
    /// ([`FnLower::retained_hop`]), the object would be registered in the scope the argument goes on
    /// in, and that path would release temporaries it never set.
    pub(super) fn drop_entry(&mut self, d: &DropEntry) {
        if self.dead() {
            return;
        }
        let hops = std::mem::replace(&mut self.retain_hops, false);
        self.release_entry(d);
        self.retain_hops = hops;
    }

    fn release_entry(&mut self, d: &DropEntry) {
        match d {
            DropEntry::Temp(p, ty) => match self.held_fns.get(&p.local) {
                Some(&env) if p.proj.is_empty() => self.release_held_fn(env),
                _ => self.drop_glue(p.clone(), *ty),
            },
            DropEntry::Flagged(p, ty, flag) => {
                let drop_bb = self.new_block();
                let join = self.new_block();
                self.branch(Operand::Copy(Place::local(*flag)), drop_bb, join);
                self.switch_to(drop_bb);
                self.drop_glue(p.clone(), *ty);
                self.goto(join);
                self.switch_to(join);
            }
            DropEntry::HalfBuilt(p, ty) => self.drop_half_built(p, *ty),
            DropEntry::Framed(p, ty) => self.drop_framed(p, *ty),
            DropEntry::Disposing(p, ty, from) => self.drop_part_or_free(p, *ty, *from),
            DropEntry::Local(id) => self.drop_local(*id),
            DropEntry::Rest(p, ty, pat) => self.drop_rest(p.clone(), *ty, pat),
            DropEntry::ConsumedArray { arr, next, elem } => self.drop_consumed(arr, *next, *elem),
            DropEntry::Run(_, _, cancel) if self.cancelling => cancel(self),
            DropEntry::Run(_, run, _) => run(self),
        }
    }

    /// The call given to `spawn` is handed over, its operands evaluated: what the function is done
    /// with is let go of (velt_sema `moves::going`), where a closure in it could be reported as held
    /// here. Not a value whose end the program can see.
    pub(super) fn let_go_now(&mut self) {
        let going = std::mem::take(&mut self.spawning.going);
        if self.dead() || !self.has_xfer() || self.cx.hir.closure_changes().is_empty() {
            return;
        }
        for id in going {
            let info = &self.info[id.0 as usize];
            let (ty, cell) = (info.ty, info.cell);
            let plain = info.droppable && info.weak.is_none() && info.gen.is_none();
            if !plain || info.gen_object.is_some() || info.state == LState::Moved {
                continue;
            }
            // (A closure changes an object as well as a variable: `c.n++`.)
            if !cell && !self.cx.root_holds_counted(ty)
                || self.cx.end_is_seen(ty)
                || self.cx.weak_capable(ty)
            {
                continue;
            }
            self.drop_local(id);
            self.mark_moved(id);
        }
    }

    /// The call `p` is given to `spawn`: what goes there (`let_go_now`). Gives what was to go before.
    pub(super) fn start_going(&mut self, p: &velt_sema::hir::Expr) -> Vec<LocalId> {
        let at = |x: &&(velt_common::Span, LocalId)| x.0 == p.span;
        let going = self.spawning.let_go.iter().filter(at).map(|x| x.1);
        let going = going.collect();
        std::mem::replace(&mut self.spawning.going, going)
    }

    fn drop_local(&mut self, id: LocalId) {
        if self.info[id.0 as usize].cell {
            return self.drop_cell_local(id);
        }
        if let Some(read) = self.info[id.0 as usize].weak {
            let place = self.local_place(id);
            return self.weak_field_drop(place, read);
        }
        let info = &self.info[id.0 as usize];
        let (ty, flag, state) = (info.ty, info.flag, info.state);
        let moved = info.moved_fields.clone();
        let (gen, gen_object) = (info.gen.clone(), info.gen_object);
        let place = self.local_place(id);
        // What the caller made, held by a variable of a `read` callback (stmt.rs `let_stmt`):
        // released by the counts outside read mode and freed after the reads.
        let caller_made = self.mode == super::LkMode::Read && self.caller_bound.contains(&id);
        let drop_whole = |lw: &mut Self, place: Place| match &gen {
            Some(g) => lw.drop_gen_local(place, g),
            None if caller_made => {
                let mode = std::mem::replace(&mut lw.mode, super::LkMode::Deferred);
                lw.drop_glue(place, ty);
                lw.mode = mode;
            }
            None => {
                if let Some(def) = gen_object {
                    lw.close_gen_object(&place, ty, def);
                }
                lw.drop_glue(place, ty)
            }
        };
        if let Some(flag) = flag {
            let drop_bb = self.new_block();
            let join = self.new_block();
            self.branch(Operand::Copy(Place::local(flag)), drop_bb, join);
            self.switch_to(drop_bb);
            drop_whole(self, place);
            self.goto(join);
            self.switch_to(join);
        } else if state == LState::Init && (moved.is_empty() || gen.is_some()) {
            drop_whole(self, place);
        } else if state == LState::Init {
            self.drop_fields_except(place, ty, &moved);
        }
    }

    /// The function's reference to the cell of local `id`, unless a `spawn` let go of it.
    fn drop_cell_local(&mut self, id: LocalId) {
        if !self.spawning.let_go.iter().any(|x| x.1 == id) {
            return self.release_cell(id);
        }
        match (
            self.info[id.0 as usize].flag,
            self.info[id.0 as usize].state,
        ) {
            (Some(flag), _) => {
                let (held, done) = (self.new_block(), self.new_block());
                self.branch(Operand::Copy(Place::local(flag)), held, done);
                self.switch_to(held);
                self.release_cell(id);
                self.goto(done);
                self.switch_to(done);
            }
            (None, LState::Moved) => {}
            (None, _) => self.release_cell(id),
        }
    }

    /// Release the resources of the value at `place` (of concrete type `ty`).
    pub(super) fn drop_glue(&mut self, place: Place, ty: TyId) {
        if !self.cx.needs_drop(ty) {
            return;
        }
        if !self.cx.is_ph(ty) && self.cx.kind(ty) == TyKind::Str {
            return self.str_drop(place);
        }
        // A pointer in an object drops from a copy (`read_addr`): the object stays scalar.
        let vt = self.cx.ty(ty);
        let a = self.read_addr(place, vt);
        let f = self.cx.func_direct(Work::Glue(Glue::Drop, ty), self.mode);
        self.note_drop_call(f, ty);
        self.call(vir::Callee::Func(f), vec![a], None, false);
    }

    /// Drop the fields of a struct/class value except those moved out (a class object is freed).
    pub(super) fn drop_fields_except(&mut self, place: Place, ty: TyId, moved: &[u32]) {
        // A tuple an element was moved out of (`const t1 = tup[1]`) drops its other elements.
        let fields = match self.cx.kind(ty) {
            TyKind::Tuple(ts) => ts,
            _ => self.cx.adt_field_tys(ty),
        };
        for (i, fty) in fields.into_iter().enumerate() {
            if !moved.contains(&(i as u32)) && self.cx.needs_drop(fty) {
                let fp = self.field_place(&place, ty, i as u32);
                self.drop_glue(fp, fty);
            }
        }
        self.drop_extras(&place, ty);
        if self.cx.is_class(ty) {
            let ptr = self.rvalue_temp(Ty::Ptr, Rvalue::Use(Operand::Copy(place)));
            self.object_free(ptr, ty);
        }
    }

    fn set_flag(&mut self, id: LocalId, value: bool) {
        if let Some(fl) = self.info[id.0 as usize].flag {
            self.assign(
                Place::local(fl),
                Rvalue::Use(Operand::Const(Const::Bool(value), Ty::Bool)),
            );
        }
    }

    pub(super) fn mark_moved(&mut self, id: LocalId) {
        if self.info[id.0 as usize].droppable && !self.dead() {
            self.set_flag(id, false);
            self.info[id.0 as usize].state = LState::Moved;
        }
    }

    pub(super) fn mark_init(&mut self, id: LocalId) {
        if self.info[id.0 as usize].droppable && !self.dead() {
            self.set_flag(id, true);
            let info = &mut self.info[id.0 as usize];
            info.state = LState::Init;
            info.moved_fields.clear();
        }
    }

    /// `let x;` (re)declares `x` as uninitialized — also on every loop iteration.
    pub(super) fn mark_uninit(&mut self, id: LocalId) {
        if self.info[id.0 as usize].droppable && !self.dead() {
            self.set_flag(id, false);
            self.info[id.0 as usize].state = LState::Uninit;
        }
    }

    /// Record that field `field` was moved out of local `id` (the rest is dropped field-wise).
    pub(super) fn mark_field_moved(&mut self, id: LocalId, field: u32) {
        let info = &mut self.info[id.0 as usize];
        if info.droppable && info.flag.is_none() && !info.moved_fields.contains(&field) {
            info.moved_fields.push(field);
        }
    }

    /// Drop the current value of a local that is about to be overwritten with `new`.
    pub(super) fn drop_old(&mut self, id: LocalId, new: &Operand) {
        let info = &self.info[id.0 as usize];
        let ty = info.ty;
        if !self.cx.needs_drop(ty) {
            return;
        }
        let info = &self.info[id.0 as usize];
        if info.droppable && !info.cell {
            // A pad in the old value's drop doesn't drop it again, but drops the new value,
            // which no scope owns until it is stored.
            let held = self.pads.popped.len();
            if let Operand::Copy(p) = new {
                self.pads.popped.push(DropEntry::Temp(p.clone(), ty));
            }
            self.pads.dropping.push(id);
            self.drop_entry(&DropEntry::Local(id));
            self.pads.dropping.pop();
            self.pads.popped.truncate(held);
        } else if info.indirect {
            // Borrowed param written in place (`Mutex.with` callback): the caller's value is
            // always initialized. In read mode (a variable a `read` callback captured): the
            // caller made that value, never the store (what a reader stores there is a copy),
            // so it is released by the counts outside read mode, `LOCAL` or not, and freed after
            // the reads (`LkMode::Deferred`).
            let p = self.local_place(id);
            let mode = match self.mode {
                super::LkMode::Plain => super::LkMode::Plain,
                _ => super::LkMode::Deferred,
            };
            let mode = std::mem::replace(&mut self.mode, mode);
            self.drop_glue(p, ty);
            self.mode = mode;
        }
    }

    /// A new (uninitialized) object of class `ty`: counted when the class is (boxing/).
    pub(super) fn object_alloc(&mut self, ty: TyId) -> Operand {
        let oa = Ty::Agg(self.cx.obj_agg(ty));
        if self.cx.tracked_class(ty) {
            let (size, _) = self.cx.size_align(oa);
            let p = self.counted_alloc(oa);
            // Zeroed: a collection may reach it (through a field it was stored in) before its
            // constructor has written every field, and trace glue skips a null reference.
            self.push_stmt(crate::vir::Stmt::MemSet {
                dst: p.clone(),
                byte: super::cint(0, Ty::U8),
                len: super::cint(i128::from(size), Ty::U64),
            });
            return p;
        }
        if self.cx.counted(ty) {
            self.counted_alloc_of(oa, ty)
        } else {
            self.alloc(oa)
        }
    }

    /// Free the object `ptr` of class `ty` (its fields already dropped).
    pub(super) fn object_free(&mut self, ptr: Operand, ty: TyId) {
        if self.cx.is_generator_obj(ty) {
            return self.gen_object_free(ptr);
        }
        let oa = Ty::Agg(self.cx.obj_agg(ty));
        if self.cx.tracked_class(ty) {
            // Out of its owner's set, when it joined one: its slot emptied, in a debug build by a
            // call, as every class has this code.
            match self.cx.shapes.wanted {
                true => self.untrack_sent(ptr.clone()),
                false => self.untrack(ptr.clone()),
            }
        }
        if self.cx.counted(ty) {
            self.counted_free(ptr, oa);
        } else {
            self.free(ptr, oa);
        }
    }

    /// `velt_heap_free(ptr, size, align)` of a heap block holding one `layout` value.
    pub(super) fn free(&mut self, ptr: Operand, layout: Ty) {
        let (size, align) = self.cx.size_align(layout);
        self.call_rt(
            Rt::Free,
            vec![
                ptr,
                super::cint(size as i128, Ty::U64),
                super::cint(align as i128, Ty::U64),
            ],
            None,
        );
    }

    /// `velt_heap_alloc(size, align)` of a heap block for one `layout` value.
    pub(super) fn alloc(&mut self, layout: Ty) -> Operand {
        let (size, align) = self.cx.size_align(layout);
        let p = self.temp(Ty::Ptr);
        self.call_rt(
            Rt::Alloc,
            vec![
                super::cint(size as i128, Ty::U64),
                super::cint(align as i128, Ty::U64),
            ],
            Some(Place::local(p)),
        );
        Operand::Copy(Place::local(p))
    }
}
