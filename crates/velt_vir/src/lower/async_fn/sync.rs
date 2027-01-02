//! Shared-state intrinsics (rt_abi_async.md §9):
//! - `shared<int>` `.add(n)` / `.get()` / `.set(v)`: atomics on the box's value cell
//!   (`{ count, value }`); the value must be a 64-bit integer (the rt atomics are `i64`).
//! - A `shared<T>` read as its `T` (`Intrinsic::SharedRead`, #36): the box's value cell,
//!   borrowed, or a copy of it when the reader must not touch the counts in it.
//! - `Mutex<T>`: a struct whose field 0 is the 8-byte lock word and field 1 the value (the
//!   prelude declares it). `new Mutex(x)` zero-initializes the lock;
//!   `m.with(f)` on a `Mutex<T>` or `shared<Mutex<T>>` locks, calls `f(value)` through the
//!   closure borrow ABI, and unlocks. Closures cannot throw or await (POC), so the lock is
//!   released on every path that returns. The result leaves the lock transferred, and the
//!   value is checked for function values other threads could not call (`leave_lock`,
//!   glue/many.rs). The value is passed by pointer — also a scalar one
//!   when `f` is a closure literal (`Cx::by_ref_params`), so `(v) => { v += 1 }` updates it.
//!   A promise made under the lock would run after it is released: sema rejects those made
//!   from the value (velt_sema ownership/locked, which also transfers what the callback
//!   stores across the lock).

use std::rc::Rc;

use velt_sema::hir::{self, IntTy, Intrinsic, TyId, TyKind};

use crate::atomic::{AtomicCall, Order, Rmw};
use crate::lower::cleanup::Awaited;
use crate::lower::hook_calls::{self as hooks, ty, Construct, HookTy};
use crate::lower::module_state::Access;
use crate::lower::operand::proj;
use crate::lower::record::{self, Say as _};
use crate::lower::rw_calls::LockCall;
use crate::lower::{cint, ice, FnLower, ScopeKind};
use crate::vir::{self, BinOp, Operand, Place, Proj, Rvalue, Ty};

/// When a read of a `shared<T>` in its box retains the box for the statement. While the value or
/// a part of it is read there, code may run that gives the variable or object holding the handle
/// another one, which frees this box (a call the value or part is passed to, a loop over it, a
/// method it is the receiver of, an index or a later argument that calls something).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::lower) enum BoxHold {
    /// Nothing runs while it is read (a number read out of it, a length).
    No,
    /// Code may run: retained when something other than this statement can give the handle's
    /// place another handle (`handle_replaceable`).
    IfReplaceable,
    /// Code may run that this statement itself made able to (an index assigning the handle's
    /// variable): retained whatever the place.
    Yes,
}

/// The runtime's words at the start of an `RwLock<T>` (std/lang/hooks/rw_read.velt `WORDS`).
const RWLOCK_WORDS: u32 = 19;

impl FnLower<'_, '_> {
    pub(super) fn sync_intrinsic(&mut self, i: Intrinsic, args: &[hir::Expr], ty: TyId) -> Operand {
        use Intrinsic as I;
        match (i, args) {
            (I::SharedAdd, [s, n]) => {
                let (cell, vt) = self.shared_cell(s);
                let n = self.expr(n);
                let n = self.cast_to(n, vt, Ty::U64);
                let n = self.rvalue_temp(Ty::U64, Rvalue::Use(n));
                // `add` gives the new value; the instruction, the previous one.
                let add = AtomicCall::Rmw {
                    op: Rmw::Add,
                    bits: 64,
                    order: Order::SeqCst,
                };
                let old = self.atomic_call(add, vec![cell, n.clone()]);
                let r = self.rvalue_temp(Ty::U64, Rvalue::Binary(BinOp::Add, old, n));
                self.cast_to(r, Ty::U64, vt)
            }
            (I::SharedGet, [s]) => self.shared_get(s),
            (I::SharedSet, [s, v]) => {
                let (cell, vt) = self.shared_cell(s);
                let v = self.expr(v);
                let v = self.cast_to(v, vt, Ty::U64);
                let store = AtomicCall::Store {
                    bits: 64,
                    order: Order::SeqCst,
                };
                self.atomic_call(store, vec![cell, v])
            }
            (I::SharedRead, [s]) => self.shared_read(s),
            (I::MutexNew | I::RwLockNew, [x]) => self.mutex_new(x, ty),
            (I::MutexWith, [m, f]) => self.mutex_with(m, f, ty, false),
            (I::LockRead, [m, f]) => self.mutex_with(m, f, ty, true),
            _ => ice(format_args!(
                "intrinsic {i:?} called with {} arguments",
                args.len()
            )),
        }
    }

