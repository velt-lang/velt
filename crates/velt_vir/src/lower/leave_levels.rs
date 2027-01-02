//! Where a value a `read` callback stores goes, for what it made (rt_abi_async.md §9.1). The
//! transfer glue moves an object the reader made out of the callback and clears its `LOCAL`
//! bit unless the frame it goes to still runs in read mode (`lkLeave`). A
//! callback's result goes to the code that called `read`, one callback out: by default the bit
//! stays when the thread is still in read mode after this callback (a nested `read`'s result,
//! the outer reader's own). A value sema transferred into a container (`Intrinsic::Transfer`)
//! goes to the frame that holds the container, found from where the store's destination was
//! captured: a variable of the callback around this one stays in read mode (`levels` 1), one
//! captured through `n` nested callbacks from code around them all goes `n` callbacks out, and
//! one the walk cannot follow (through a closure that is no `read` callback, or a container
//! reached through a variable of the callback's own) goes to code outside every read, as the
//! counts outside read mode hold it.

use rustc_hash::FxHashMap;
use velt_sema::hir::{self, DefId, ExprKind as K, Intrinsic, LocalId, TyId};

use super::caller_aliases::binds;
use super::frozen::place_root;
use super::rw_calls::LockCall;
use super::{cfunc, cint, FnLower, LkMode, Work};
use crate::vir::{BinOp, Callee, FuncId, Local, Operand, Place, Rvalue, Terminator, Ty};

/// A frame outside every read (`lkLeaveTo`).
const OUTSIDE: u64 = u64::MAX;

impl FnLower<'_, '_> {
    /// Sema's transfer of `v` (of type `ty`, the `Intrinsic::Transfer` whose arguments are
    /// `args`): in a `read` callback that code in read mode may call, it moves into the frame
    /// holding the store's destination (module docs).
    pub(super) fn transfer_stored(&mut self, v: Operand, ty: TyId, args: &[hir::Expr]) -> Operand {
        let outermost = self.own_captures && !self.own_nested() && !self.own_deep;
        let levels = match self.mode == LkMode::Read && !outermost {
            true if self.cx.reaches_lock_set(ty) && self.cx.transfers(ty) => {
                self.store_levels(args.as_ptr() as usize)
            }
            _ => 1,
        };
        let share = self.share_dest(args.as_ptr() as usize);
        if levels == 1 || self.dead() {
            return self.share_stored(v, ty, share);
        }
        if self.cx.is_class(ty) && self.cx.lock_counted(ty) {
            self.stop_shared_made(v.clone());
        }
        let was = self.temp(Ty::U64);
        let to = vec![cint(i128::from(levels), Ty::U64)];
        self.rw_call(LockCall::LkLeaveTo, to, Some(Place::local(was)));
        let v = self.share_stored(v, ty, share);
        let back = vec![Operand::Copy(Place::local(was))];
        let ignored = self.temp(Ty::U64);
        self.rw_call(LockCall::LkLeaveTo, back, Some(Place::local(ignored)));
        v
    }

    /// `transfer_value` of a value sema transferred into the caller's container (`share`, from
    /// `share_dest`): in read mode what the reader made stays itself instead of becoming a copy
    /// (std's `xferShareBegin`, glue/transfer.rs `share_made`). Into anything else
    /// (a container the reader may have made) what it shares stays a copy and what it made
    /// stays its own.
    fn share_stored(&mut self, v: Operand, ty: TyId, share: bool) -> Operand {
        if !share || self.dead() || !self.cx.transfers(ty) || !self.cx.reaches_lock_set(ty) {
            return self.transfer_value(v, ty);
        }
        self.lk_split(|_| {}, |lw| lw.xfer_share_begin());
        let v = self.transfer_value(v, ty);
        self.lk_split(|_| {}, |lw| lw.xfer_end());
        v
    }

