//! `spawn` of a call of unknown code (through a function value, a class's table or an interface): is
//! the function called async?
//!
//! - **An async function's call** is the new task's, as where its name is known: it works on copies of
//!   what this task may hold still (spawn_args.rs).
//! - **A function that is not async** runs here, as in Node, on the objects themselves, and so does
//!   the promise it returns, as after a call of a known one (hand.rs, #7362).
//!
//! Copies are made before a call, so the entry is asked first. The caller puts the entry's address in
//! a word of this thread ([`ASKED_WORD`]) and calls it with the values as they are. The entry of an
//! async function compares the word with its own address before anything else; where they are the
//! same it clears the word and returns null, and the caller calls it again with copies. Any other
//! function knows nothing of the word and has run. What it calls meanwhile has another address, so
//! none of that answers; a `spawn` in it puts the word back.
//!
//! **A function sema made that calls another one** is no function of the program: an interface's
//! entry of a method that a subclass overrides or that takes fewer parameters (`A.<dyn go>`), that of
//! a property that holds a function (`{ … }.<fn go>`), an interface adapter's, an object literal's, a
//! method read as a value, a function given for one that takes more. It passes the question on
//! ([`Cx::passes_asked`]): asked, it puts the address of the function it calls in the word, and what
//! that one gives, it gives. Only where it returns the call's promise as it is. One that converts
//! the result keeps it here, where the promise is awaited (widen.rs).
//!
//! The entries compare only in a program that spawns such calls ([`Cx::answers_asked`]).

use velt_sema::hir::{self, DefId, TyId};

use crate::lower::hook_calls::{self as hooks, ty, HookTy};
use crate::lower::spawn_args::{GivenArgs, SpawnedOn};
use crate::lower::{cfunc, cint, ice, Cx, FnLower, ScopeKind};
use crate::tls::{stable_id, TlsCall, ASKED_WORD};
use crate::vir::{BinOp, Local, Operand, Place, Rvalue, Ty};

/// [`Cx::std_used`]'s name for a program that spawns a call of unknown code.
pub(in crate::lower) const ASKS: &str = "spawnAsks";

/// What a function being lowered has to do with the question (module docs).
#[derive(Default)]
pub(in crate::lower) struct Ask {
    /// In a `spawn` of a call of unknown code: did an async function answer?
    pub(super) answered: Option<Local>,
    /// The function passes the question on.
    pub(in crate::lower) passes: bool,
    /// So does the next call through a pointer.
    pub(in crate::lower) next: bool,
}

impl Cx<'_> {
    /// Does an entry of function `def` answer a `spawn` that asks (module docs)?
    pub(in crate::lower) fn answers_asked(&self, def: DefId) -> bool {
        let f = self.fn_def(def);
        f.is_async && !f.is_generator && self.std_used(ASKS)
    }

    /// Does function `def`, which is not async, pass the question on to the one it calls (module docs)?
    pub(in crate::lower) fn passes_asked(&mut self, def: DefId) -> bool {
        self.std_used(ASKS) && made_to_call(self.fn_def(def)) && self.returns_lazy(def)
    }

    /// Is the promise a function returns marked where the new task may run it (hand.rs)?
    pub(super) fn marks_free(&self) -> bool {
        self.std_used(ASKS)
    }
}

/// Is `f` one of the functions sema makes that only call another (module docs), by the names it gives
/// them, which no source can write?
fn made_to_call(f: &hir::FnDef) -> bool {
    let only = match (f.body.block.stmts.as_slice(), &f.body.block.value) {
        ([], Some(_)) => true,
        ([s], None) => matches!(s.kind, hir::StmtKind::Return(Some(_))),
        _ => false,
    };
    let named = [".<", " adapter.", " literal."];
    // The parameters of a method read as a value and of a function given for one with other
    // parameters (`#args` is the program's own `arguments`).
    let numbered = |n: &str, of: &str| {
        n.strip_prefix(of)
            .is_some_and(|k| k.starts_with(|c: char| c.is_ascii_digit()))
    };
    let bound = |l: &hir::LocalDef| {
        numbered(&l.name, "#m") || numbered(&l.name, "#arg") || l.name.starts_with("<bind@")
    };
    let given = f.body.locals.iter().take(f.params.len());
    !f.is_async
        && !f.is_generator
        && only
        && (named.iter().any(|n| f.name.contains(n)) || given.into_iter().any(bound))
}

