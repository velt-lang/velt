//! Which calls of a body have run to their end when the body goes on (E2, `super::worker_late`):
//! an async function returns at its first `await`, so what it does after that is done by then
//! only when something awaits its promise.
//!
//! **The rule.** Async work started before the install is done by it only when an `await` that
//! runs on every path from the call to the install waits for its promise; a call this module
//! can't show to be awaited so counts as going on after the install. A shape not listed below
//! is therefore an error (when that work changes what the installed code reads), never a missed
//! change.
//!
//! A call's promise is awaited when an `await` is given
//! - the call itself (`x = await load()`), also as a choice (`await (c ? a() : b())`);
//! - a promise made of it that settles only after it: `Promise.all`, `Promise.allSettled`,
//!   `then`, `catch`, `finally` (`Promise.race` and `Promise.any` settle before the others do,
//!   and a function of the program given a promise need not await it);
//! - a local that holds it, or an array it was pushed to, in a later statement of the local's
//!   block that always runs (`const p = a(); const q = b(); await Promise.all([p, q]);`).
//!
//! Not known, so taken as not awaited: a promise kept in an object, spread into another array,
//! awaited in a branch (`if (p) { await p; }`) or by a function of the program that is given it
//! or the closure that starts it, and one settled by a timer (`new Promise((r) => …)`).
//!
//! A promise a body returns (`return load();`) is awaited when the body's own call is.
//!
//! An error that is caught leaves the promises it skipped the `await` of going: where one may be
//! (`Caught`: in a `try` with a `catch`, or in what `catch` or `Promise.allSettled` is given, and
//! in the functions called there that throw), a promise kept in a local doesn't count as
//! awaited, nor do those given to a `Promise.all` that may reject.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, Stmt, StmtKind as S, TyId,
};
use crate::ownership::local_closures::walk::{self, Visit};

/// What becomes of a call's promise (module docs); nothing known: no entry.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Held {
    /// The body awaits it.
    Awaited,
    /// The body returns it: awaited when the body's own call is.
    Returned,
}

/// The calls of a body whose promise is awaited or returned, by where they are, and where an
/// error may be caught.
pub(super) struct HeldCalls {
    held: FxHashMap<Span, Held>,
    caught: Caught,
}

impl HeldCalls {
    pub(super) fn how(&self, call: Span) -> Option<Held> {
        self.held.get(&call).copied()
    }

    /// May an error of the call at `call`, whose result is a `ty`, be caught before the install?
    pub(super) fn caught(&self, cx: &Ctx, call: Span, ty: TyId) -> bool {
        cx.ty.promise_error(ty) != Some(cx.ty.never)
            && (self.caught.all || self.caught.holds(call, true))
    }
}

/// [`HeldCalls`] of body `f`. Only the statements before `end` count (where the body's part
/// before the install stops). `caught`: an error `f` throws may be caught before the install.
pub(super) fn held_calls(cx: &Ctx, f: &FnDef, end: Option<u32>, caught: bool) -> HeldCalls {
    // What an async function rejects with is in the type of its call (`HeldCalls::caught`).
    let throws = f.is_async || f.throws.is_some_and(|t| t != cx.ty.never);
    let mut within = CaughtIn {
        cx,
        out: Caught {
            all: caught && throws,
            tries: vec![],
            given: vec![],
        },
    };
    walk::block(&f.body.block, &mut within);
    let mut assigned = Assigned(FxHashSet::default());
    walk::block(&f.body.block, &mut assigned);
    let mut v = Bodies {
        cx,
        assigned: assigned.0,
        end: end.unwrap_or(u32::MAX),
        held: FxHashMap::default(),
        caught: within.out,
    };
    v.block(&f.body.block, true);
    walk::block(&f.body.block, &mut v);
    HeldCalls {
        held: v.held,
        caught: v.caught,
    }
}