    /// Sema's transfer in a nested `read` callback is about to store the class object `v` into
    /// a frame outside it: one the readers made and still reference elsewhere would be stored
    /// as a copy, which their later changes would not reach (they may also store a part of the
    /// lock's value into it, the reason for the transfer). That stops the program, as a write
    /// to an object the callbacks no longer own does (#1541 tracks sharing it, as JavaScript does).
    fn stop_shared_made(&mut self, v: Operand) {
        let c = self.count_place(v);
        let mine = self.is_local(&c);
        let (check, stop, done) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(mine, check, done);
        self.switch_to(check);
        let once = self.rvalue_temp(
            Ty::Bool,
            Rvalue::Binary(
                BinOp::Eq,
                Operand::Copy(c),
                cint(super::rc::LOCAL | 1, Ty::U64),
            ),
        );
        self.branch(once, done, stop);
        self.switch_to(stop);
        self.panic_msg(
            "cannot modify a value an `RwLock` holds inside its `read` callback (other readers read it at the same time): change it in `write`",
        );
        self.goto(done);
        self.switch_to(done);
    }

    /// Is this a `read` callback nested in another one that code outside read mode calls
    /// (`Work::ReadOwn` of a literal in a `Work::ReadOwn` callback's body, closure.rs)? The
    /// caller's containers are then the variables it captured through each callback around it
    /// from the code outside them all (`caller_capture`).
    pub(super) fn own_nested(&self) -> bool {
        let parent = |d: Option<DefId>| d.and_then(|d| self.cx.closure_parent(d));
        self.own_captures
            && matches!(
                parent(parent(self.read_callback_def()).and_then(|p| p.0)),
                Some((_, true))
            )
    }

    /// The `read` callback this `Work::ReadOwn` code runs as: the function being built, or the
    /// callback around a closure only called there (closure.rs `closure_value`: such a closure
    /// is the one `Work::ReadOwn` function that is no `read` callback itself, so this does not
    /// depend on which instance of the callback made its value last).
    fn read_callback_def(&self) -> Option<DefId> {
        let mut def = self.cx.cur_def?;
        while let Some((Some(p), false)) = self.cx.closure_parent(def) {
            def = p;
        }
        Some(def)
    }

    /// Is `root`, a variable this `Work::ReadOwn` callback captured, one of the code outside
    /// every read around it: captured through each `read` callback around this one from the
    /// code declaring it, which calls the outermost (`own_nested`)? A variable of a callback
    /// around this one is that reader's, counted by read mode's rules.
    pub(super) fn caller_capture(&mut self, root: LocalId) -> bool {
        let Some(mut def) = self.cx.cur_def else {
            return false;
        };
        let mut var = root;
        // A closure only called in its callback (`read_callback_def`): the variable is the
        // caller's when the callback captured it too, not when it is the callback's own. One
        // that code outside every read made (`Work::ByMode`) has no callback around it: what it
        // captured is that code's.
        while let Some((Some(p), false)) = self.cx.closure_parent(def) {
            let f = self.cx.fn_def(def);
            let Some(c) = f.captures.iter().find(|c| c.inner == var) else {
                return false;
            };
            (var, def) = (c.outer, p);
            if !self.cx.fn_def(def).captures.iter().any(|c| c.inner == var) {
                return !self.in_read_callback(def);
            }
        }
        if !self.own_nested() {
            return true;
        }
        loop {
            // The code calling the outermost callback, outside read mode for counting: its
            // variables are the caller's, declared there or captured by it (a closure
            // such as `const run = () => a.read(…)`).
            if !matches!(self.cx.closure_parent(def), Some((_, true))) {
                return true;
            }
            let f = self.cx.fn_def(def);
            let Some(c) = f.captures.iter().find(|c| c.inner == var) else {
                return false;
            };
            match self.cx.closure_parent(def) {
                Some((Some(p), true)) => (var, def) = (c.outer, p),
                _ => return false,
            }
        }
    }

    /// Is function `def` a `read` callback, or a closure made in one?
    fn in_read_callback(&self, mut def: DefId) -> bool {
        loop {
            match self.cx.closure_parent(def) {
                Some((_, true)) => return true,
                Some((Some(p), false)) => def = p,
                _ => return false,
            }
        }
    }