    /// `get()` of a `shared<int>`: an atomic load, as other threads may `add` to it.
    fn shared_get(&mut self, s: &hir::Expr) -> Operand {
        let (cell, vt) = self.shared_cell(s);
        let load = AtomicCall::Load {
            bits: 64,
            order: Order::SeqCst,
        };
        let r = self.atomic_call(load, vec![cell]);
        self.cast_to(r, Ty::U64, vt)
    }

    /// Is `s` a `shared<int>` whose `add`/`get`/`set` are atomic (sema's `Ctx::atomic_int`)?
    /// Generic code bounded by `Frozen` reads one as its `T`: that read must be the atomic
    /// `get()`, not a plain load racing with another thread's `add`.
    fn atomic_shared(&mut self, s: &hir::Expr) -> bool {
        let sty = self.sub(s.ty);
        matches!(self.cx.kind(sty), TyKind::Shared(inner)
            if matches!(self.cx.kind(inner), TyKind::Int(IntTy::I64 | IntTy::U64 | IntTy::ISize | IntTy::USize)))
    }

    /// Address of the value cell of a `shared<int>` receiver, and the int's VIR type.
    fn shared_cell(&mut self, s: &hir::Expr) -> (Operand, Ty) {
        let sty = self.sub(s.ty);
        let TyKind::Shared(inner) = self.cx.kind(sty) else {
            ice("atomic operation on a non-shared value")
        };
        let vt = self.cx.ty(inner);
        if vt.scalar_size() != Some(8) || !vt.is_int() {
            ice("atomic operations need a 64-bit integer `shared` value");
        }
        let v = self.expr(s);
        let p = self.operand_place(v, Ty::Ptr);
        let bx = self.cx.shared_box(inner);
        let cell = proj(&proj(&p, Proj::Deref(Ty::Agg(bx))), Proj::Field(1));
        (self.addr(cell), vt)
    }

    /// The value inside the `shared<T>` that `s` evaluates to, in its box, retained for the
    /// statement as `hold` says ([`BoxHold`]; one atomic count change).
    pub(in crate::lower) fn shared_value(&mut self, s: &hir::Expr, hold: BoxHold) -> (Place, TyId) {
        let sty = self.sub(s.ty);
        let TyKind::Shared(inner) = self.cx.kind(sty) else {
            ice("SharedRead of a non-shared value")
        };
        let held = match hold {
            BoxHold::No => false,
            BoxHold::IfReplaceable => self.handle_replaceable(s),
            BoxHold::Yes => true,
        };
        let v = match held {
            true => {
                let v = self.expr(s);
                let held = self.share_value(v, sty);
                self.own_value(held, sty)
            }
            false => self.expr(s),
        };
        let p = self.operand_place(v, Ty::Ptr);
        let bx = self.cx.shared_box(inner);
        (
            proj(&proj(&p, Proj::Deref(Ty::Agg(bx))), Proj::Field(1)),
            inner,
        )
    }

    /// Can code other than the reader's own statement give the place `s` reads another
    /// `shared` handle? A variable a closure assigns, a module `let` some function reassigns,
    /// an element of an array, and a field that some code writes after its object is made or
    /// whose object may itself be replaced (#3113).
    fn handle_replaceable(&mut self, s: &hir::Expr) -> bool {
        use hir::ExprKind as K;
        match &s.kind {
            // A variable the body may give another handle (an assignment anywhere, a closure
            // assigning it by reference) is no cell, but the read keeps the box all the same.
            K::Local(l, _) => self.in_shared_cell(s) || self.body_changes(*l),
            K::Global(_) => self.in_shared_cell(s),
            // A narrowed variable (`x!`, `x` after `x == null` returned) changes only with the
            // variable: a cell's or one the body assigns. (Not `in_shared_cell`, which notes
            // the variable's own type as shared, not the narrowed one this would share.)
            K::UnwrapSome(base, _) | K::UnwrapVariant { expr: base, .. } | K::Downcast(base) => {
                match &base.kind {
                    K::Local(l, _) => self.info[l.0 as usize].in_cell || self.body_changes(*l),
                    _ => true,
                }
            }
            // A field keeps its handle when nothing writes it after its object is made
            // (replaceable.rs `field_written`) and the object itself stays where it is read
            // from; an element may always be replaced by another owner of its array.
            K::Field { base, index, .. } => {
                let bty = self.sub(base.ty);
                self.cx.field_written(bty, *index) || self.holder_replaceable(base)
            }
            K::Index { .. } => true,
            _ => false,
        }
    }

