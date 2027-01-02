//! Promises made by a `with` callback from the locked value (super module docs): a call or
//! `new` whose result holds a promise and whose arguments (the receiver included) may reach
//! the locked value (`super::regions`), in the callback or a closure it makes, and a call of a
//! function that makes such a promise from an argument reaching it and leaves it running
//! (`super::summary`). The promise runs after the lock is released, so it would use the value
//! without the lock. When the promise only reads what it is given from the value (a function
//! that does not modify those parameters: `save(v.name)`, `read(v)`), it gets a copy instead,
//! like a spawned call (an error when the copy would need to duplicate a resource without
//! `clone()`); otherwise it is an error. Calling a function value kept in the value is
//! allowed when no function of its type is a synchronous closure that captured objects and
//! makes a promise (`super::kept`), and so is calling an async closure that captured the
//! value: an async closure copies what it captured per call. `spawn` transfers what it is
//! given, so a spawned call is allowed too, and `Promise.all` and the other combinators only
//! wait for the promises they are given, each checked where it is made.

use rustc_hash::FxHashSet;

use velt_common::{Diagnostic, Span};

use super::dispatch::dispatched;
use super::gives::passed_fns;
use super::own_copies::Copies;
use super::regions::{Regions, GIVEN, IN, MOVED, OUT};
use super::stores::{stored_closures, unshared, wrap};
use super::summary::outer_mode;
use super::summary::Summaries;
use crate::body::places::{is_place, place_root};
use crate::ctx::Ctx;
use crate::hir::{
    Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, Stmt, TyId, TyKind, UseMode,
};
use crate::visit::{self, VisitMut};

/// A promise made from the locked value.
pub(super) enum Made {
    /// A promise-making expression and its type.
    Here(Span, TyId),
    /// A promise that would need a copy of an argument owning a resource without `clone()`.
    Resource(Span, TyId),
    /// A call of a function kept in the value, whose promise may use what it captured.
    Kept(Span),
    /// A call of a function that makes one and leaves it running.
    ByCall(Span, String),
}

impl Made {
    pub(super) fn span(&self) -> Span {
        match self {
            Made::Here(span, _)
            | Made::ByCall(span, _)
            | Made::Resource(span, _)
            | Made::Kept(span) => *span,
        }
    }
}

/// The promises body `f` (of `def`) makes from the locked value; with `copy`, the ones that
/// only read it are given copies instead.
pub(super) fn made_from_value(
    cx: &mut Ctx,
    r: &Regions,
    s: &Summaries,
    def: DefId,
    f: &mut FnDef,
    copies: &mut Copies,
    copy: bool,
) -> Vec<Made> {
    let mut p = Promises {
        cx,
        r,
        s,
        def,
        copy,
        copies,
        spawned: FxHashSet::default(),
        found: vec![],
    };
    visit::block(&mut f.body.block, &mut p);
    p.found
}

struct Promises<'a, 'r, 's, 'm, 'c, 'k> {
    cx: &'a mut Ctx<'m>,
    r: &'r Regions,
    s: &'s Summaries,
    def: DefId,
    copy: bool,
    copies: &'c mut Copies<'k>,
    /// Spans of the calls `spawn` takes.
    spawned: FxHashSet<Span>,
    found: Vec<Made>,
}

impl Promises<'_, '_, '_, '_, '_, '_> {
    fn reaches_value(&mut self, e: &Expr) -> bool {
        // A moved variable is released under the lock too (`super::moves`).
        self.r.mentions(self.cx, self.def, e) & (IN | MOVED) != 0
    }