impl FnLower<'_, '_> {
    /// Was this function asked (module docs)?
    fn is_asked(&mut self) -> Operand {
        let me = (self.cx.cur_func).unwrap_or_else(|| ice("an entry outside a function"));
        let word = self.asked_word();
        let at = self.rvalue_temp(Ty::U64, Rvalue::Cast(cfunc(me), Ty::U64));
        self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, word, at))
    }

    /// Before the call `e` whose promise this function returns, where it passes the question on
    /// (`Ask::passes`): asked, it asks the function called. Of one called by its name that is async
    /// the answer is known.
    pub(in crate::lower) fn pass_ask(&mut self, e: &hir::Expr) {
        if !self.ask.passes || self.dead() || !self.lazy_return(e) {
            return;
        }
        let hir::ExprKind::Call { callee, .. } = &e.kind else {
            return;
        };
        let hir::Callee::Def(d, targs) = callee else {
            self.ask.next = true;
            return;
        };
        if !self.cx.answers_asked(*d) {
            let targs = targs.iter().map(|&t| self.sub(t)).collect();
            let to = self.cx.func_for_direct(*d, targs, self.mode);
            return self.pass_to(cfunc(to));
        }
        self.answer_spawn();
    }

    /// In a function that passes the question on: the parameter `a` that it gives on, as it is. Its
    /// caller has that for the call, and nothing here gives the parameter another value, so it needs
    /// no reference of its own meanwhile. (That pays for the question.)
    pub(in crate::lower) fn passed_on(&mut self, a: &hir::Expr) -> Option<Operand> {
        // (Sema's body shares what it gives on.)
        let a = match &a.kind {
            hir::ExprKind::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::Share),
                args,
            } => args.first()?,
            _ => a,
        };
        let hir::ExprKind::Local(l, _) = a.kind else {
            return None;
        };
        let ty = self.sub(a.ty);
        if !self.ask.passes || !self.cx.counted(ty) {
            return None;
        }
        let kind = hir::ExprKind::Local(l, hir::UseMode::Borrow);
        Some(self.borrowed_arg(&hir::Expr { kind, ..a.clone() }))
    }

    /// Where this function was asked, the one at `to`, which it calls next, is.
    pub(in crate::lower) fn pass_to(&mut self, to: Operand) {
        let asked = self.is_asked();
        let on = self.new_block();
        self.when(asked, on);
        let to = self.as_usize(to);
        self.set_asked_word(to);
        self.goto(on);
        self.switch_to(on);
    }

    /// First in the entry of an async function: null for a `spawn` that asks (module docs).
    pub(in crate::lower) fn answer_spawn(&mut self) {
        let asked = self.is_asked();
        let on = self.new_block();
        self.when(asked, on);
        self.set_asked_word(cint(0, Ty::U64));
        self.emit_return(Some(cint(0, Ty::Ptr)));
        self.switch_to(on);
    }

    /// The promise of a spawned call of `call`'s code (callee.rs `call_entry_at`) on `on`, whose
    /// first argument is `first`: `argv` are the arguments `args` as they are and `given` their
    /// values; `spread`: the last one's elements are arguments of their own. Whether an async
    /// function answered is left in [`Ask::answered`].
    pub(in crate::lower) fn ask_call(
        &mut self,
        call: (Operand, Vec<Ty>, TyId, crate::lower::callee::Gives),
        first: Operand,
        argv: Vec<Operand>,
        (args, spread): (&[hir::Expr], bool),
        (mut on, given): (SpawnedOn, GivenArgs),
    ) -> Operand {
        self.cx.note_std_use(ASKS);
        let (ret, throws) = (call.2, call.3);
        let fut = self.temp(Ty::Ptr);
        // Whichever function it is: what follows an answer is on one of two ways.
        let done_with = self.let_go_now();
        let outer = self.asked_word();
        let outer = Operand::Copy(Place::local(self.copy_to_temp(outer, Ty::U64)));
        let entry = self.as_usize(call.0.clone());
        self.set_asked_word(entry);
        let v = self.call_entry_at(call.clone(), first, argv);
        self.keep_promise(v, fut);
        if self.dead() {
            return Operand::Copy(Place::local(fut));
        }
        let word = self.asked_word();
        self.set_asked_word(outer);
        let zero = cint(0, Ty::U64);
        let answered = self.rvalue_temp(Ty::Bool, Rvalue::Binary(BinOp::Eq, word, zero));
        let flag = self.copy_to_temp(answered.clone(), Ty::Bool);
        self.ask.answered = Some(flag);
        let done = self.new_block();
        self.when(answered, done);
        // The callee keeps a share of each: the copies are released before the task starts.
        self.push_scope(ScopeKind::Temps);
        let (mut vals, at): (Vec<_>, Vec<usize>) = given.into_iter().unzip();
        self.transfer_copies(&mut on, &mut vals, &done_with);
        let mut out = (vec![], vec![]);
        for ((v, _), i) in vals.into_iter().zip(at) {
            self.push_borrow((args, i), v, spread, None, &mut out);
        }
        let open = Self::open_of(&mut on);
        // Until the spawn released the rest of what it was given (spawn.rs). A function that is not
        // async is given nothing for another task.
        let given: Vec<TyId> = args.iter().map(|a| a.ty).collect();
        let promises = self.promise_given(on.ty(), &given);
        self.call_handing(promises);
        let first = self.spawned_first(on);
        // The new task starts from the empty async context (context.rs).
        let context = self.cx.context_frame_ty().is_some();
        let here = context.then(|| self.context_swap(cint(0, Ty::U64)));
        let v = self.park_call(open, first.clone(), throws.throws.is_some(), |lw| {
            lw.call_entry_at((call.0, out.1, ret, throws), first, out.0)
        });
        if let Some(here) = here {
            self.context_swap(here);
        }
        self.keep_promise(v, fut);
        self.pop_scope();
        self.goto(done);
        self.switch_to(done);
        let ret = self.sub(ret);
        self.owned_result(Some(fut), ret)
    }

    /// The promise `v`, a call's result, in `fut`.
    fn keep_promise(&mut self, v: Operand, fut: Local) {
        if self.dead() {
            return;
        }
        if let Operand::Copy(p) = &v {
            self.take_temp(p);
        }
        self.assign(Place::local(fut), Rvalue::Use(v));
    }

    /// The promise `fut` (type `t`) of a spawned call of unknown code: this task starts it, unless
    /// an async function answered, or it is one the new task may run (hand.rs).
    pub(super) fn start_unasked(&mut self, answered: Local, fut: &Operand, t: TyId) {
        let (asks, start, on) = (self.new_block(), self.new_block(), self.new_block());
        self.branch(Operand::Copy(Place::local(answered)), on, asks);
        self.switch_to(asks);
        let f = self.as_usize(fut.clone());
        let free = hooks::sched_free(self, ty::USize::arg(f)).emit(self).op();
        self.branch(free, on, start);
        self.switch_to(start);
        self.start_kept(fut.clone(), t);
        self.goto(on);
        self.switch_to(on);
    }

    fn asked_word(&mut self) -> Operand {
        let get = TlsCall::Get {
            id: stable_id(ASKED_WORD),
            bits: 64,
            init: 0,
        };
        self.tls_call(get, vec![])
    }

    fn set_asked_word(&mut self, to: Operand) {
        let set = TlsCall::Set {
            id: stable_id(ASKED_WORD),
            bits: 64,
            init: 0,
        };
        self.tls_call(set, vec![to]);
    }
}