    /// `f`, a transfer moving what this callback made into one of the caller's containers
    /// (caller_stores.rs): in a nested `read` callback (`own_nested`) that frame is outside
    /// every read, not the callback around this one (`lkLeaveTo`).
    pub(super) fn in_caller_frame(&mut self, f: impl FnOnce(&mut Self)) {
        if !self.own_nested() && !self.own_deep {
            return f(self);
        }
        self.leave_to_outside(f);
    }

    /// The code of the `read` callback literal `def` (with captures) in code whose read mode is
    /// asked (`LkMode::Checked`: a closure, a poll): outside read mode that code is the caller
    /// whose variables the callback captured (`Work::ReadOwn`), in it a reader (`Work::Read`).
    pub(super) fn read_callback_code(&mut self, def: DefId) -> Operand {
        let work = Work::Fn(def, self.targs.clone());
        let own = cfunc(self.cx.func_read_own(work.clone(), false));
        let read = cfunc(self.cx.func_direct(work, LkMode::Read));
        self.code_by_mode(read, own)
    }

    /// The code `read` in read mode, `own` outside it, in code whose mode is asked.
    pub(super) fn code_by_mode(&mut self, read: Operand, own: Operand) -> Operand {
        let m = self.lk_mode();
        let reading = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, m, cint(0, Ty::U8)));
        let code = self.temp(Ty::Ptr);
        let (r, o, join) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(reading, r, o);
        self.switch_to(r);
        self.assign(Place::local(code), Rvalue::Use(read));
        self.goto(join);
        self.switch_to(o);
        self.assign(Place::local(code), Rvalue::Use(own));
        self.goto(join);
        self.switch_to(join);
        Operand::Copy(Place::local(code))
    }

    /// The entry of a `Work::ByMode` instance with `n` params (captures' env, params, out
    /// pointer: the first `n` locals) returning `ret`: in read mode the call goes to `target`,
    /// the same closure's `ReadOwn` instance at an unknown depth, which takes the same params, and
    /// its result is this one's; otherwise this instance's body runs, the closure's
    /// `Work::Checked` code, which finds the mode asked already. A body whose own code does not
    /// depend on the mode (`lk_needed`: no lock-set object counted or written; its callees ask
    /// for themselves) skips the test (`by_mode_done`), as its `Work::Checked` instance asks
    /// nothing either.
    pub(super) fn by_mode_entry(&mut self, target: FuncId, n: usize, ret: Ty) {
        let start = self.cur;
        let m = self.lk_mode();
        let reading = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Ne, m, cint(0, Ty::U8)));
        let (read, plain) = (self.new_block(), self.new_block());
        self.branch(reading, read, plain);
        self.switch_to(read);
        let args = (0..n as u32)
            .map(|i| Operand::Copy(Place::local(Local(i))))
            .collect();
        let v = match ret {
            Ty::Unit => {
                self.call(Callee::Func(target), args, None, false);
                super::unit()
            }
            t => {
                let d = self.temp(t);
                self.call(Callee::Func(target), args, Some(Place::local(d)), false);
                Operand::Copy(Place::local(d))
            }
        };
        self.terminate(Terminator::Return(v));
        self.switch_to(plain);
        // The call above is the test's own: what the body needs is counted from here.
        self.lk_needed = false;
        self.by_mode_branch = Some((start, plain));
    }

    /// After a `Work::ByMode` body (`by_mode_entry`): a body that never depends on the mode goes
    /// straight to its plain code, without asking.
    pub(super) fn by_mode_done(&mut self) {
        if let Some((start, plain)) = self.by_mode_branch.take() {
            if !self.lk_needed {
                self.blocks[start.0 as usize].1 = Some(Terminator::Goto(plain));
            }
        }
    }

    /// `f`, transfers moving what a `read` callback made into code outside every read (std's
    /// `lkLeaveTo(u64::MAX)`, std/lang/hooks/read_mode.velt): in a nested callback (`in_caller_frame`), or the result
    /// of a `read` that a `Work::Deferred` instance calls (async_fn/sync.rs).
    pub(super) fn leave_to_outside(&mut self, f: impl FnOnce(&mut Self)) {
        if self.dead() {
            return f(self);
        }
        let was = self.temp(Ty::U64);
        let to = vec![cint(i128::from(OUTSIDE), Ty::U64)];
        self.rw_call(LockCall::LkLeaveTo, to, Some(Place::local(was)));
        f(self);
        let back = vec![Operand::Copy(Place::local(was))];
        let ignored = self.temp(Ty::U64);
        self.rw_call(LockCall::LkLeaveTo, back, Some(Place::local(ignored)));
    }

    /// Are the arguments `xs` of a call whose result a `read` callback stores into the caller's
    /// container (caller_stores.rs `held_by_caller`) the caller's places, also given owned
    /// (`first(mine)`), or values that cannot reach the lock set? Its result is then made of
    /// what the caller holds and what the call made, never of the store's objects.
    pub(super) fn callers_only(&mut self, xs: &[hir::Expr]) -> bool {
        xs.iter().all(|x| {
            let t = self.sub(x.ty);
            let x = match &x.kind {
                K::Call {
                    callee: hir::Callee::Intrinsic(Intrinsic::Share),
                    args,
                } if args.len() == 1 => &args[0],
                _ => x,
            };
            !self.cx.reaches_lock_set(t) || self.captured_root(x)
        })
    }

    /// The frame the transfer whose arguments start at `key` stores into (module docs).
    fn store_levels(&mut self, key: usize) -> u64 {
        if self.read_info.leave_levels.is_none() {
            let mut stores = Stores::default();
            if let Some(hir::Def::Fn(f)) = self.cx.cur_def.map(|d| self.cx.hir.def(d)) {
                stores.block(&f.body.block);
            }
            let mut found = FxHashMap::default();
            let value = self.lock_value();
            for store in stores.found {
                let reads = self.only_reads(&store);
                let Store {
                    keys, roots, temps, ..
                } = store;
                // The places that could hold what the reader made.
                let roots: Vec<LocalId> = roots
                    .into_iter()
                    .filter(|&(_, t)| {
                        let t = self.sub(t);
                        self.cx.reaches_lock_set(t)
                    })
                    .map(|(r, _)| r)
                    .collect();
                // The lock's value is never a store's destination (a reader writing it stops):
                // a copy given to one of its methods (`y.items.concat(x.items)`, a part of the
                // outer reader's lock) is lent to the call and dropped by this reader, which
                // keeps it as its own (no callback out).
                if !roots.is_empty() && roots.iter().all(|&r| Some(r) == value) {
                    for k in keys {
                        found.insert(k, 0);
                    }
                    continue;
                }
                // No place among the call's arguments, only temporaries the reader made of its
                // lock's value and of literals (`y.items[0].slice().concat(x.items[0].slice())`):
                // the copy is lent to a method of such a temporary, which this reader drops as
                // its own too (no callback out). With a place, the place decides.
                // Or the call changes none of them: then it stores the copy nowhere, whatever
                // they are (`y.objs.filter((q) => big(q)).concat(x.objs.slice())`).
                if roots.is_empty() && (reads || self.readers_own(&temps, value)) {
                    for k in keys {
                        found.insert(k, 0);
                    }
                    continue;
                }
                let levels = roots.iter().map(|&r| self.root_levels(r)).max();
                let levels = levels.unwrap_or(OUTSIDE);
                for k in keys {
                    found.insert(k, levels);
                }
            }
            self.read_info.leave_levels = Some(found);
        }
        let levels = self
            .read_info
            .leave_levels
            .as_ref()
            .and_then(|m| m.get(&key).copied());
        levels.unwrap_or(OUTSIDE)
    }

    /// Does the call of `store` only read each of its arguments that is no transfer: a function
    /// called by name whose parameter for it is a borrow its body does not change (hir_encodings.md
    /// "Mutation inference")? A copy given to such a call is stored in none of them.
    fn only_reads(&self, store: &Store) -> bool {
        let Some((def, n)) = store.callee else {
            return false;
        };
        let hir::Def::Fn(f) = self.cx.hir.def(def) else {
            return false;
        };
        // After the captures, which lead the parameters.
        let Some(first) = f.params.len().checked_sub(n) else {
            return false;
        };
        !f.is_async
            && !f.is_generator
            && store.others.iter().all(|&i| {
                let p = &f.params[first + i];
                p.mode == hir::PassMode::Borrow && !f.body.locals[p.local.0 as usize].mutable
            })
    }

    /// Could the arguments `temps` of a call (those that are no places and hold no transfer)
    /// hold a lock-set object at all, and are they all the reader's own temporaries: made of
    /// literals and of the lock's value `value` (never a store's destination), by std's
    /// functions only? A function of the program may return anything it can reach; a variable
    /// other than the lock's value may name the caller's container, which a call on it
    /// (`out.at(0)`) could give a part of. No program is known that tells this answer from
    /// "yes" for every such store: sema refuses the stores of a part of a lock's value that the
    /// refused temporaries would make (review of #3170). It states what level 0 rests on.
    fn readers_own(&mut self, temps: &[Temp], value: Option<LocalId>) -> bool {
        let mut any = false;
        for t in temps {
            let ty = self.sub(t.ty);
            if !self.cx.reaches_lock_set(ty) {
                continue;
            }
            any = true;
            let known = !t.opaque
                && t.outer().all(|l| Some(l) == value)
                && t.callees.iter().all(|d| {
                    let span = self.cx.fn_def(*d).span;
                    self.cx.locs.as_ref().is_some_and(|m| m.is_std(span))
                });
            if !known {
                return false;
            }
        }
        any
    }

    /// Does the store whose transfer's arguments start at `key` put the value only into
    /// containers of the code outside every read: places rooted in variables this
    /// `Work::ReadOwn` callback captured from that code (`caller_capture`)? Only then does what
    /// the reader made stay itself (`share_stored`): a container it may have made itself (a
    /// variable of its own, a parameter) counts what it holds by read mode's rules.
    fn share_dest(&mut self, key: usize) -> bool {
        if !self.own_captures {
            return false;
        }
        if self.read_info.share_dests.is_none() {
            let mut stores = Stores::default();
            if let Some(hir::Def::Fn(f)) = self.cx.cur_def.map(|d| self.cx.hir.def(d)) {
                stores.block(&f.body.block);
            }
            let captured: Vec<LocalId> = match self.cx.cur_def {
                Some(d) => self.cx.fn_def(d).captures.iter().map(|c| c.inner).collect(),
                None => vec![],
            };
            let mut found = FxHashMap::default();
            for Store { keys, roots, .. } in stores.found {
                let callers = !roots.is_empty()
                    && roots
                        .iter()
                        .all(|&(r, _)| captured.contains(&r) && self.caller_capture(r));
                for k in keys {
                    found.insert(k, callers);
                }
            }
            self.read_info.share_dests = Some(found);
        }
        let dests = self.read_info.share_dests.as_ref();
        dests.and_then(|m| m.get(&key).copied()).unwrap_or(false)
    }

    /// The parameter of this `read` callback naming the lock's value, if this is one.
    fn lock_value(&self) -> Option<LocalId> {
        let def = self.cx.cur_def?;
        if !matches!(self.cx.closure_parent(def), Some((_, true))) {
            return None;
        }
        match self.cx.hir.def(def) {
            // After the captures, which lead the parameters.
            hir::Def::Fn(f) => f.params.get(f.captures.len()).map(|p| p.local),
            _ => None,
        }
    }

    /// How many `read` callbacks out from this one the frame holding the variable `root` of
    /// this callback is: through the captures of each callback around it (`closure_parents`),
    /// up to the one declaring it.
    fn root_levels(&mut self, root: LocalId) -> u64 {
        let Some(mut def) = self.cx.cur_def else {
            return OUTSIDE;
        };
        let (mut var, mut levels) = (root, 0u64);
        loop {
            let callback = matches!(self.cx.closure_parent(def), Some((_, true)));
            let f = self.cx.fn_def(def);
            let Some(c) = f.captures.iter().find(|c| c.inner == var) else {
                // Declared here: a callback's own variable (a reader's container; not this
                // callback's, whose own variables name what the walk cannot follow), or one of
                // the code around a chain of `Work::ReadOwn` callbacks, outside every read
                // however deep the chain starts (`own_deep`).
                return match levels {
                    0 => OUTSIDE,
                    _ if !callback && self.own_captures => OUTSIDE,
                    n => n,
                };
            };
            let parent = self.cx.closure_parent(def).and_then(|p| p.0);
            let (true, Some(p)) = (callback, parent) else {
                return OUTSIDE;
            };
            (var, levels, def) = (c.outer, levels + 1, p);
        }
    }
}

