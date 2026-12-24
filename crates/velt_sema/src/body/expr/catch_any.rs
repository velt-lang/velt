//! The `catch` of Node's `TypeError` for a call through `any` that holds no function (#1422).
//! velt_vir throws that error to the innermost `catch` of the same function when the `catch`'s
//! type takes a `TypeError` (velt_vir any_not_fn.rs). Typing never grows for it, with one
//! exception that changes no program that compiles: a `catch` whose `try` throws nothing (its
//! variable is `never`) but calls through `any` gets the type `TypeError` when its body does not
//! use the variable (a `never` variable read ends the path there, which a `TypeError` would
//! not: unused, both are the same), or else when its body checks the same either way.
//!
//! A `never` variable's first use ends the path through the `catch`; a `TypeError` one lets it
//! go on. So the body is checked as a trial both ways ([`FnCx::handler_trial`]), and takes the
//! `TypeError` only when
//!
//! - it checks without a diagnostic and throws the same (a `throw e` throws what it threw
//!   before, the check's error being in no error type (rethrow.rs), as `throw new Error(…)` does; the members of a
//!   `TypeError` are standard library calls that throw nothing; a typed proxy's field read
//!   counts nothing here, its error never being a compile error), and leaves the same narrowing
//!   (when the `try` body ends every path and the `catch` goes on, the code after the `try` is
//!   reached, as TypeScript reaches it: a function whose end that reaches without a `return` is
//!   refused, as tsc refuses it, TS2366);
//! - the code that now runs after the variable's use is checked against nothing a `never`
//!   variable left unchecked ([`fits_handler`]): of the variables declared outside the `catch`
//!   it reads none declared without a value (`let x;`, which may be unassigned there, or the
//!   `this` of a constructor, whose fields may be) and no promise (a promise moved to a spawned
//!   call can't be used again), it assigns only those with a value on every path (a module-level
//!   `let`, a `let` or `const` with a value, a parameter, a destructured or `for...of` binding,
//!   a method's `this`; what such an assignment narrows lives in the `catch`'s scope, and what
//!   it unnarrows is unnarrowed after the `try` too, as on a path through a `catch` that takes
//!   any error), creates no closure,
//!   declares no `let` without a value or `using` one it moves, leaves by a `break` or `continue`
//!   only where the variables around it allow it ([`FnCx::may_jump`]), and returns values that
//!   leave the function's inferred result type as it was, or widen it where the `try` has
//!   something that raises the error itself ([`FnCx::leaves_as`]); and
//! - the path through it reaches the code after the `try` with the facts the path through the
//!   `try` body brings: the `try` body leaves everything as it was (`plain_try`: it assigns
//!   no variable declared outside it without a value, moves none for good (a promise, a
//!   `using` variable: any other move is a share where the variable is used again), makes no
//!   closure that does or changes one without a value, establishes no narrowing, throws nothing),
//!   or the
//!   `catch` only leaves the function (`return`, `throw`). A throw or `return` out of it leaves
//!   with the state its start has, which the moves check already passes on to the enclosing
//!   `catch` and `finally` blocks for every `catch` (`moves::tries`). A variable with a value
//!   keeps one on every path (#4446), and its type is the join of its narrowings at every point
//!   of the `try` body, which the body leaves (`catch_kept`; #4457, #4474).
//!   A `return`, `break` or `continue` in the `try` body (also every case of a `switch`) leaves
//!   on a path the `catch`'s doesn't meet; what it narrows on the paths that go on is that
//!   narrowing (`if (x === null) return`).
//!
//! Any other that checks and throws the same takes it as the program is written, unless that
//! gives the program errors (`catch_as_written`); then it keeps `never`, and the call stops the
//! program.
//!
//! A write to a frozen value (#2623, #3513) raises Node's `TypeError` the same way (owner
//! decision q105): its error hook's call (`hook_calls::Call::emit_fault`) adds nothing to the
//! typed throw sets, velt_vir throws it to the innermost `catch` of the same function that takes
//! a `TypeError` and ends the process with Node's `Uncaught TypeError: …` report (exit code 1)
//! anywhere else, a caller's `catch` included, and a `try` around one is typed by the rules
//! above. For `plain_try`, the guard of such a write leaves the facts as they were: the hook's
//! `never` call, and the store into a field or an element after it (the variable holding the
//! object is not assigned). Catching it in a caller, as Node does, is #3955's.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::locals::NarrowState;
use crate::body::{FnCx, Frame, LocalKind};
use crate::defs::ThrowSrc;
use crate::hir::{self, TyId, UseMode};
use crate::visit::VisitMut;