/// Where in a body an error may be caught, so that the body goes on without the rest of what
/// threw it.
struct Caught {
    /// Everywhere: a caller catches what the body throws.
    all: bool,
    /// The statements of the `try` blocks that have a `catch`.
    tries: Vec<Span>,
    /// The promises given to `catch`, `then` with two callbacks and `Promise.allSettled`.
    given: Vec<Span>,
}

impl Caught {
    fn holds(&self, at: Span, given: bool) -> bool {
        let within = |s: &Span| s.file == at.file && s.lo <= at.lo && at.hi <= s.hi;
        self.tries.iter().any(within) || (given && self.given.iter().any(within))
    }
}

struct CaughtIn<'a, 'm> {
    cx: &'a Ctx<'m>,
    out: Caught,
}

impl Visit for CaughtIn<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        if let S::Try {
            body,
            catch: Some(_),
            ..
        } = &s.kind
        {
            self.out.tries.extend(body.stmts.iter().map(|s| s.span));
            self.out.tries.extend(body.value.iter().map(|e| e.span));
        }
    }

    fn expr(&mut self, e: &Expr) {
        if let E::Call { callee, args } = &e.kind {
            let name = settling(self.cx, callee).unwrap_or("");
            if name.contains("Catch") || name.contains("Settled") || name.contains("Else") {
                self.out.given.extend(args.first().map(|a| a.span));
            }
        }
    }
}

/// Is `callee` a std function whose promise settles only after the promises it is given
/// (`p.then(f)` is `promiseThen(p, f)`, std/prelude/promise.velt)?
pub(super) fn settles_after(cx: &Ctx, callee: &Callee) -> bool {
    // `PromiseSame` and `PromiseWiden`: a promise converted to another type, the same in JS.
    let intrinsic = matches!(
        callee,
        Callee::Intrinsic(Intrinsic::PromiseAll | Intrinsic::PromiseSame | Intrinsic::PromiseWiden)
    );
    intrinsic || settling(cx, callee).is_some()
}

/// The name of the std function `callee` is, when it is one of [`settles_after`]'s.
fn settling<'a>(cx: &'a Ctx, callee: &Callee) -> Option<&'a str> {
    match callee {
        Callee::Def(d, _) => cx.try_fn(*d).and_then(|i| {
            let name = i.name.rsplit("::").next().unwrap_or(&i.name);
            let settles = cx.modules[i.module].is_std
                && [
                    "promiseAllSettled",
                    "promiseThen",
                    "promiseCatch",
                    "promiseVoidCatch",
                    "promiseFinally",
                    "promiseConvert",
                ]
                .iter()
                .any(|p| name.starts_with(p));
            settles.then_some(name)
        }),
        _ => None,
    }
}

struct Bodies<'a, 'm> {
    cx: &'a Ctx<'m>,
    /// The locals given another value after their `let`.
    assigned: FxHashSet<LocalId>,
    end: u32,
    held: FxHashMap<Span, Held>,
    caught: Caught,
}

/// The locals a later statement of the block awaits or returns.
type Live = FxHashMap<LocalId, Held>;

impl Visit for Bodies<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            S::If { then, els, .. } => {
                self.block(then, false);
                if let Some(b) = els {
                    self.block(b, false);
                }
            }
            S::While { body, .. } | S::ForOf { body, .. } => self.block(body, false),
            S::Try {
                body,
                catch,
                finally,
            } => {
                self.block(body, false);
                if let Some((_, b)) = catch {
                    self.block(b, false);
                }
                if let Some(b) = finally {
                    self.block(b, false);
                }
            }
            S::Block(b) => self.block(b, false),
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        if let E::Block(b) = &e.kind {
            self.block(b, false);
        }
    }
}