    /// Can the object the place `e` names be another one, or gone, while a statement reads a
    /// field of it? Not a variable the body never assigns and no closure holds by reference
    /// (it keeps its object for as long as it is in scope), nor a field of such an object that
    /// nothing writes after construction. Anything else (an element, a call's result, a
    /// narrowed value, module state) may be.
    fn holder_replaceable(&mut self, e: &hir::Expr) -> bool {
        use hir::ExprKind as K;
        match &e.kind {
            K::Local(l, _) => self.info[l.0 as usize].in_cell || self.body_changes(*l),
            K::Field { base, index, .. } => {
                let bty = self.sub(base.ty);
                self.cx.field_written(bty, *index) || self.holder_replaceable(base)
            }
            _ => true,
        }
    }

    /// `Intrinsic::SharedRead`: the `T` of a `shared<T>`, borrowed in its box (#36). Other
    /// threads read it at the same time, so nothing here may change it (sema) or a reference
    /// count in it, which are not atomic: every path that would count it takes a copy instead
    /// (frozen.rs). When nothing in `T` is counted, the inline part (an array's or string's
    /// header) is read through a bitwise copy in a temporary that only borrows it (never
    /// dropped): in a local, the header stays in registers across the calls of a loop, where
    /// LLVM would reload it from the box after each one. Here (an argument, a receiver, a
    /// loop's source) code may run while it is read, see [`shared_value`](Self::shared_value);
    /// as the base of a projection, [`projection_base`](Self::projection_base). A struct with an
    /// `Atomic` among its words is read in its box: a method changes that one, not a copy's.
    fn shared_read(&mut self, s: &hir::Expr) -> Operand {
        let ty = self.sub(s.ty);
        let whole = match self.cx.kind(ty) {
            TyKind::Shared(inner) => self.cx.atomic_within(inner, &mut Default::default()),
            _ => false,
        };
        self.shared_read_in(s, BoxHold::IfReplaceable, whole)
    }

    /// [`shared_read`](Self::shared_read), `hold` as for [`shared_value`](Self::shared_value);
    /// `in_place`: what is read of it has an `Atomic` among its words.
    fn shared_read_in(&mut self, s: &hir::Expr, hold: BoxHold, in_place: bool) -> Operand {
        if self.atomic_shared(s) {
            return self.shared_get(s);
        }
        let (place, inner) = self.shared_value(s, hold);
        let vt = self.cx.ty(inner);
        if vt == Ty::Unit || in_place || self.cx.holds_counted(inner) {
            return Operand::Copy(place);
        }
        let tmp = self.copy_to_temp(Operand::Copy(place), vt);
        Operand::Copy(Place::local(tmp))
    }

    /// `e` evaluated as the base of a projection (an element, a field, a length); `hold`:
    /// whether a `shared` box it reads in place is retained for the statement ([`BoxHold`]).
    /// For a base that is itself a projection, `proj_hold` hands `hold` to that projection's
    /// site, which takes it (place.rs).
    pub(in crate::lower) fn projection_base(&mut self, e: &hir::Expr, hold: BoxHold) -> Operand {
        use hir::ExprKind as K;
        match &e.kind {
            K::Call {
                callee: hir::Callee::Intrinsic(Intrinsic::SharedRead),
                args,
            } => self.shared_read_in(&args[0], hold, false),
            K::Field { .. } | K::Index { .. } => {
                self.proj_hold = Some(hold);
                let v = self.expr(e);
                // Not taken (a path that reads no `shared` box): never another site's.
                self.proj_hold = None;
                v
            }
            _ => self.expr(e),
        }
    }