use super::catch_as_written::used;

/// Whether a `try` body calls through `any`, and if so whether it leaves the facts the code
/// after the `try` is checked against as they were (module docs).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum AnyTry {
    No,
    Plain,
    Changes,
}

/// What a trial check of a `catch` body found ([`FnCx::handler_trial`]).
struct Trial {
    /// No diagnostic, and [`fits_handler`].
    fits: bool,
    /// No diagnostic.
    clean: bool,
    /// The definitions there were before it.
    defs: usize,
    /// What the body throws.
    throws: Vec<ThrowSrc>,
    narrow: NarrowState,
    diverges: bool,
    /// A `break` or `continue` leaves it for a loop or `switch` around the `try`: may it, by what
    /// the variables declared there hold ([`FnCx::may_jump`])?
    jumps: Option<bool>,
    /// What is known where one does, where the loop or `switch` asks.
    jump_states: Vec<NarrowState>,
    /// The types of the values it returns, where the function's result is inferred.
    returns: Vec<TyId>,
}

impl FnCx<'_, '_> {
    /// A call through `any` was made here (dynamic_member.rs): counted in user modules only,
    /// where velt_vir throws the `TypeError`.
    pub(crate) fn note_any_call(&mut self) {
        if !self.cx.scopes[self.module].is_std {
            self.f.any_calls += 1;
        }
    }

    /// Is a dynamic value (`any`, `unknown`, `object`, `Function`) of type `ty` moved out of a
    /// variable shared instead, in a `try` with a `catch` of a user module? In a program whose
    /// objects or arrays keep frozen marks (`crate::freezable`), a value of any type is: a write
    /// in the `try` may raise a frozen write's `TypeError` there, which the `catch` takes only
    /// from a plain `try` (#5052). A `try` body that
    /// moves a variable declared outside it keeps its `catch` from taking the `TypeError` that
    /// lowering throws there (`plain_try`): `ToString`'s of a value put in an array, an object or
    /// a call's arguments (#4376), as for an argument of a call through `any` (dynamic_member.rs).
    /// So is a record viewed with named members (`{ n: number } & Record<string, unknown>`), each
    /// read of which is checked, and a record such a view is made of (`r as O`, #5594).
    pub(crate) fn shares_in_catch(&self, ty: TyId) -> bool {
        self.f.catch_depth > 0
            && !self.cx.scopes[self.module].is_std
            && (self.cx.dynamic(ty).is_some()
                || (self.record_args(ty)).is_some_and(|(_, v)| self.cx.dynamic(v).is_some())
                || !self.cx.objects.frozen_keys.is_empty())
    }

    /// A write of a frozen value's type was made here (`hook_calls::Call::emit_fault`): counted
    /// in user modules only, as a call through `any` is.
    pub(crate) fn note_frozen_fault(&mut self) {
        if !self.cx.scopes[self.module].is_std {
            self.f.frozen_faults += 1;
        }
    }

    /// A conversion out of a dynamic value was made here (`unbox_dynamic`): it may fail with a
    /// `TypeError`, which a `catch` of this function takes (#4712). Counted in user modules, and
    /// in the std modules whose `catch` takes it (`CAST_CATCH_MODULES`, #5294).
    pub(crate) fn note_cast_fault(&mut self) {
        let path = self.cx.modules[self.module].path.as_str();
        if !self.cx.scopes[self.module].is_std
            || velt_common::std_modules::CAST_CATCH_MODULES.contains(&path)
        {
            self.f.cast_faults += 1;
        }
    }

    /// The errors of a write to a frozen value (std/lang/hooks/frozen.velt) the program has.
    pub(crate) fn frozen_fault_defs(&self) -> Vec<hir::DefId> {
        [
            velt_common::std_hook!(frozen_write_error),
            velt_common::std_hook!(frozen_define_error),
            velt_common::std_hook!(frozen_add_error),
            velt_common::std_hook!(frozen_define_add_error),
            velt_common::std_hook!(frozen_delete_error),
            velt_common::std_hook!(frozen_array_write),
            velt_common::std_hook!(frozen_array_fail),
        ]
        .into_iter()
        .filter_map(|n| self.cx.prelude_fn(n))
        .collect()
    }