/// Each `Intrinsic::Transfer` a store gives a value (the address of its arguments), with the
/// roots of the places the store may put it in: an assignment's target, the other arguments
/// of a call (`s.add(v)`, `stash(out, v)`; also through a rest parameter's array literal).
#[derive(Default)]
struct Stores {
    found: Vec<Store>,
}

/// One store: its transfers, the roots of the places it may put the value in, and its other
/// arguments (`temps`), which are values the callback computes. For a call of a function by
/// name: `callee`, with the number of arguments, and `others`, the arguments that hold no
/// transfer.
struct Store {
    keys: Vec<usize>,
    roots: Vec<Root>,
    temps: Vec<Temp>,
    callee: Option<(DefId, usize)>,
    others: Vec<usize>,
}

/// An argument of a storing call that is no place and holds no transfer: its type, the
/// variables it reads, those it binds itself (`pats`: a pattern's in `v!` or `a ?? b`; `own`: a
/// `let`'s in the block a spread literal or `Array.from` becomes) and the functions it calls.
/// `opaque`: it also does what these do not tell (a call through a value or a table, module
/// state, a closure, an `await`, a jump out of it).
struct Temp {
    ty: TyId,
    locals: Vec<LocalId>,
    own: Vec<LocalId>,
    pats: Vec<hir::Pat>,
    callees: Vec<DefId>,
    opaque: bool,
}

