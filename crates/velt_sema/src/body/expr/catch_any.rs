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
//! - it checks without a diagnostic and throws the same (a `throw e` would make the function
//!   throw a `TypeError`; `throw new Error(…)` throws what it threw before; the members of a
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
//!   declares no `let` without a value or `using` one it moves, has no loop, `break` or
//!   `continue`, and returns no value made from its own variables while the function's result
//!   type is inferred; and
//! - the path through it reaches the code after the `try` with the facts the path through the
//!   `try` body brings: the `try` body leaves everything as it was ([`plain_try`]: it assigns
//!   no variable declared outside it without a value, moves none, makes no closure that moves
//!   one or changes one without a value, establishes no narrowing, throws nothing), or the
//!   `catch` never reaches its end (`return`, `throw`). A throw or `return` out of it leaves
//!   with the state its start has, which the moves check already passes on to the enclosing
//!   `catch` and `finally` blocks for every `catch` (`moves::tries`). A variable with a value
//!   keeps one on every path (#4446), and its type is the join of its narrowings at every point
//!   of the `try` body, which the body leaves (`catch_kept`; #4457, #4474).
//!   A `return`, `break` or `continue` in the `try` body (also every case of a `switch`) leaves
//!   on a path the `catch`'s doesn't meet; what it narrows on the paths that go on is that
//!   narrowing (`if (x === null) return`).
//!
//! Anything else keeps `never`, and the call stops the program as before.
//!
//! A write to a frozen value (#2623, #3513) raises Node's `TypeError` the same way (owner
//! decision q105): its error hook's call (`hook_calls::Call::emit_fault`) adds nothing to the
//! typed throw sets, velt_vir throws it to the innermost `catch` of the same function that takes
//! a `TypeError` and ends the process with Node's `Uncaught TypeError: …` report (exit code 1)
//! anywhere else, a caller's `catch` included, and a `try` around one is typed by the rules
//! above. For [`plain_try`], the guard of such a write leaves the facts as they were: the hook's
//! `never` call, and the store into a field or an element after it (the variable holding the
//! object is not assigned). Catching it in a caller, as Node does, is #3955's.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::locals::NarrowState;
use crate::body::{FnCx, LocalKind};
use crate::defs::ThrowSrc;
use crate::hir::{self, TyId, UseMode};
use crate::visit::VisitMut;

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
    /// What the body throws.
    throws: Vec<ThrowSrc>,
    narrow: NarrowState,
    diverges: bool,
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
    /// lowering throws there ([`plain_try`]): `ToString`'s of a value put in an array, an object or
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

    /// A member of a dynamic value is read or written here (`i`): of `null` or `undefined`, it is
    /// a `TypeError`, which a `catch` of this function takes (#5594).
    pub(crate) fn note_nullish_fault(&mut self, i: hir::Intrinsic) {
        use hir::Intrinsic as I;
        if matches!(i, I::AnyGet | I::AnyIndex | I::AnySet | I::AnySetIndex) {
            self.note_cast_fault();
        }
    }

    /// The errors of a write to a frozen value (std/lang/hooks/frozen.velt) the program has.
    pub(crate) fn frozen_fault_defs(&self) -> Vec<hir::DefId> {
        [
            velt_common::std_hook!(frozen_write_error),
            velt_common::std_hook!(frozen_define_error),
            velt_common::std_hook!(frozen_add_error),
            velt_common::std_hook!(frozen_define_add_error),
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
            Some(_) => return ety,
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
        if name.is_none_or(|n| !used(blk, n)) {
            return te;
        }
        let key = (blk.span, self.named_local_types(&wrap(blk)));
        let fits = match self.catch_choices.get(&key) {
            Some(&fits) => fits,
            None => {
                let fits = match typed {
                    true => self.checks_the_same(srcs, pat, blk, (ety, te), span),
                    false => self.takes_type_error(srcs, pat, blk, te, calls_any, span),
                };
                self.catch_choices.insert(key, fits);
                fits
            }
        };
        if fits {
            te
        } else {
            ety
        }
    }

    /// The type of a `catch` whose `try` throws `ety` (not `never`) and calls through `any` or
    /// makes a runtime fault (`widens`; a member read alone doesn't): `ety | TypeError` when `ety` doesn't hold a `TypeError` and the
    /// body checks the same with either type (it throws the same and leaves the same narrowing,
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
        let fits = match self.catch_choices.get(&key) {
            Some(&fits) => fits,
            None => {
                let w = self.handler_trial(srcs, pat, blk, wide, span);
                let fits = w.fits && {
                    let n = self.handler_trial(srcs, pat, blk, ety, span);
                    self.same_throws(&w.throws, &n.throws) && w.narrow == n.narrow
                };
                self.catch_choices.insert(key, fits);
                fits
            }
        };
        if fits {
            wide
        } else {
            ety
        }
    }

    /// Does the `catch` body `blk` check the same with a `TypeError` variable (`te`) as with a
    /// `never` one (module docs)?
    fn takes_type_error(
        &mut self,
        srcs: &[ThrowSrc],
        pat: Option<&ast::Pattern>,
        blk: &ast::Block,
        te: TyId,
        calls_any: AnyTry,
        span: Span,
    ) -> bool {
        let t = self.handler_trial(srcs, pat, blk, te, span);
        if !t.fits || !(calls_any == AnyTry::Plain || t.diverges) {
            return false;
        }
        let never = self.cx.ty.never;
        let n = self.handler_trial(srcs, pat, blk, never, span);
        // A `try` body that ends every path no longer ends the statement when the `catch` goes
        // on: the code after it is reached, as TypeScript reaches it (a function whose end that
        // makes reachable without a `return` is refused, as tsc refuses it, TS2366).
        self.same_throws(&t.throws, &n.throws) && t.narrow == n.narrow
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
        let t = self.handler_trial(srcs, pat, blk, te, span);
        if !t.clean {
            return false;
        }
        let mut n = self.handler_trial(srcs, pat, blk, ety, span);
        n.throws.retain(|s| !self.quiet_std_call(s));
        self.same_throws(&t.throws, &n.throws) && t.narrow == n.narrow && t.diverges == n.diverges
    }

    /// The `catch` body `blk` checked with its variable of type `ety`, rolled back.
    fn handler_trial(
        &mut self,
        srcs: &[ThrowSrc],
        pat: Option<&ast::Pattern>,
        blk: &ast::Block,
        ety: TyId,
        span: Span,
    ) -> Trial {
        let mark = crate::body::recheck::Mark::here(self.cx);
        let frames = self.trial_frames();
        let diags = self.cx.diags.len();
        let temps = self.call_temps.len();
        let first = self.f.locals.len();
        let thrown = self.thrown().len();
        let (_, body) = self.handler(srcs.to_vec(), pat, blk, ety, span);
        let inferred = self.f.ret.is_none();
        let fits = fits_handler(
            &body,
            first,
            &self.f.kinds,
            &self.f.unset_lets,
            self.this_set(),
            inferred,
            |t| self.cx.holds_promise(t),
        );
        let clean = !mark.own_failed(self.cx);
        let t = Trial {
            fits: clean && fits,
            clean,
            throws: self.thrown()[thrown..].to_vec(),
            narrow: self.narrow_state(),
            diverges: crate::flow::block_diverges(&body, &self.cx.ty),
        };
        mark.rollback(self.cx);
        self.cx.diags.truncate(diags);
        self.call_temps.truncate(temps);
        self.restore_trial_frames(frames);
        t
    }

    /// Does a `catch` body that throws `te` with a `TypeError` variable throw what it throws
    /// with a `never` one (`nv`)? A `TypeError`'s members are calls of the standard library's
    /// that throw nothing.
    fn same_throws(&mut self, te: &[ThrowSrc], nv: &[ThrowSrc]) -> bool {
        let mut rest: Vec<String> = nv.iter().map(|s| format!("{s:?}")).collect();
        for s in te {
            let k = format!("{s:?}");
            if let Some(i) = rest.iter().position(|r| *r == k) {
                rest.swap_remove(i);
                continue;
            }
            let quiet = self.quiet_std_call(s);
            // A typed proxy's field read reached after the variable's use: its error is never
            // a compile error (`FnCx::proxy_field_src`).
            let proxy_field = matches!(s, ThrowSrc::Call(_, a, at)
                if a.is_empty() && self.proxy_field_spans.contains(at));
            if !quiet && !proxy_field {
                return false;
            }
        }
        rest.is_empty()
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

    /// Are all of `this`'s fields assigned wherever the body reads it: a method's (not a
    /// constructor's, which assigns them)?
    fn this_set(&self) -> bool {
        matches!(
            self.f.kind,
            crate::defs::FnKind::Method | crate::defs::FnKind::IfaceDefault
        )
    }

    /// Where a throw here is recorded (`FnCx::throw_src`).
    fn thrown(&self) -> &[ThrowSrc] {
        match self.f.tries.last() {
            Some(t) => t,
            None => &self.f.uncaught,
        }
    }
}