    /// The type of a `catch`'s variable: `ety` from what its `try` throws (`srcs`), or
    /// `TypeError` for a `never` one whose `try` calls through `any` (`calls_any`), under the
    /// module docs' rule; a typed one widens by `TypeError` where the `try` calls through `any`
    /// or faults (`widens`, #4690). Where the `try` calls `JSON.stringify` (`json`, #4372), whose errors
    /// are whatever the program's own code throws, it is an `any` in place of that `TypeError`,
    /// and in place of a type that leaves out a `TypeError` when the body checks the same.
    pub(crate) fn not_fn_catch_type(
        &mut self,
        ety: TyId,
        (calls_any, widens, json): (AnyTry, bool, bool),
        pat: Option<&ast::Pattern>,
        blk: &ast::Block,
        srcs: &[ThrowSrc],
        span: Span,
    ) -> TyId {
        if calls_any == AnyTry::No {
            return ety;
        }
        let typed = ety != self.cx.ty.never;
        if typed && !json {
            return match widens {
                true => self.widened_catch_type(ety, pat, blk, srcs, span),
                false => ety,
            };
        }
        let name = match pat.map(|p| &p.kind) {
            None => None,
            Some(ast::PatternKind::Ident(n)) => Some(n.name.as_str()),
            // `catch ({ message })` reads it.
            Some(_) if typed || !self.reads_as_written() => return ety,
            Some(_) => Some(""),
        };
        let Some(d) = self.cx.prelude_adt("TypeError") else {
            return ety;
        };
        let te = self.cx.ty.intern(crate::hir::TyKind::Adt(d, vec![]));
        let te = match self.cx.any_type().filter(|_| json) {
            Some(any) => any,
            None => te,
        };
        if typed && self.cx.dynamic(ety).is_some() {
            return ety;
        }
        if name.is_none_or(|n| !n.is_empty() && !used(blk, n)) {
            return te;
        }
        let key = (blk.span, self.named_local_types(&wrap(blk)));
        let taken = match self.catch_choices.get(&key) {
            Some(&taken) => taken,
            None => {
                let taken = match typed {
                    true => (self.checks_the_same(srcs, pat, blk, (ety, te), span)).then_some(te),
                    false => {
                        let calls = (calls_any, widens);
                        match self.takes_type_error(srcs, pat, blk, te, calls, span) {
                            true => Some(te),
                            false => self.takes_tested(srcs, (pat, blk), te, calls, span),
                        }
                    }
                };
                self.catch_choices.insert(key, taken);
                taken
            }
        };
        taken.unwrap_or(ety)
    }

    /// The type of a `catch` whose `try` throws `ety` (not `never`) and calls through `any`, reads
    /// or writes a member of one, or makes a runtime fault (`widens`): `ety | TypeError` when
    /// `ety` doesn't hold a `TypeError` and the body checks the same with either type (it throws the same and leaves the same narrowing,
    /// a `throw e` being the usual difference), else `ety` (#4690). Unlike a `never` variable's,
    /// the body is reached with either, so nothing else changes.
    fn widened_catch_type(
        &mut self,
        ety: TyId,
        pat: Option<&ast::Pattern>,
        blk: &ast::Block,
        srcs: &[ThrowSrc],
        span: Span,
    ) -> TyId {
        let name = match pat.map(|p| &p.kind) {
            None => None,
            Some(ast::PatternKind::Ident(n)) => Some(n.name.as_str()),
            Some(_) => return ety,
        };
        let Some(d) = self.cx.prelude_adt("TypeError") else {
            return ety;
        };
        let te = self.cx.ty.intern(crate::hir::TyKind::Adt(d, vec![]));
        if self.cx.error_outside(Some(ety), Some(te)).is_none() {
            return ety;
        }
        let Some(wide) = self.cx.join_errors(Some(ety), Some(te)) else {
            return ety;
        };
        if name.is_none_or(|n| !used(blk, n)) {
            return wide;
        }
        let key = (blk.span, self.named_local_types(&wrap(blk)));
        let taken = match self.catch_choices.get(&key) {
            Some(&taken) => taken,
            None => {
                let mut w = self.handler_trial(srcs, pat, blk, (wide, true), span);
                let written = w.clean && self.reads_as_written();
                let fits = (w.fits || written) && {
                    let mut n = self.handler_trial(srcs, pat, blk, (ety, false), span);
                    self.keep_rethrown(ety, &mut w, &mut n);
                    self.same_throws(&w.throws, &n.throws, w.defs)
                        && self.leaves_as(&w, &n, (blk.span, false), (w.fits, written))
                };
                let taken = fits.then_some(wide);
                self.catch_choices.insert(key, taken);
                taken
            }
        };
        taken.unwrap_or(ety)
    }