    /// A call (or `new`) `e` of `callee` with `args`; may give some arguments copies.
    fn call(&mut self, e: &Expr, callee: &Callee, args: &mut [Expr]) {
        if self.spawned.contains(&e.span) {
            return;
        }
        // A closure resolved among the bodies makes its promises in its own body, checked
        // there (`super::values`).
        if let Callee::Indirect(c) = callee {
            if self.r.resolved.contains(&c.span) {
                // Its named functions are checked like direct calls of them.
                for g in self.r.named.get(&c.span).cloned().unwrap_or_default() {
                    self.call(e, &Callee::Def(g, vec![]), args);
                }
                return;
            }
        }
        if let Callee::Indirect(c) = callee {
            // A function kept in the value: its promise may use what it captured.
            if self.reaches_value(c)
                && super::kept::may_promise_captures(self.cx, c.ty, &self.r.promise_makers)
            {
                self.found.push(Made::Kept(e.span));
                return;
            }
            self.copies.runs(c);
        }
        if combinator(self.cx, callee) {
            // `Promise.all` and the like only wait for the promises they are given, each
            // checked where it is made.
            return;
        }
        self.passed_functions(args);
        if self.cx.holds_promise(e.ty) {
            let used: Vec<usize> = (0..args.len())
                .filter(|&i| self.reaches_value(&args[i]))
                .collect();
            if !used.is_empty() && !self.give_copies(callee, args, &used) {
                self.found.push(Made::Here(e.span, e.ty));
            }
            let given = (0..args.len()).filter(|i| !used.contains(i)).collect();
            self.copy_given(e.span, callee, args, given);
            return;
        }
        // (An async generator runs as a promise does, when it is asked for the next value.)
        if let Callee::Def(g, _) = callee {
            let info = self.cx.fn_info(*g);
            if info.is_async_gen {
                self.copy_given(e.span, callee, args, (0..args.len()).collect());
            }
        }
        // A call by name follows its callee's summary; a dispatched one, each method it may run.
        for &(g, a) in self.s.dispatch.hidden(e.span) {
            let promises = self.s.get(g).is_some_and(|s| s.promises & 1 != 0);
            if promises && a < args.len() && self.reaches_value(&args[a]) {
                let name = self.cx.fn_info(g).name.clone();
                self.found.push(Made::ByCall(e.span, name));
            } else if promises && a < args.len() {
                self.copy_given(e.span, callee, args, vec![a]);
            }
        }
        let targets: Vec<(DefId, usize)> = match callee {
            Callee::Def(g, _) => vec![(*g, 0)],
            _ if dispatched(callee) => self.s.dispatch.targets(e.span).to_vec(),
            _ => return,
        };
        for t in targets {
            let (g, promises) = (t.0, self.s.get(t.0).map_or(0, |s| s.promises));
            let used: Vec<usize> = (0..64)
                .filter(|p| promises & (1 << p) != 0)
                .filter_map(|p| self.s.dispatch.arg_of(t, p).filter(|&a| a < args.len()))
                .collect();
            let uses = used.iter().any(|&a| self.reaches_value(&args[a]));
            if uses {
                let name = match self.s.dispatch.shown(g, e.span) {
                    Some(m) => m.to_string(),
                    // std's own names say nothing to the program.
                    None if self.cx.scopes[self.cx.fn_info(g).module].is_std => String::new(),
                    None => self.cx.fn_info(g).name.clone(),
                };
                self.found.push(Made::ByCall(e.span, name));
            } else {
                self.copy_given(e.span, callee, args, used);
            }
        }
    }

    /// Of the arguments at `at` of a call that starts a promise with them, those that are in the locked value too,
    /// made in the callback, become copies (`super::own_copies`).
    fn copy_given(&mut self, span: Span, callee: &Callee, args: &mut [Expr], at: Vec<usize>) {
        if matches!(
            callee,
            Callee::Intrinsic(Intrinsic::Share | Intrinsic::Transfer)
        ) {
            return;
        }
        for i in at {
            if let (true, E::Closure(n)) = (self.copy, &unshared(&args[i]).kind) {
                self.copies.param(self.r, *n, span);
            }
            let b = self.r.mentions(self.cx, self.def, &args[i]);
            if !self.copy || b & GIVEN == 0 || b & (IN | MOVED) != 0 {
                continue;
            }
            if self.copies.runs(&args[i]) || self.cx.owns_uncopyable(args[i].ty) {
                continue;
            }
            // (A copy of a function that changes what it captured would be one of another task. One that isn't known
            // stays as it is.)
            let f = matches!(
                self.cx.ty.kind(args[i].ty),
                TyKind::FnPtr { .. } | TyKind::Closure(_)
            );
            if f && is_place(unshared(&args[i])) {
                self.copies.by_name(self.r, self.def, &args[i]);
                continue;
            }
            // (What a promise uses was copied where that was started.)
            if self.cx.holds_promise(args[i].ty) {
                continue;
            }
            let changes = self.changes(callee, i);
            self.copies
                .argument((self.r, self.def), &args[i], span, changes);
            copy_arg(self.cx, &mut args[i]);
        }
    }