    /// [`projection_base`](Self::projection_base) of a field of type `field` of `e`.
    pub(in crate::lower) fn field_base(
        &mut self,
        e: &hir::Expr,
        field: impl FnOnce(&mut Self) -> TyId,
        hold: BoxHold,
    ) -> Operand {
        if let hir::ExprKind::Call {
            callee: hir::Callee::Intrinsic(Intrinsic::SharedRead),
            args,
        } = &e.kind
        {
            let ty = field(self);
            let in_place = self.cx.atomic_within(ty, &mut Default::default());
            return self.shared_read_in(&args[0], hold, in_place);
        }
        if let Some(v) = self.lent_cast(e) {
            return v;
        }
        self.projection_base(e, hold)
    }

    /// `Intrinsic::SharedRead` consumed (moved into a variable, an owned parameter, a field):
    /// a copy of the value inside, which the consumer owns.
    pub(in crate::lower) fn shared_read_owned(&mut self, s: &hir::Expr) -> Operand {
        if self.atomic_shared(s) {
            return self.shared_get(s);
        }
        let (place, inner) = self.shared_value(s, BoxHold::No);
        self.copy_value(Operand::Copy(place), inner)
    }

    /// `new Mutex<T>(x)`: `{ lock: 0, value: x }` (an `RwLock`'s: its 19 runtime words, zero,
    /// consecutive, the value, then zero padding).
    fn mutex_new(&mut self, x: &hir::Expr, ty: TyId) -> Operand {
        let ty = self.sub(ty);
        let Ty::Agg(a) = self.cx.ty(ty) else {
            ice("Mutex<T> must be a struct `{ lock, value }`")
        };
        let v = self.consume(x);
        let at = self.lock_value_index(ty) as usize;
        let words = at;
        let n = self.cx.aggs[a.0 as usize].fields.len();
        let mut fields = vec![];
        let mut v = Some(v);
        for i in 0..n {
            match i == at {
                true => fields.push(v.take().unwrap_or_else(|| ice("a lock's value twice"))),
                false => {
                    let t = self.cx.aggs[a.0 as usize].fields[i].0;
                    fields.push(self.zero_value(t));
                }
            }
        }
        let m = self.temp(Ty::Agg(a));
        self.assign(Place::local(m), Rvalue::Aggregate(a, fields));
        // A `Mutex`'s lock word is unlocked at 0, as its zero value made it.
        if self.cx.type_name(ty) == "RwLock" {
            let offsets: Vec<u32> = self.cx.aggs[a.0 as usize].fields[..words]
                .iter()
                .map(|f| f.1)
                .collect();
            if offsets != (0..RWLOCK_WORDS).map(|i| i * 8).collect::<Vec<u32>>() {
                ice("RwLock<T> must start with its 19 consecutive lock words");
            }
            let vty = self.lock_value_ty(ty);
            self.cx.note_lock_value(vty);
            // std's lock words are unlocked and biased at 0 too (rw_read.velt), as the zero value
            // made them.
        }
        self.owned_result(Some(m), ty)
    }