    /// Does the `catch` body `blk` check the same with a `TypeError` variable (`te`) as with a
    /// `never` one (module docs)?
    pub(super) fn takes_type_error(
        &mut self,
        srcs: &[ThrowSrc],
        pat: Option<&ast::Pattern>,
        blk: &ast::Block,
        te: TyId,
        (calls_any, raises): (AnyTry, bool),
        span: Span,
    ) -> bool {
        let mut t = self.handler_trial(srcs, pat, blk, (te, true), span);
        let strict = t.fits
            && (calls_any == AnyTry::Plain && t.jumps.is_none_or(|ok| ok)
                || t.diverges && t.jumps.is_none());
        let written = t.clean && self.reads_as_written();
        if !strict && !written {
            return false;
        }
        let never = self.cx.ty.never;
        let n = self.handler_trial(srcs, pat, blk, (never, false), span);
        self.drop_rethrown(&mut t.throws);
        // A `try` body that ends every path no longer ends the statement when the `catch` goes
        // on: the code after it is reached, as TypeScript reaches it (a function whose end that
        // makes reachable without a `return` is refused, as tsc refuses it, TS2366).
        self.same_throws(&t.throws, &n.throws, t.defs)
            && self.leaves_as(&t, &n, (blk.span, raises), (strict, written))
    }

    /// Does the `catch` body `blk` check without a diagnostic and throw and narrow the same with
    /// its variable of type `te` as with `ety`, what its `try` throws?
    fn checks_the_same(
        &mut self,
        srcs: &[ThrowSrc],
        pat: Option<&ast::Pattern>,
        blk: &ast::Block,
        (ety, te): (TyId, TyId),
        span: Span,
    ) -> bool {
        let t = self.handler_trial(srcs, pat, blk, (te, false), span);
        if !t.clean {
            return false;
        }
        let mut n = self.handler_trial(srcs, pat, blk, (ety, false), span);
        n.throws.retain(|s| !self.quiet_std_call(s));
        self.same_throws(&t.throws, &n.throws, t.defs)
            && t.narrow == n.narrow
            && t.diverges == n.diverges
    }

    /// The `catch` body `blk` checked with its variable of type `ety`, rolled back (`fault`: as
    /// for [`handler`](Self::handler)).
    fn handler_trial(
        &mut self,
        srcs: &[ThrowSrc],
        pat: Option<&ast::Pattern>,
        blk: &ast::Block,
        (ety, fault): (TyId, bool),
        span: Span,
    ) -> Trial {
        let mark = crate::body::recheck::Mark::here(self.cx);
        let frames = self.trial_frames();
        let diags = self.cx.diags.len();
        let temps = self.call_temps.len();
        let first = self.f.locals.len();
        let defs = self.cx.defs.len();
        let thrown = self.thrown().len();
        let returned = self.returned_types().len();
        for lp in &mut self.f.loops {
            (lp.has_break, lp.has_continue) = (false, false);
            lp.break_states.clear();
            lp.continue_states.iter_mut().for_each(|c| c.clear());
        }
        let (_, body) = self.handler(srcs.to_vec(), pat, blk, (ety, fault), span);
        let fits = fits_handler(
            &body,
            first,
            &self.f.kinds,
            &self.f.unset_lets,
            self.this_set(),
            |t| self.cx.holds_promise(t),
        );
        let clean = !mark.own_failed(self.cx);
        let t = Trial {
            fits: clean && fits,
            clean,
            defs,
            throws: self.thrown()[thrown..].to_vec(),
            narrow: self.narrow_state(),
            diverges: crate::flow::block_diverges(&body, &self.cx.ty),
            jumps: self.may_jump(),
            jump_states: (self.f.loops.iter())
                .flat_map(|lp| {
                    lp.break_states
                        .iter()
                        .chain(lp.continue_states.iter().flatten())
                })
                .cloned()
                .collect(),
            returns: self.returned_types().split_off(returned),
        };
        mark.rollback(self.cx);
        self.cx.diags.truncate(diags);
        self.call_temps.truncate(temps);
        self.restore_trial_frames(frames);
        t
    }