/// May a local of kind `kind` have no value on some path ([`FnCx::late_local`])? `unset`: it is a
/// `let` that may not be assigned yet; `this_set`: `this`'s fields are all assigned.
fn late(kind: Option<&LocalKind>, unset: bool, this_set: bool) -> bool {
    let set = match kind {
        Some(LocalKind::Let | LocalKind::Const | LocalKind::Param)
        | Some(LocalKind::Bind | LocalKind::Elem) => true,
        Some(LocalKind::This) => this_set,
        _ => false,
    };
    !set || unset
}

/// Is the `catch` body `b` (checked with a `TypeError` variable, the first of its locals
/// `first`) one whose every run after its variable's use is checked against what it was before
/// (module docs)? `kinds` are the function's local kinds, `unset` its `let`s that may have no value
/// yet, `this_set`: `this`'s fields are all assigned ([`late`]); `inferred`: its
/// result type is inferred from its `return`s.
fn fits_handler(
    b: &hir::Block,
    first: usize,
    kinds: &[LocalKind],
    unset: &rustc_hash::FxHashSet<hir::LocalId>,
    this_set: bool,
    inferred: bool,
    mut promise: impl FnMut(TyId) -> bool,
) -> bool {
    use hir::ExprKind as H;
    use hir::StmtKind as S;
    struct Fits<'k, C> {
        first: usize,
        kinds: &'k [LocalKind],
        unset: &'k rustc_hash::FxHashSet<hir::LocalId>,
        this_set: bool,
        inferred: bool,
        promise: C,
        /// The next local occurrence is an allowed read of an outer one.
        read: bool,
        ok: bool,
    }
    impl<C: FnMut(TyId) -> bool> Fits<'_, C> {
        fn own(&self, l: hir::LocalId) -> bool {
            l.0 as usize >= self.first
        }
        /// Does `e` mention one of the handler's own locals?
        fn mentions_own(&self, e: &hir::Expr) -> bool {
            struct Own(usize, bool);
            impl VisitMut for Own {
                fn local(&mut self, l: &mut hir::LocalId) {
                    self.1 |= l.0 as usize >= self.0;
                }
            }
            let mut o = Own(self.first, false);
            crate::visit::expr(&mut e.clone(), &mut o);
            o.1
        }
    }
    impl<C: FnMut(TyId) -> bool> VisitMut for Fits<'_, C> {
        fn stmt(&mut self, s: &mut hir::Stmt) {
            match &s.kind {
                S::Let { init: None, .. }
                | S::While { .. }
                | S::ForOf { .. }
                | S::Break(_)
                | S::Continue(_) => self.ok = false,
                S::Return(Some(v)) if self.inferred && self.mentions_own(v) => self.ok = false,
                _ => {}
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
        inferred,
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
            P::Owned => c.share || (self.cx.is_copy(ty) && !self.late_local(c.outer)),
        })
    }
}