    /// `m.with(f)` / `rw.write(f)` (`read`: `rw.read(f)`): lock, `f(value)`, unlock; the result
    /// is `f`'s. `read` takes an `RwLock`'s lock shared, so readers run at once, unless its value
    /// can reach what read mode cannot protect (boxing/locks.rs): there the callback runs in
    /// std's read mode (read_mode.velt), which leaves the objects the readers share uncounted and stops a
    /// write to one.
    fn mutex_with(&mut self, m: &hir::Expr, f: &hir::Expr, ty: TyId, read: bool) -> Operand {
        let mty = self.sub(m.ty);
        let mv = self.expr(m);
        let mp = self.place_of(mv, mty);
        let (mplace, mutex) = match self.cx.kind(mty) {
            TyKind::Shared(inner) => {
                let bx = self.cx.shared_box(inner);
                (
                    proj(&proj(&mp, Proj::Deref(Ty::Agg(bx))), Proj::Field(1)),
                    inner,
                )
            }
            _ => (mp, mty),
        };
        let vty = self.lock_value_ty(mutex);
        let rw = self.cx.type_name(mutex) == "RwLock";
        if rw {
            self.cx.note_lock_value(vty);
        }
        let shared_read = read && rw && self.cx.shared_reads(vty);
        let (lock_fn, unlock_fn) = match (rw, shared_read) {
            // A debug build's, which looks whether this thread runs a `read` callback too.
            (false, _) if self.cx.lock_checks => {
                (LockCall::MutexLockHeld, LockCall::MutexUnlockHeld)
            }
            // Code that may run in a `read` callback, where a `with` stops the program (std's
            // `mutexLockChecked`); code only run outside one locks as before.
            (false, _) if self.mode != crate::lower::LkMode::Plain => {
                (LockCall::MutexLockChecked, LockCall::MutexUnlock)
            }
            (false, _) => (LockCall::MutexLock, LockCall::MutexUnlock),
            (true, true) => (LockCall::RwLockRead, LockCall::RwLockReadUnlock),
            (true, false) if read => (LockCall::RwLockReadAlone, LockCall::RwLockReadAloneUnlock),
            (true, false) => (LockCall::RwLockWrite, LockCall::RwLockWriteUnlock),
        };
        let lock = self.field_place(&mplace, mutex, 0);
        let lock = self.addr(lock);
        let at = self.lock_value_index(mutex);
        let value = self.field_place(&mplace, mutex, at);
        let fty = self.sub(f.ty);
        // A callback literal gets the value by pointer even when it is a scalar, so its updates
        // (`v += 1`) land in the mutex; other function values get scalars by value.
        let by_ref = match &f.kind {
            hir::ExprKind::Closure(d) => {
                let key = (*d, self.targs.clone());
                record::named("by_ref_param", || key.say());
                debug_assert!(self.cx.is_closure_literal(*d));
                self.cx.by_ref_params.insert(key);
                true
            }
            _ => false,
        };
        // A callback literal that took variables along into the lock (velt_sema
        // ownership/locked/moves.rs): its env lives in this frame (it is only called), what it
        // moved in is transferred before the lock is taken, and it is dropped before anything
        // leaves the lock, so every reference those variables held is released under it.
        // A `Mutex`'s, and an `RwLock`'s `write`, which takes along only the resources it stores
        // (velt_sema ownership/locked/resources.rs); a `read` callback's captures keep their
        // identity (velt_sema ownership/locked/moves.rs).
        let moved = match &f.kind {
            hir::ExprKind::Closure(d) if !rw => self.moved_captures(*d),
            // A `write` callback's captures by value are its numbers and the like, which need
            // nothing done: only the resources sema took along hold counted objects.
            hir::ExprKind::Closure(d) if !read => {
                let all = self.moved_captures(*d);
                all.into_iter()
                    .filter(|&(_, t)| self.cx.holds_counted(t))
                    .collect()
            }
            _ => vec![],
        };
        if let (false, hir::ExprKind::Closure(d)) = (moved.is_empty(), &f.kind) {
            self.frame_closures.insert(*d);
        }
        // A generic function's borrowed parameter it stores, a resource in this instance (#5110).
        if let (false, hir::ExprKind::Closure(d)) = (read, &f.kind) {
            self.generic_lock_stores(*d);
        }
        if let hir::ExprKind::Closure(d) = &f.kind {
            let mode = match shared_read {
                true => crate::lower::LkMode::Read,
                false => crate::lower::LkMode::Plain,
            };
            self.lock_callback = Some((*d, mode));
        }
        let fv = self.borrowed_arg(f);
        self.lock_callback = None;
        let fp = self.place_of(fv.clone(), fty);
        if let hir::ExprKind::Closure(d) = &f.kind {
            if !moved.is_empty() {
                let ea = self.cx.env_agg(*d, &self.targs.clone());
                let (bare, _) = self.closure_env(&fp);
                let bare = self.operand_place(bare, Ty::Ptr);
                let env = proj(&bare, Proj::Deref(Ty::Agg(ea)));
                for &(field, ty) in &moved {
                    self.transfer_root_in_place(proj(&env, Proj::Field(field)), ty);
                }
            }
        }
        let code = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Use(Operand::Copy(proj(&fp, Proj::Field(0)))),
        );
        let env = self.rvalue_temp(
            Ty::Ptr,
            Rvalue::Use(Operand::Copy(proj(&fp, Proj::Field(1)))),
        );
        let ret = self.sub(ty);
        // A callback that may reach a declared function's properties held as `any`, which are
        // module state (std/lang/hooks/fn_props.velt): the module lock comes first, so the callback
        // never waits for it while it holds the lock (std/lang/hooks/sched_module.velt
        // `withStart`; WebAssembly has one thread and no lock). Sema lists the callbacks that
        // never reach them (`Program::lock_free_callbacks`).
        let (lock_free, viewless) = match &f.kind {
            hir::ExprKind::Closure(d) | hir::ExprKind::FnRef(d, _) => (
                self.cx.hir.lock_free_callbacks().contains(d),
                self.cx.hir.viewless_callbacks().contains(d),
            ),
            _ => (false, false),
        };
        // One that converts an `any` to a record may take a declared function's view, which is module
        // state too (`Boxing::fn_views`): all but those known not to (`Program::viewless_callbacks`).
        let views = self.cx.boxing.fn_views.get() && !viewless;
        let props = self.cx.boxing.fn_props.get() || views;
        let module_took = (props && !lock_free).then(|| {
            let took = Place::local(self.temp(Ty::U8));
            self.module_lock(Access::With, vec![], Some(took.clone()));
            took
        });
        // An `RwLock`'s lock takes this thread's reader state (0: it looks it up) and says how
        // it went in, which its unlock takes back.
        let how = match rw {
            true => {
                let reader = self.rw_reader();
                let h = self.temp(Ty::U64);
                let args = vec![lock.clone(), Operand::Copy(Place::local(reader))];
                self.rw_call(lock_fn, args, Some(Place::local(h)));
                // The result without its tag (rw_read.velt `HOW`).
                self.assign(
                    Place::local(reader),
                    Rvalue::Binary(
                        vir::BinOp::BitAnd,
                        Operand::Copy(Place::local(h)),
                        cint(-8, Ty::U64),
                    ),
                );
                Some(Operand::Copy(Place::local(h)))
            }
            false => {
                self.rw_call(lock_fn, vec![lock.clone()], None);
                self.count_held(true);
                None
            }
        };
        // A shared `read`'s callback has the value with others: no cell behind it is its alone.
        if !shared_read {
            self.cell_check_locked(true);
        }
        // Objects behind an `RwLock` that its readers share are tracked by no collector; what a
        // reader builds around them is not to be found after the read (boxing/reads_built.rs).
        let no_joins = (!shared_read || self.cx.read_builds(vty)) && self.lock_keeps_tracked(vty);
        let before = no_joins.then(|| {
            let inside = (moved.iter()).map(|m| m.0).collect::<Vec<u32>>();
            let open = shared_read
                || module_took.is_some()
                || !self.lock_stays(m)
                || self.callback_reaches_tracked(f, &inside);
            let word = self.lock_set_word(&mplace, mutex);
            self.cycle_locked(word, open)
        });
        let throws = match self.cx.kind(fty) {
            TyKind::FnPtr { throws, .. } => self.cx.error_ty(Some(throws)),
            _ => None,
        };
        // A panic in the callback, or in the walk after it, unwinds through this frame with the
        // lock held: a program that catches it would wait for the lock at its next `with` for
        // good (#2438). Its cleanup pads unlock, as the end of the `with` does. So does the way out
        // of an error the callback throws.
        let unlock_key = (self.cx.unwind_pads() || throws.is_some()).then(|| {
            let key = self.temp(Ty::U8);
            let (lock, how, took) = (lock.clone(), how.clone(), module_took.clone());
            let unlock: Awaited = Rc::new(move |lw| {
                if let Some(before) = before {
                    let before = ty::U64::arg(Operand::Copy(Place::local(before)));
                    hooks::cycle_unlocked_unwinding(lw, Construct::Cycles, before).emit(lw);
                }
                if !shared_read {
                    lw.cell_check_locked(false);
                }
                if !rw {
                    lw.count_held(false);
                }
                let mut args = vec![lock.clone()];
                args.extend(how.clone());
                lw.rw_call(unlock_fn, args, None);
                if let Some(took) = &took {
                    lw.module_lock(Access::WithEnd, vec![Operand::Copy(took.clone())], None);
                }
            });
            self.own_run(key, unlock.clone(), unlock);
            key
        });
        // The environment of a callback that took variables along is released under the lock on
        // an unwind too: its run is registered inside the unlock's, so a pad runs it first, and it
        // leaves the scopes, which would drop it after the unlock (#5077's review).
        let env_key = (unlock_key.is_some() && !moved.is_empty()).then(|| {
            let p = match &fv {
                Operand::Copy(p) if self.take_temp(p) => p.clone(),
                _ => panic!("ICE: a `with` callback that takes variables along is not a temporary"),
            };
            let key = self.temp(Ty::U8);
            let at = p.clone();
            let drop: Awaited = Rc::new(move |lw| lw.drop_glue(at.clone(), fty));
            self.own_run(key, drop.clone(), drop);
            (key, p)
        });
        let (arg, pt) = match self.cx.ty(vty) {
            Ty::Agg(_) => (self.addr(value.clone()), Ty::Ptr),
            _ if by_ref => (self.addr(value.clone()), Ty::Ptr),
            s => (Operand::Copy(value.clone()), s),
        };
        let abi = self.cx.ret_abi(ret, throws);
        let mut params = vec![Ty::Ptr, pt];
        if abi.out.is_some() {
            params.push(Ty::Ptr);
        }
        let callee = vir::Callee::ptr(code, params, abi.ret);
        let argv = vec![env, arg];
        let r = match throws {
            Some(e) => self.lock_call(callee, argv, (ret, e), (&value, vty)),
            None => self.finish_call(callee, argv, ret, None),
        };
        // The callback's environment, holding what it took along, is released under the lock;
        // released after it, it would race the next holder.
        if let Some((key, p)) = env_key {
            self.take_run(key);
            self.drop_glue(p, fty);
        } else if !moved.is_empty() {
            match &fv {
                Operand::Copy(p) if self.take_temp(p) => self.drop_glue(p.clone(), fty),
                _ => panic!("ICE: a `with` callback that takes variables along is not a temporary"),
            }
        }
        // A shared read's result leaves by read mode's rules whatever this code's mode: the
        // store's objects are uncounted there, so one the result shares is copied, never moved
        // out (it would look unique to the writers' counts).
        let mode = self.mode;
        if shared_read {
            self.mode = crate::lower::LkMode::Read;
        }
        // Code counting by the counts outside read mode (`Work::Deferred`) holds what it gets
        // as code outside every read does, though other reads may run around it.
        let r = match shared_read && mode == crate::lower::LkMode::Deferred {
            true => {
                let mut out = None;
                self.leave_to_outside(|lw| out = Some(lw.leave_lock(r, ret)));
                out.unwrap_or_else(|| ice("a read's result"))
            }
            false => self.leave_lock(r, ret),
        };
        self.mode = mode;
        // A function value stored into the value while the lock was held may be called by
        // another thread next (glue/many.rs).
        self.many_walk(false, value, vty);
        if let Some(key) = unlock_key {
            self.take_run(key);
        }
        if let Some(before) = before.filter(|_| !self.dead()) {
            let before = ty::U64::arg(Operand::Copy(Place::local(before)));
            hooks::cycle_unlocked(self, Construct::Cycles, before).emit(self);
        }
        if !shared_read {
            self.cell_check_locked(false);
        }
        if !rw {
            self.count_held(false);
        }
        let mut unlock_args = vec![lock];
        unlock_args.extend(how);
        self.rw_call(unlock_fn, unlock_args, None);
        if let Some(took) = module_took {
            self.module_lock(Access::WithEnd, vec![Operand::Copy(took)], None);
        }
        r
    }

    /// The call of a callback that may throw `e` while the lock of `value` (a `vty`) is held. Its error
    /// leaves the lock as a result does ([`Self::leave_lock`]), so nothing the lock protects is
    /// reached through it, and goes on after the unlock.
    fn lock_call(
        &mut self,
        callee: vir::Callee,
        argv: Vec<Operand>,
        (ret, e): (TyId, TyId),
        (value, vty): (&Place, TyId),
    ) -> Operand {
        let vt = self.cx.ty(e);
        let caught = self.new_local(vt, Some("threw".into()));
        let handler = self.new_block();
        self.push_scope(ScopeKind::Try {
            handler,
            slot: caught,
            ty: e,
        });
        let v = self.finish_call(callee, argv, ret, Some(e));
        // The result is the caller's, not the scope's that ends here.
        let owned = matches!(&v, Operand::Copy(p) if self.take_temp(&p.clone()));
        self.pop_scope();
        let next = self.new_block();
        self.goto(next);
        self.switch_to(handler);
        let err = Operand::Copy(Place::local(caught));
        let err = match self.cx.holds_counted(e) {
            true => self.transfer_value(err, e),
            false => err,
        };
        self.many_walk(false, value.clone(), vty);
        self.route_error(err, e);
        self.switch_to(next);
        match owned {
            true => self.own_value(v, ret),
            false => v,
        }
    }

    /// May an object the cycle collector tracks be behind a lock of a `vty`: in a program with such
    /// classes, a value with a counted part? Its `with` is then between std's `cycleLocked` and
    /// `cycleUnlocked`, so that no object that another task may change next is in a set.
    pub(super) fn lock_keeps_tracked(&mut self, vty: TyId) -> bool {
        self.cx.collects_cycles() && self.has_cycle_roots() && self.cx.holds_counted(vty)
    }

    /// Under `velt dev` (`LowerOptions::jit`): the `Mutex` a `with` holds counted for the
    /// executor's module lock (std/lang/hooks/mutex_held.velt, #3467) after its lock (`locked`),
    /// or uncounted before its unlock, whichever lock it took (the inline one or the checked
    /// one). Code swapped in there can reach module state from the callback, which sema
    /// refuses elsewhere: other builds count nothing and lower no call.
    fn count_held(&mut self, locked: bool) {
        if !self.cx.jit {
            return;
        }
        match locked {
            true => hooks::mutex_held_locked(self, Construct::MutexHeld).emit(self),
            false => hooks::mutex_held_unlocked(self, Construct::MutexHeld).emit(self),
        };
    }

    /// This thread's `RwLock` reader state for `rwRead` (0: it looks it up), kept
    /// from the last read's result. Reset on every entry, a poll's too: a task may continue on
    /// another thread after an `await`.
    fn rw_reader(&mut self) -> crate::vir::Local {
        if let Some(r) = self.rw_reader {
            return r;
        }
        let r = self.temp(Ty::U64);
        let init = crate::vir::Stmt::Assign(Place::local(r), Rvalue::Use(cint(0, Ty::U64)));
        self.blocks[0].0.insert(0, init);
        self.block_locs[0].0.insert(0, None);
        self.rw_reader = Some(r);
        r
    }

    /// `T` of a `Mutex<T>` or `RwLock<T>`.
    pub(super) fn lock_value_ty(&mut self, lock: TyId) -> TyId {
        let at = self.lock_value_index(lock) as usize;
        let tys = self.cx.adt_field_tys(lock);
        *tys.get(at).unwrap_or_else(|| ice("a lock without a value"))
    }

    /// The field of a `Mutex<T>` or `RwLock<T>` that holds the value: after a `Mutex`'s lock
    /// word, after an `RwLock`'s runtime words (padding follows it, the prelude).
    pub(super) fn lock_value_index(&mut self, lock: TyId) -> u32 {
        match self.cx.type_name(lock) == "RwLock" {
            true => RWLOCK_WORDS,
            false => 1,
        }
    }

    /// The callback's result `r` (of type `ret`), about to leave the lock: transferred like a
    /// `spawn` argument while the lock is still held (#373), so nothing the mutex protects is
    /// referenced outside it — moved when the callback made it, deep-copied when it is part of
    /// the value. A promise is left alone: it runs on this task, and transferring it would
    /// start it under the lock.
    fn leave_lock(&mut self, r: Operand, ret: TyId) -> Operand {
        if self.dead()
            || matches!(self.cx.kind(ret), TyKind::Promise(..))
            || !self.cx.holds_counted(ret)
        {
            return r;
        }
        let owned = matches!(&r, Operand::Copy(p) if self.take_temp(&p.clone()));
        if !owned {
            return r;
        }
        // A function value a shared read returns holds none of the lock's objects (sema refuses
        // one that does: ownership/locked), and it stays on this thread: kept as what the
        // caller holds is, so a closure the reader made keeps sharing the caller's variables it
        // captured (glue/transfer_env.rs `unless_kept`), as in JavaScript. A copy would change
        // only its own.
        if self.mode == crate::lower::LkMode::Read && self.fn_value_type(ret) {
            let v = self.reader_keep(r, ret);
            return self.own_value(v, ret);
        }
        let v = self.transfer_value(r, ret);
        self.own_value(v, ret)
    }
}