    /// Does the `catch` body checked as `t`, with a `TypeError` in its variable's type, leave the
    /// code around the `try` the facts it leaves it without (`n`)? A value it returns made from
    /// a `never` variable has no type of its own there: the function's inferred result is the
    /// same when an earlier `return` gives the type it has now, or an `any`, or when another one
    /// is found to (`body::late_returns`). Where the `try` has something that `raises` the error
    /// itself, the result may become the union with the value's type, as TypeScript infers it, and
    /// what the value was without the error doesn't matter; not where it is an error object, whose
    /// callers would have to tell it apart. `at`: the `catch`'s block. `strict`: did it fit the
    /// module docs' rule so far; `written`: may it be read as written (`catch_as_written`), whatever
    /// facts it leaves?
    fn leaves_as(
        &mut self,
        t: &Trial,
        n: &Trial,
        (at, raises): (Span, bool),
        (strict, written): (bool, bool),
    ) -> bool {
        let strict = strict && t.narrow == n.narrow && t.jump_states == n.jump_states;
        if !strict && !written {
            return false;
        }
        let returns = self.returns_as(t, n, at, raises);
        if returns && !strict {
            self.note_as_written(at);
        }
        returns
    }

    /// The part of [`FnCx::leaves_as`] that is about the values returned.
    fn returns_as(&mut self, t: &Trial, n: &Trial, at: Span, raises: bool) -> bool {
        let plain = |cx: &Self, t: TyId| {
            use crate::hir::TyKind::{Bool, Float, Int, Str};
            matches!(cx.cx.ty.kind(t), Str | Bool | Float(_) | Int(_))
        };
        if t.returns.len() != n.returns.len() {
            let raises =
                raises && (t.returns.iter()).all(|&a| n.returns.contains(&a) || plain(self, a));
            return raises && self.wants_returned(at, t.returns.clone(), raises);
        }
        let earlier = self.returned_types();
        let never = self.cx.ty.never;
        let (mut later, mut widens) = (vec![], raises);
        for (&a, &b) in t.returns.iter().zip(&n.returns).filter(|(a, b)| a != b) {
            let any = |e: &TyId| self.cx.dynamic(*e) == Some(crate::any::Dynamic::Any);
            if b == never && earlier.iter().any(|e| *e == a || any(e)) {
                continue;
            }
            if !raises && !self.cx.holds_never(b) {
                return false;
            }
            // `return e`: the result had no such value, and `Object.keys` and `in` take no union
            // with an error.
            widens &= b != never || plain(self, a);
            later.push(a);
        }
        later.is_empty() || self.wants_returned(at, later, widens)
    }

    /// `throw e` after a test (`if (e instanceof A) return; throw e;`) may count less as thrown
    /// where a test leaves an `e` that may be a `TypeError` too (`w`) nothing else, or more, where
    /// the rest is no type of its own, than for an `e` of type `ety` (`n`). What the function
    /// throws stays what it was: kept for the `throw` (`beyond_faults`), and taken out of what is
    /// compared.
    fn keep_rethrown(&mut self, ety: TyId, w: &mut Trial, n: &mut Trial) {
        for s in std::mem::take(&mut n.throws) {
            match s {
                ThrowSrc::Direct(t, at)
                    if self.rethrow_spans.contains(&at)
                        && self.cx.error_outside(Some(ety), Some(t)).is_none() =>
                {
                    self.rethrow_types.insert(at, t);
                    w.throws.retain(|x| x.span() != at);
                }
                s => n.throws.push(s),
            }
        }
    }