impl Temp {
    fn of(e: &hir::Expr) -> Temp {
        let mut t = Temp {
            ty: e.ty,
            locals: vec![],
            own: vec![],
            pats: vec![],
            callees: vec![],
            opaque: false,
        };
        t.read(e);
        t
    }

    /// The variables it reads that it did not bind itself.
    fn outer(&self) -> impl Iterator<Item = LocalId> + '_ {
        (self.locals.iter().copied())
            .filter(|l| !self.own.contains(l) && !self.pats.iter().any(|p| binds(p, *l)))
    }

    fn read(&mut self, e: &hir::Expr) {
        match &e.kind {
            K::Local(l, _) => self.locals.push(*l),
            K::Call {
                callee: hir::Callee::Def(d, _),
                ..
            } => self.callees.push(*d),
            K::Call {
                callee: hir::Callee::Intrinsic(_),
                ..
            } => {}
            K::Call { .. } | K::Global(_) | K::Closure(_) | K::Await(_) => self.opaque = true,
            K::Match { arms, .. } => {
                for a in arms {
                    self.pats.push(a.pat.clone());
                }
            }
            K::Block(b) => return self.block(b),
            _ => {}
        }
        super::frame_envs::children(e, &mut |x| self.read(x));
    }

    /// A block's statements: what its `let`s and loops bind is its own; a jump out of it is
    /// not told by what it reads.
    fn block(&mut self, b: &hir::Block) {
        use hir::StmtKind as S;
        for s in &b.stmts {
            match &s.kind {
                S::Let { local, init } => {
                    self.own.push(*local);
                    init.iter().for_each(|e| self.read(e));
                }
                S::LetPat { pat, init } => {
                    self.pats.push((**pat).clone());
                    self.read(init);
                }
                S::Expr(e) => self.read(e),
                S::If { cond, then, els } => {
                    self.read(cond);
                    self.block(then);
                    els.iter().for_each(|b| self.block(b));
                }
                S::While {
                    cond, body, step, ..
                } => {
                    self.read(cond);
                    self.block(body);
                    step.iter().for_each(|e| self.read(e));
                }
                S::ForOf {
                    binding,
                    iter,
                    body,
                    ..
                } => {
                    self.pats.push((**binding).clone());
                    self.read(iter);
                    self.block(body);
                }
                S::Block(b) => self.block(b),
                S::Return(_) | S::Break(_) | S::Continue(_) | S::Try { .. } => self.opaque = true,
            }
        }
        if let Some(e) = &b.value {
            self.read(e);
        }
    }
}