    /// A closure written where it is stored outside the lock (`out.push(() => run(e));`) is called there: it captures
    /// copies, as one that a promise runs.
    fn goes_out(&mut self, e: &Expr) {
        let (into, values) = match &e.kind {
            E::Assign { place, value } => (&**place, std::slice::from_ref(&**value)),
            E::Call { args, .. } if args.len() > 1 => (&args[0], &args[1..]),
            _ => return,
        };
        let Some(root) = place_root(into) else {
            return;
        };
        if self.r.get(self.def, root) & (IN | MOVED | OUT) != OUT {
            return;
        }
        let mut closures = vec![];
        for v in values {
            stored_closures(unshared(v), &mut closures);
            let f = matches!(
                self.cx.ty.kind(v.ty),
                TyKind::FnPtr { .. } | TyKind::Closure(_)
            );
            if f && closures.is_empty() {
                self.copies.by_name(self.r, self.def, v);
            }
        }
        self.copies.run(closures);
    }

    /// May `callee` change its parameter `i`?
    fn changes(&self, callee: &Callee, i: usize) -> bool {
        let Callee::Def(g, _) = callee else {
            return false;
        };
        let changes = self.cx.fn_info(*g).modified_params;
        match &self.cx.defs[g.0 as usize] {
            Some(Def::Fn(f)) => {
                let through = (i.checked_sub(f.captures.len()))
                    .is_none_or(|k| k >= 64 || changes & (1 << k) != 0);
                let whole = |p: &crate::hir::Param| f.body.locals[p.local.0 as usize].mutable;
                f.params.get(i).is_none_or(|p| through || whole(p))
            }
            _ => false,
        }
    }

    /// A named function passed to a call as a value, or inside one (`all(v, [fire])`, `{ cb: fire }`,
    /// `k ? fire : quiet`), is given what the other arguments reach, as a closure passed there is
    /// (`super::stores`): one that makes a promise from an argument and leaves it running, passed
    /// beside the locked value (`twice(v, fire)`), makes it with the value.
    fn passed_functions(&mut self, args: &[Expr]) {
        for (i, a) in args.iter().enumerate() {
            for g in passed_fns(a) {
                if self.s.get(g).is_none_or(|s| s.promises == 0) {
                    continue;
                }
                let others = args.iter().enumerate().filter(|&(j, _)| j != i);
                if others.into_iter().any(|(_, o)| self.reaches_value(o)) {
                    let name = self.cx.fn_info(g).name.clone();
                    self.found.push(Made::ByCall(a.span, name));
                }
            }
        }
    }

    /// Pass copies of the arguments at `used` to a known function that only reads those
    /// parameters (it does not modify them); false when it may modify one.
    fn give_copies(&mut self, callee: &Callee, args: &mut [Expr], used: &[usize]) -> bool {
        let Callee::Def(g, _) = callee else {
            return false;
        };
        // What the body changes of a parameter: the parameter itself (`mutable`), or through a
        // part or what a method of it returns (`FnInfo::modified_params`).
        let known = matches!(self.cx.defs[g.0 as usize], Some(Def::Fn(_)));
        let modified = !known || used.iter().any(|&i| self.changes(callee, i));
        if modified {
            return false;
        }
        // A copy of a resource without `clone()` cannot be made.
        if let Some(&i) = used.iter().find(|&&i| self.cx.owns_uncopyable(args[i].ty)) {
            self.found.push(Made::Resource(args[i].span, args[i].ty));
            return true;
        }
        if self.copy {
            for &i in used {
                copy_arg(self.cx, &mut args[i]);
            }
        }
        true
    }
}

/// `Promise.all`, `Promise.race`, `Promise.any` or `Promise.allSettled`.
fn combinator(cx: &Ctx, callee: &Callee) -> bool {
    match callee {
        Callee::Intrinsic(
            Intrinsic::PromiseAll | Intrinsic::PromiseRace | Intrinsic::PromiseAny,
        ) => true,
        Callee::Def(g, _) => {
            let info = cx.fn_info(*g);
            cx.scopes[info.module].is_std
                && matches!(
                    info.name.rsplit("::").next(),
                    Some("promiseAllSettled" | "promiseAny")
                )
        }
        _ => false,
    }
}