    /// May a `catch` body that a call through `any` reached leave it by the `break`s and
    /// `continue`s found since the loops' marks were cleared (`None`: there is none)? A path back
    /// to a loop's start, or out of it, that nothing took before may read a `let` no value was
    /// assigned to, or use a promise or a `using` variable again that was moved.
    fn may_jump(&self) -> Option<bool> {
        let left = |lp: &&crate::body::LoopCx| lp.has_break || lp.has_continue;
        let depth = (self.f.loops.iter().filter(left))
            .map(|lp| lp.depth)
            .max()?;
        let unset = |l: &hir::LocalId| self.f.unset_lets.contains(l);
        let moved = |l: &hir::LocalId| {
            matches!(self.f.kinds.get(l.0 as usize), Some(LocalKind::Using))
                || self.holds_promise(self.local_ty(*l))
        };
        let names = |s: &crate::body::Scope| s.names.values().copied().collect::<Vec<_>>();
        Some(
            !(self.f.scopes.iter()).any(|s| names(s).iter().any(unset))
                && !(self.f.scopes.iter().take(depth)).any(|s| names(s).iter().any(moved)),
        )
    }

    /// Does a `catch` body that throws `te` with a `TypeError` variable throw what it throws
    /// with a `never` one (`nv`)? A `TypeError`'s members are calls of the standard library's
    /// that throw nothing. `defs`: the definitions before the first of the two.
    fn same_throws(&mut self, te: &[ThrowSrc], nv: &[ThrowSrc], defs: usize) -> bool {
        // A method of an object the body itself makes is another one in each trial.
        let key = |s: &ThrowSrc| match s {
            ThrowSrc::Call(d, _, at)
            | ThrowSrc::Slot {
                iface: d, span: at, ..
            } if d.0 as usize >= defs => format!("made {at:?}"),
            s => format!("{s:?}"),
        };
        let mut rest: Vec<(&ThrowSrc, String)> = nv.iter().map(|s| (s, key(s))).collect();
        for s in te {
            let k = key(s);
            if let Some(i) = rest.iter().position(|r| r.1 == k) {
                rest.swap_remove(i);
                continue;
            }
            let quiet = self.quiet_std_call(s);
            if !quiet && !self.proxy_field_read(s) {
                return false;
            }
        }
        // `e.message` of a `RangeError`, which reads a union's member with the `TypeError`; and
        // `new Set([e.name])`, whose elements have another type.
        rest.iter()
            .all(|(s, _)| self.proxy_field_read(s) || self.quiet_std_call(s))
    }

    /// Is `s` a typed proxy's field read (reached after the variable's use, or one that is
    /// none at the other type)? Its error is never a compile error (`FnCx::proxy_field_src`).
    fn proxy_field_read(&self, s: &ThrowSrc) -> bool {
        match s {
            ThrowSrc::Call(_, a, at) => a.is_empty() && self.proxy_field_spans.contains(at),
            // The `TypeError` of a write its trap refuses (`refusal_src`).
            ThrowSrc::Direct(_, at) => self.proxy_field_spans.contains(at),
            _ => false,
        }
    }

    /// Is `s` a call of the standard library's that throws nothing?
    fn quiet_std_call(&mut self, s: &ThrowSrc) -> bool {
        let std_call = matches!(s, ThrowSrc::Call(g, ..)
            if self.cx.try_fn(*g).is_some_and(|f| self.cx.scopes[f.module].is_std));
        let never = self.cx.ty.never;
        std_call
            && crate::body::returns::srcs_now(self.cx, std::slice::from_ref(s))
                .is_none_or(|t| t == never)
    }

    /// May a `try` or `catch` body not assign local `l`, or a part of it (`plain_try`,
    /// [`fits_handler`]): it has no value on every path, as a `let` or `const` with one, a
    /// parameter, a destructured or `for...of` binding and a method's `this` have? A `let`
    /// declared without one (or a late `const`) may be unassigned on the path into the `catch`,
    /// and the fields of `this` a constructor assigns may be too.
    pub(crate) fn late_local(&self, l: hir::LocalId) -> bool {
        late(
            self.f.kinds.get(l.0 as usize),
            self.f.unset_lets.contains(&l),
            self.this_set(),
        )
    }

    fn this_set(&self) -> bool {
        this_set(&self.f)
    }

    /// The types of the values returned so far, where the result type is inferred.
    fn returned_types(&self) -> Vec<TyId> {
        self.f.returns.values.iter().map(|v| v.ty).collect()
    }