/// What a place is part of.
enum Root {
    Local(hir::LocalId),
    /// A module-level `let`, which has a value wherever a function reads it.
    Global,
    Other,
}

/// The variable a place `e` (`x`, `x.f`, `x[i]`) is part of.
fn root(e: &hir::Expr) -> Root {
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

/// Does the `try` body `b` (whose locals from `outer` on are its own) leave every fact the code
/// after the `try` is checked against as it was before it: no assignment to a variable declared
/// outside it without a value (`late`), no move of one, no closure that moves or assigns one
/// (the closures it returns, `None` otherwise, are for [`FnCx::keeps_outer`]), and no `throw` or
/// expression of type `never` but a block, `if` or `match` whose paths end in a `return`,
/// `break` or `continue`? Those leave on a path that the `catch`'s doesn't meet, and what the
/// paths that reach the `try`'s end narrow differently is the narrowing `try_stmt` compares.
///
/// `faults`: the frozen writes' errors (`hook_calls::Call::emit_fault`), when they are what made
/// the `try` one whose `catch` may take a `TypeError` (no call through `any` in it): the error of
/// a write that fails is raised before the store, after its value is in a temporary, so neither
/// the store into a field or element of an outer variable nor the error's call (of type `never`)
/// changes what the code after the `try` is checked against.
///
/// `moves`: the `try` calls `JSON.stringify`, whose argument may move a variable (converted to the
/// type written, its last use). The moves check then sees the `catch` as one that is reached.
pub(crate) fn plain_try(
    b: &hir::Block,
    outer: usize,
    never: TyId,
    faults: Option<&[hir::DefId]>,
    moves: bool,
    late: &dyn Fn(hir::LocalId) -> bool,
) -> Option<Vec<hir::DefId>> {
    struct Plain<'f> {
        outer: usize,
        never: TyId,
        ok: bool,
        faults: Option<&'f [hir::DefId]>,
        moves: bool,
        late: &'f dyn Fn(hir::LocalId) -> bool,
        closures: Vec<hir::DefId>,
    }
    impl VisitMut for Plain<'_> {
        fn expr(&mut self, e: &mut hir::Expr) {
            use hir::ExprKind as H;
            let outer = |l: hir::LocalId| (l.0 as usize) < self.outer;
            let fault = |e: &hir::Expr| self.faults.is_some_and(|f| fault_call(e, f));
            // A block, `if` or `match` is `never` when its paths end, in what it holds: a
            // `return`, `break` or `continue` (statements, leaving on paths the `catch`'s doesn't
            // meet) or an expression of type `never` this visit meets too.
            let holds = matches!(e.kind, H::Block(_) | H::If { .. } | H::Match { .. });
            if e.ty == self.never && !fault(e) && !holds {
                self.ok = false;
            }
            match &e.kind {
                H::Assign { place, .. } | H::CompoundAssign { place, .. } => {
                    // A field or element of an outer variable, written after a frozen test.
                    let projected = self.faults.is_some() && !matches!(place.kind, H::Local(..));
                    // An outer variable that has a value (not a `let x;`) has one on every path
                    // into the `catch`, assigned or not; the narrowing an assignment brings is
                    // the `try`'s narrowing, which must be what it was before (`try_stmt`).
                    let assigned = match root(place) {
                        Root::Local(l) => outer(l) && (self.late)(l),
                        Root::Global => false,
                        Root::Other => true,
                    };
                    if assigned && !projected {
                        self.ok = false;
                    }
                }
                H::Local(l, UseMode::Move) if outer(*l) && !self.moves => self.ok = false,
                H::Closure(d) => self.closures.push(*d),
                H::Throw(_) => self.ok = false,
                _ => {}
            }
        }
    }
    let mut v = Plain {
        outer,
        never,
        ok: true,
        faults,
        moves,
        late,
        closures: vec![],
    };
    crate::visit::block(&mut b.clone(), &mut v);
    v.ok.then_some(v.closures)
}