/// A place's root variable, with the type of what the place holds.
type Root = (LocalId, TyId);

impl Stores {
    fn block(&mut self, b: &hir::Block) {
        b.stmts.iter().for_each(|s| self.stmt(s));
        if let Some(e) = &b.value {
            self.expr(e);
        }
    }

    fn stmt(&mut self, s: &hir::Stmt) {
        use hir::StmtKind as S;
        match &s.kind {
            S::Let { init, .. } => init.iter().for_each(|e| self.expr(e)),
            S::LetPat { init, .. } => self.expr(init),
            S::Expr(init) | S::Return(Some(init)) => self.expr(init),
            S::Return(None) | S::Break(_) | S::Continue(_) => {}
            S::If { cond, then, els } => {
                self.expr(cond);
                self.block(then);
                els.iter().for_each(|b| self.block(b));
            }
            S::While {
                cond, body, step, ..
            } => {
                self.expr(cond);
                self.block(body);
                step.iter().for_each(|e| self.expr(e));
            }
            S::ForOf { iter, body, .. } => {
                self.expr(iter);
                self.block(body);
            }
            S::Try {
                body,
                catch,
                finally,
            } => {
                self.block(body);
                catch.iter().for_each(|(_, b)| self.block(b));
                finally.iter().for_each(|b| self.block(b));
            }
            S::Block(b) => self.block(b),
        }
    }