    /// Where a throw here is recorded (`FnCx::throw_src`).
    fn thrown(&self) -> &[ThrowSrc] {
        match self.f.tries.last() {
            Some(t) => t,
            None => &self.f.uncaught,
        }
    }
}

/// Are all of `this`'s fields assigned wherever the body of `f` reads it: a method's (not a
/// constructor's, which assigns them)?
fn this_set(f: &Frame) -> bool {
    use crate::defs::FnKind;
    matches!(f.kind, FnKind::Method | FnKind::IfaceDefault)
}

/// May local `l` of `f`, which a closure captures, have no value on some path?
pub(in crate::body) fn late_in(f: &Frame, l: hir::LocalId) -> bool {
    let unset = f.unset_lets.contains(&l);
    late(f.kinds.get(l.0 as usize), unset, this_set(f))
}

/// May a local of kind `kind` have no value on some path ([`FnCx::late_local`])? `unset`: it is a
/// `let` that may not be assigned yet, or a closure's capture of one; `this_set`: `this`'s fields are all assigned.
fn late(kind: Option<&LocalKind>, unset: bool, this_set: bool) -> bool {
    let set = match kind {
        Some(LocalKind::Let | LocalKind::Const | LocalKind::Param)
        | Some(LocalKind::Bind | LocalKind::Elem | LocalKind::Capture) => true,
        Some(LocalKind::This) => this_set,
        _ => false,
    };
    !set || unset
}

/// Is the `catch` body `b` (checked with a `TypeError` variable, the first of its locals
/// `first`) one whose every run after its variable's use is checked against what it was before
/// (module docs)? `kinds` are the function's local kinds, `unset` its `let`s that may have no value
/// yet, `this_set`: `this`'s fields are all assigned ([`late`]).
fn fits_handler(
    b: &hir::Block,
    first: usize,
    kinds: &[LocalKind],
    unset: &rustc_hash::FxHashSet<hir::LocalId>,
    this_set: bool,
    mut promise: impl FnMut(TyId) -> bool,
) -> bool {
    use hir::ExprKind as H;
    use hir::StmtKind as S;
    struct Fits<'k, C> {
        first: usize,
        kinds: &'k [LocalKind],
        unset: &'k rustc_hash::FxHashSet<hir::LocalId>,
        this_set: bool,
        promise: C,
        /// The next local occurrence is an allowed read of an outer one.
        read: bool,
        ok: bool,
    }
    impl<C: FnMut(TyId) -> bool> Fits<'_, C> {
        fn own(&self, l: hir::LocalId) -> bool {
            l.0 as usize >= self.first
        }
    }
    impl<C: FnMut(TyId) -> bool> VisitMut for Fits<'_, C> {
        fn stmt(&mut self, s: &mut hir::Stmt) {
            if let S::Let { init: None, .. } = &s.kind {
                self.ok = false;
            }
        }
        fn expr(&mut self, e: &mut hir::Expr) {
            match &e.kind {
                // A variable declared with a value is initialized wherever it can be read (not
                // `this`, whose fields a constructor may not have assigned yet); a value moved
                // for good (a promise, `moves`) or a `using` one would make a later use an error.
                H::Local(l, mode) => {
                    let k = self.kinds.get(l.0 as usize);
                    let fixed = match k {
                        Some(LocalKind::This) => self.this_set,
                        Some(LocalKind::Capture) => true,
                        _ => !self.unset.contains(l),
                    };
                    let moves = *mode == UseMode::Move
                        && (matches!(k, Some(LocalKind::Using)) || (self.promise)(e.ty));
                    let outer = !self.own(*l);
                    self.read = outer && fixed && !(self.promise)(e.ty);
                    self.ok &= !moves && (!outer || self.read);
                }
                // An outer variable with a value keeps one; what the assignment narrows ends
                // with the `catch`'s scope, and what it unnarrows stays unnarrowed after it.
                H::Assign { place, .. } | H::CompoundAssign { place, .. } => match root(place) {
                    Root::Local(l) if self.own(l) => {}
                    Root::Local(l)
                        if !late(
                            self.kinds.get(l.0 as usize),
                            self.unset.contains(&l),
                            self.this_set,
                        ) => {}
                    Root::Global => {}
                    _ => self.ok = false,
                },
                H::Closure(_) => self.ok = false,
                _ => {}
            }
        }
        fn local(&mut self, l: &mut hir::LocalId) {
            if !self.own(*l) && !std::mem::take(&mut self.read) {
                self.ok = false;
            }
        }
    }
    let mut v = Fits {
        first,
        kinds,
        unset,
        this_set,
        promise: &mut promise,
        read: false,
        ok: true,
    };
    crate::visit::block(&mut b.clone(), &mut v);
    v.ok
}