impl Bodies<'_, '_> {
    /// The statements of one block, last first, so that a local's later `await` is known at its
    /// `const`. `tail`: the block's value is what the body returns.
    fn block(&mut self, b: &Block, tail: bool) {
        let mut live = Live::default();
        if let Some(e) = &b.value {
            if e.span.lo < self.end {
                self.awaits(e, true, &mut live);
                if tail {
                    self.mark(e, Held::Returned, true, &mut live);
                }
            }
        }
        for s in b.stmts.iter().rev() {
            if s.span.lo >= self.end {
                continue;
            }
            // A statement that may leave the block: the later ones need not run.
            let mut exits = Exits {
                looped: matches!(s.kind, S::While { .. } | S::ForOf { .. }),
                found: false,
            };
            walk::stmt(s, &mut exits);
            if exits.found {
                live.clear();
            }
            match &s.kind {
                S::Return(Some(e)) => {
                    self.awaits(e, true, &mut live);
                    self.mark(e, Held::Returned, true, &mut live);
                }
                S::Let { local, init } => {
                    if let Some(e) = init {
                        self.awaits(e, true, &mut live);
                        let how = live.get(local).copied();
                        if let (Some(how), false) = (how, self.assigned(*local)) {
                            self.mark(e, how, true, &mut live);
                        }
                    }
                }
                S::Expr(e) | S::LetPat { init: e, .. } => self.awaits(e, true, &mut live),
                // The other statements' blocks are looked at on their own; what they await
                // may not run.
                _ => {
                    let mut found = Found::default();
                    walk::stmt(s, &mut found);
                    for x in found.awaited {
                        self.mark(&x, Held::Awaited, false, &mut live);
                    }
                }
            }
            // What the statement pushes to an array a later one awaits.
            let mut pushes = Pushes(vec![]);
            walk::stmt(s, &mut pushes);
            for (l, args) in pushes.0 {
                if let (Some(&how), false) = (live.get(&l), self.assigned(l)) {
                    for a in &args {
                        self.mark(a, how, false, &mut live);
                    }
                }
            }
        }
    }

    fn assigned(&self, l: LocalId) -> bool {
        self.assigned.contains(&l)
    }

    /// The `await`s of `e`. `sure`: `e` runs whenever its statement does.
    fn awaits(&mut self, e: &Expr, sure: bool, live: &mut Live) {
        match &e.kind {
            E::Await(x) => {
                self.mark(x, Held::Awaited, sure, live);
                self.awaits(x, sure, live);
            }
            E::If { cond, then, els } => {
                self.awaits(cond, sure, live);
                self.awaits(then, false, live);
                self.awaits(els, false, live);
            }
            E::Logical { lhs, rhs, .. } => {
                self.awaits(lhs, sure, live);
                self.awaits(rhs, false, live);
            }
            E::Match { scrutinee, arms } => {
                self.awaits(scrutinee, sure, live);
                for a in arms {
                    if let Some(g) = &a.guard {
                        self.awaits(g, false, live);
                    }
                    self.awaits(&a.body, false, live);
                }
            }
            // Its statements are a block of their own (`Visit::expr`).
            E::Block(b) => {
                let mut found = Found::default();
                walk::block(b, &mut found);
                for x in found.awaited {
                    self.mark(&x, Held::Awaited, false, live);
                }
            }
            _ => walk::children(e, &mut |x| self.awaits(x, sure, live)),
        }
    }