    fn expr(&mut self, e: &hir::Expr) {
        match &e.kind {
            K::Assign { place, value } => {
                let keys = transfers_in(std::slice::from_ref(&**value));
                if !keys.is_empty() {
                    let root = place_root(place).map(|r| (r, place.ty));
                    self.found.push(Store {
                        keys,
                        roots: root.into_iter().collect(),
                        temps: vec![],
                        callee: None,
                        others: vec![],
                    });
                }
            }
            // A transfer is no store: the store it is part of names its destination.
            K::Call {
                callee: hir::Callee::Intrinsic(Intrinsic::Transfer),
                ..
            } => {}
            K::Call { callee, args } => {
                let keys = transfers_in(args);
                if !keys.is_empty() {
                    let callee = match callee {
                        hir::Callee::Def(d, _) => Some((*d, args.len())),
                        _ => None,
                    };
                    let others = (0..args.len())
                        .filter(|&i| transfers_in(std::slice::from_ref(&args[i])).is_empty())
                        .collect();
                    let roots = args
                        .iter()
                        .filter_map(|a| Some((place_root(a)?, a.ty)))
                        .collect();
                    let temps = args
                        .iter()
                        .filter(|a| place_root(a).is_none())
                        .filter(|a| transfers_in(std::slice::from_ref(*a)).is_empty())
                        .map(Temp::of)
                        .collect();
                    self.found.push(Store {
                        keys,
                        roots,
                        temps,
                        callee,
                        others,
                    });
                }
            }
            _ => {}
        }
        match &e.kind {
            K::Block(b) => self.block(b),
            _ => super::frame_envs::children(e, &mut |x| self.expr(x)),
        }
    }
}

/// The transfers among `xs` (the address of each one's arguments), also as the elements of an
/// array literal.
fn transfers_in(xs: &[hir::Expr]) -> Vec<usize> {
    let mut out = vec![];
    for x in xs {
        match &x.kind {
            K::Call {
                callee: hir::Callee::Intrinsic(Intrinsic::Transfer),
                args,
            } => {
                // Sema may transfer a transfer (a stored `slice()`): both go to the same frame.
                out.push(args.as_ptr() as usize);
                out.extend(transfers_in(args));
            }
            K::ArrayLit(es) => out.extend(transfers_in(es)),
            // Number literals: no transfer in them.
            K::ConstArray(_) => {}
            _ => {}
        }
    }
    out
}