/// Is `e` a call of a frozen write's error hook (`faults`), or a block (the guard's `let`s of
/// its operands) that ends in one?
fn fault_call(e: &hir::Expr, faults: &[hir::DefId]) -> bool {
    use hir::ExprKind as H;
    match &e.kind {
        H::Call {
            callee: hir::Callee::Def(d, _),
            ..
        } => faults.contains(d),
        H::Block(b) => match (&b.value, b.stmts.last()) {
            (Some(v), _) => fault_call(v, faults),
            (
                None,
                Some(hir::Stmt {
                    kind: hir::StmtKind::Expr(v),
                    ..
                }),
            ) => fault_call(v, faults),
            _ => false,
        },
        _ => false,
    }
}

/// Does the name `name` occur in `blk` (nested functions included)?
fn used(blk: &ast::Block, name: &str) -> bool {
    struct Uses<'n>(&'n str, bool);
    impl<'a> velt_syntax::visit::Visit<'a> for Uses<'_> {
        fn expr(&mut self, e: &'a ast::Expr) {
            match &e.kind {
                ast::ExprKind::Ident(i) if i.name == self.0 => self.1 = true,
                // `{ e }`: the visitor skips shorthand properties.
                ast::ExprKind::Object(props) | ast::ExprKind::StructLit { props, .. }
                    if shorthand_uses(props, self.0) > 0 =>
                {
                    self.1 = true
                }
                _ => {}
            }
        }
    }
    let mut u = Uses(name, false);
    velt_syntax::visit::walk_expr(&wrap(blk), &mut u);
    u.1
}

/// Does `blk` read or write a member (`a.b`, `a.m()`), or write an element (`a[k] = v`, whose
/// `set` trap's `false` on a proxy is a `TypeError`, #3917), outside nested functions too?
pub(crate) fn reads_member(blk: &ast::Block) -> bool {
    struct Reads(bool);
    impl<'a> velt_syntax::visit::Visit<'a> for Reads {
        fn expr(&mut self, e: &'a ast::Expr) {
            match &e.kind {
                ast::ExprKind::Member { .. } => self.0 = true,
                ast::ExprKind::Assign { target, .. }
                    if matches!(target.kind, ast::ExprKind::Index { .. }) =>
                {
                    self.0 = true
                }
                _ => {}
            }
        }
    }
    let mut r = Reads(false);
    velt_syntax::visit::walk_expr(&wrap(blk), &mut r);
    r.0
}

/// How many shorthand properties of an object literal (`{ e }`) name `name`.
fn shorthand_uses(props: &[ast::ObjectProp], name: &str) -> usize {
    props
        .iter()
        .filter(|p| matches!(p, ast::ObjectProp::Shorthand(i) if i.name == name))
        .count()
}

/// `blk` as an arrow's body, for the expression visitor.
fn wrap(blk: &ast::Block) -> ast::Expr {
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