    /// `e`'s promise (or each promise of the array `e`) is `how`. `sure`: always, when the
    /// statement runs; a local's calls count only then.
    fn mark(&mut self, e: &Expr, how: Held, sure: bool, live: &mut Live) {
        match &e.kind {
            E::Local(l, _) if sure && !self.caught.all && !self.caught.holds(e.span, false) => {
                live.entry(*l)
                    .and_modify(|h| {
                        if how == Held::Awaited {
                            *h = how;
                        }
                    })
                    .or_insert(how);
            }
            E::Call { callee, args } => {
                self.held
                    .entry(e.span)
                    .and_modify(|h| {
                        if how == Held::Awaited {
                            *h = how;
                        }
                    })
                    .or_insert(how);
                // A `Promise.all` that rejects settles before the other promises do.
                let rejects = matches!(callee, Callee::Intrinsic(Intrinsic::PromiseAll))
                    && (self.cx.ty.promise_error(e.ty)).is_none_or(|x| x != self.cx.ty.never)
                    && (self.caught.all || self.caught.holds(e.span, true));
                if settles_after(self.cx, callee) && !rejects {
                    for a in args {
                        self.mark(a, how, sure, live);
                    }
                }
            }
            E::ArrayLit(xs) | E::Tuple(xs) | E::Variant { args: xs, .. } => {
                for x in xs {
                    self.mark(x, how, sure, live);
                }
            }
            E::Cast(x)
            | E::Upcast(x)
            | E::Downcast(x)
            | E::WrapSome(x)
            | E::UnwrapSome(x, _)
            | E::UnwrapVariant { expr: x, .. }
            | E::ToDyn { expr: x, .. } => self.mark(x, how, sure, live),
            E::If { then, els, .. } => {
                self.mark(then, how, false, live);
                self.mark(els, how, false, live);
            }
            E::Logical { lhs, rhs, .. } => {
                self.mark(lhs, how, sure, live);
                self.mark(rhs, how, false, live);
            }
            E::Match { arms, .. } => {
                for a in arms {
                    self.mark(&a.body, how, false, live);
                }
            }
            E::Block(b) => {
                // The temporaries it binds what it gives to (`Promise.all` of promises of
                // different types).
                if let Some(x) = &b.value {
                    self.mark(x, how, sure, live);
                }
                for s in b.stmts.iter().rev() {
                    if let S::Let {
                        local,
                        init: Some(x),
                    } = &s.kind
                    {
                        if let (Some(&how), false) = (live.get(local), self.assigned(*local)) {
                            self.mark(x, how, sure, live);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// The locals a body assigns.
struct Assigned(FxHashSet<LocalId>);

impl Visit for Assigned {
    fn expr(&mut self, e: &Expr) {
        if let E::Assign { place, .. } | E::CompoundAssign { place, .. } = &e.kind {
            if let E::Local(l, _) = place.kind {
                self.0.insert(l);
            }
        }
    }
}

/// Does a statement hold a `return`, a `throw`, or a `break` or `continue` out of it?
struct Exits {
    /// The statement is a loop: a `break` or `continue` with no label stays in it.
    looped: bool,
    found: bool,
}

impl Visit for Exits {
    fn stmt(&mut self, s: &Stmt) {
        self.found |= match &s.kind {
            S::Return(_) => true,
            S::Break(label) | S::Continue(label) => label.is_some() || !self.looped,
            _ => false,
        };
    }

    fn expr(&mut self, e: &Expr) {
        self.found |= matches!(e.kind, E::Throw(_));
    }
}

/// The operands of the `await`s of a statement.
#[derive(Default)]
struct Found {
    awaited: Vec<Expr>,
}

impl Visit for Found {
    fn expr(&mut self, e: &Expr) {
        if let E::Await(x) = &e.kind {
            self.awaited.push((**x).clone());
        }
    }
}

/// The values pushed to a local array (`ps.push(load(x))`).
struct Pushes(Vec<(LocalId, Vec<Expr>)>);

impl Visit for Pushes {
    fn expr(&mut self, e: &Expr) {
        if let E::Call {
            callee: Callee::Intrinsic(Intrinsic::ArrayPush),
            args,
        } = &e.kind
        {
            if let Some(E::Local(l, _)) = args.first().map(|a| &a.kind) {
                self.0.push((*l, args[1..].to_vec()));
            }
        }
    }
}

/// The functions given to a call that runs them before its result settles, by the call.
pub(super) fn callbacks(args: &[Expr]) -> impl Iterator<Item = DefId> + '_ {
    args.iter().filter_map(|a| match a.kind {
        E::Closure(k) | E::FnRef(k, _) => Some(k),
        _ => None,
    })
}