/// The argument `e` becomes a copy for the promise: a transferred share of a borrowed place,
/// or the transferred value.
fn copy_arg(cx: &mut Ctx, e: &mut Expr) {
    if !cx.is_shared_value(e.ty) || cx.is_string_value(e.ty) {
        return;
    }
    if is_place(e) && outer_mode(e) != Some(UseMode::Move) {
        wrap(e, Intrinsic::Share);
    }
    wrap(e, Intrinsic::Transfer);
}

impl VisitMut for Promises<'_, '_, '_, '_, '_, '_> {
    fn stmt(&mut self, s: &mut Stmt) {
        if self.copy {
            self.copies.bound(self.r, self.def, s);
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        if self.copy {
            self.goes_out(e);
            self.copies.closure(self.cx, self.r, self.def, e);
        }
        match &e.kind {
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::Spawn),
                args,
            } => {
                // The promise (a `{ worker }` index after it is a plain value).
                self.spawned.extend(args.first().map(|a| a.span));
            }
            // Widens a promise made in its argument (found there).
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::PromiseWiden | Intrinsic::PromiseSame),
                ..
            } => {}
            E::Call { .. } | E::New { .. } => {
                let probe = Expr {
                    kind: E::Lit(crate::hir::Lit::Unit),
                    ty: e.ty,
                    span: e.span,
                };
                let (callee, mut args) = match &mut e.kind {
                    E::Call { callee, args } => (callee.clone(), std::mem::take(args)),
                    E::New { args, .. } => (
                        Callee::Intrinsic(Intrinsic::PromiseWiden),
                        std::mem::take(args),
                    ),
                    _ => return,
                };
                self.call(&probe, &callee, &mut args);
                // A `new` is also the call by name of its constructor (`Dispatch::as_ctor_call`),
                // a call that makes no promise of its own.
                if let (E::New { .. }, Some(unit)) = (&e.kind, self.s.dispatch.unit()) {
                    let probe = Expr { ty: unit, ..probe };
                    let (s, span) = (self.s, e.span);
                    let held = s.held(span, args.len());
                    let d = &s.dispatch;
                    d.with_ctor_call(span, &mut args, &held, |c, all| self.call(&probe, c, all));
                }
                if let E::Call { args: a, .. } | E::New { args: a, .. } = &mut e.kind {
                    *a = args;
                }
            }
            _ => {}
        }
    }
}

pub(super) fn promise_error(cx: &mut Ctx, m: Made) {
    let (msg, span) = match m {
        Made::Here(span, ty) => {
            let t = cx.display(ty);
            let msg = format!(
                "this `{t}` uses the locked value, and would run after `with` releases the lock"
            );
            (msg, span)
        }
        Made::Resource(span, ty) => {
            let (t, why) = (cx.display(ty), cx.uncopyable_why(ty));
            let part = cx.uncopyable_part(ty).unwrap_or(ty);
            let pn = cx.display(part);
            let msg = format!("the promise made here runs after `with` releases the lock, so it would need its own copy of this `{t}`, but {why}");
            let note = format!("give `{pn}` a `clone()` method that duplicates the resource, take what the promise needs out of the value (`m.with((v) => v.x)`) and start it after `with`, or keep the resource shared: `shared(new Mutex(…))`");
            cx.error(Diagnostic::error(msg, span).with_note(note));
            return;
        }
        Made::Kept(span) => {
            let msg = "this calls a function kept in the locked value, and the promise it makes may use what that function captured after `with` releases the lock";
            let note = "a function kept in a `Mutex`'s value that captured objects and makes a promise must be an async closure (each call gets its own copy of what it captured), or take what it needs as arguments; or take what you need out of the value and start the work after `with`";
            cx.error(Diagnostic::error(msg, span).with_note(note));
            return;
        }
        Made::ByCall(span, name) if name.is_empty() => (
            "this starts a promise with the locked value, which would run after `with` releases the lock".to_string(),
            span,
        ),
        Made::ByCall(span, name) => (
            format!("`{name}` starts a promise with the locked value, which would run after `with` releases the lock"),
            span,
        ),
    };
    cx.error(Diagnostic::error(msg, span).with_note(super::AWAIT_OUTSIDE));
}