impl FnCx<'_, '_> {
    /// Does closure `d`, made in a `try` body, leave the variables it captures with values: none
    /// moved into it (an owned capture is a copy), and none it assigns or changes without one
    /// ([`FnCx::late_local`])? An assignment's narrowing is the `try`'s, compared with what it
    /// was before. Its body is checked where it is made, so its captures are known.
    pub(crate) fn keeps_outer(&mut self, d: hir::DefId) -> bool {
        use hir::PassMode as P;
        let caps: Vec<(hir::Capture, TyId)> = match self.cx.defs.get(d.0 as usize) {
            Some(Some(hir::Def::Fn(f))) => (f.captures.iter())
                .map(|c| (*c, f.body.locals[c.inner.0 as usize].ty))
                .collect(),
            _ => return false,
        };
        caps.into_iter().all(|(c, ty)| match c.mode {
            P::Copy | P::Borrow => true,
            P::BorrowMut => !self.late_local(c.outer),
            P::Owned => {
                c.share
                    || !self.late_local(c.outer)
                        && (self.cx.is_copy(ty) || self.keeps_moved(c.outer, ty))
            }
        })
    }
}

/// What a place is part of.
pub(super) enum Root {
    Local(hir::LocalId),
    /// A module-level `let`, which has a value wherever a function reads it.
    Global,
    Other,
}

/// The variable a place `e` (`x`, `x.f`, `x[i]`) is part of.
pub(super) fn root(e: &hir::Expr) -> Root {
    use hir::ExprKind as H;
    match &e.kind {
        H::Local(l, _) => Root::Local(*l),
        H::Global(_) => Root::Global,
        H::Field { base, .. }
        | H::Index { base, .. }
        | H::UnwrapSome(base, _)
        | H::UnwrapVariant { expr: base, .. }
        | H::Downcast(base) => root(base),
        _ => Root::Other,
    }
}

/// Does `blk` read or write a member (`a.b`, `a.m()`), or write an element (`a[k] = v`, whose
/// `set` trap's `false` on a proxy is a `TypeError`, #3917), outside nested functions too? In code
/// of the program's (`elements`), also: does it read an element (`a[k]` of a view, whose element
/// may not be of the view's type, #5314), or loop over a value's?
pub(crate) fn reads_member(blk: &ast::Block, elements: bool) -> bool {
    struct Reads(bool, bool);
    impl<'a> velt_syntax::visit::Visit<'a> for Reads {
        fn expr(&mut self, e: &'a ast::Expr) {
            match &e.kind {
                ast::ExprKind::Member { .. } => self.0 = true,
                ast::ExprKind::Index { .. } => self.0 |= self.1,
                ast::ExprKind::Assign { target, .. }
                    if matches!(target.kind, ast::ExprKind::Index { .. }) =>
                {
                    self.0 = true
                }
                _ => {}
            }
        }

        fn stmt(&mut self, s: &'a ast::Stmt) {
            self.0 |= self.1 && matches!(s.kind, ast::StmtKind::ForOf { .. });
        }
    }
    let mut r = Reads(false, elements);
    velt_syntax::visit::walk_expr(&wrap(blk), &mut r);
    r.0
}

/// How many shorthand properties of an object literal (`{ e }`) name `name`.
pub(super) fn shorthand_uses(props: &[ast::ObjectProp], name: &str) -> usize {
    props
        .iter()
        .filter(|p| matches!(p, ast::ObjectProp::Shorthand(i) if i.name == name))
        .count()
}

/// `blk` as an arrow's body, for the expression visitor.
pub(super) fn wrap(blk: &ast::Block) -> ast::Expr {
    ast::Expr {
        id: ast::NodeId(u32::MAX),
        kind: ast::ExprKind::Arrow {
            type_params: vec![],
            params: vec![],
            ret: None,
            throws: None,
            body: ast::ArrowBody::Block(blk.clone()),
            is_async: false,
        },
        span: blk.span,
    }
}
