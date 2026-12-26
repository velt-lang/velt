//! Which calls of a body have run to their end when the body goes on (E2, `super::worker_late`):
//! an async function returns at its first `await`, so what it does after that is done by then
//! only when something awaits its promise.
//!
//! **The rule.** Async work started before the install is done by it only when an `await` that
//! runs on every path from the call to the install waits for its promise. This module lists the
//! shapes shown to do so; a call in any other shape counts as going on after the install, which
//! is an error when its work changes what the installed code reads.
//!
//! A call's promise is awaited when an `await` is given
//! - the call itself (`x = await load()`), also as a choice (`await (c ? a() : b())`);
//! - `then`, `catch` or `finally` of it, or `Promise.all` or `Promise.allSettled` of an array or
//!   tuple written there that holds it (`Promise.race` and `Promise.any` settle before the
//!   others do, and a function of the program given a promise need not await it);
//! - a local that holds it, in a later statement of the local's block that always runs, when
//!   nothing assigns the local again and no closure captures it;
//! - `Promise.all` or `Promise.allSettled` of a local array it was written in or pushed to, in
//!   such a statement, when the body does nothing with the array before that but `push`
//!   (`ps.pop()`, `ps[0] = …`, `const qs = ps` and `clear(ps)` may each take the promise out).
//!
//! What is awaited has a [`Mode`]: a promise, or each promise of an array. `await xs.map(load)`
//! waits for no call `map` made, and `await xs.reduce(…)` for the last one at most.
//!
//! A promise a body returns (`return load();`) is awaited when the body's own call is.
//!
//! An error that is caught leaves the promises it skipped the `await` of going: where one may be,
//! a promise kept in a local doesn't count as awaited, nor do those given to a `Promise.all` that
//! may reject, nor one started before something that may throw
//! (`await Promise.all([load(), parse(x)])`). An error of a call may be caught unless it is shown
//! to leave the body, and each body that calls that one, up to the install ([`super::worker_caught`]): thrown
//! outside every `try` that swallows errors, or in a promise that is awaited or returned there,
//! itself or through `Promise.all`, `then(f)` or a local used for nothing else.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, Stmt, StmtKind as S,
    TyId, TyKind,
};
use crate::ownership::local_closures::walk::{self, Visit};

use super::worker_caught::{holds_promise, says_no_error, Caught};

/// Locals that hold what another holds are followed so far.
const MAX_KEPT: u32 = 8;

/// What becomes of a call's promise (module docs); nothing known: no entry.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Held {
    /// The body awaits it.
    Awaited,
    /// The body returns it, or this of what the body returns holds it: awaited when that of the
    /// body's own call is.
    Returned(Mode),
}

/// What an `await` waits for.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Mode {
    /// A promise.
    Whole,
    /// Each promise of an array or tuple.
    Each,
}

/// A call of a body: where it is, and the function it names. A call the compiler wrote may be at
/// the same place as the one it is about (`return load();` in an async function).
pub(super) type Call = (Span, Option<DefId>);

pub(super) fn call_at(e: &Expr) -> Call {
    let named = match &e.kind {
        E::Call {
            callee: Callee::Def(d, _),
            ..
        } => Some(*d),
        _ => None,
    };
    (e.span, named)
}

/// The calls of a body whose promise (or promises) is awaited or returned.
pub(super) struct HeldCalls(FxHashMap<Call, (Held, Mode)>);

impl HeldCalls {
    /// What becomes of `mode` of the value of `call`.
    pub(super) fn how(&self, call: Call, mode: Mode) -> Option<Held> {
        self.0.get(&call).filter(|h| h.1 == mode).map(|h| h.0)
    }
}

/// [`HeldCalls`] of body `f`. Only the statements before `end` count (where the body's part
/// before the install stops). `all`: an error `f` throws may be caught before the install;
/// `given`: one of the promise it returns may.
pub(super) fn held_calls(
    cx: &Ctx,
    f: &FnDef,
    end: Option<u32>,
    caught: &Caught,
    (all, given): (bool, bool),
) -> HeldCalls {
    let locals = Locals::of(cx, f);
    let mut v = Bodies {
        cx,
        body: &f.body.block,
        changed: locals.changed,
        uses: locals.uses,
        end: end.unwrap_or(u32::MAX),
        is_async: f.is_async,
        adopted: adopted(f),
        held: FxHashMap::default(),
        caught,
        all,
        given,
        temps: FxHashSet::default(),
    };
    v.block(&f.body.block, true);
    walk::block(&f.body.block, &mut v);
    HeldCalls(v.held)
}

pub(super) fn within(spans: &[Span], at: Span) -> bool {
    let holds = |s: &Span| s.file == at.file && s.lo <= at.lo && at.hi <= s.hi;
    spans.iter().any(holds)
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
pub(super) fn settling<'a>(cx: &'a Ctx, callee: &Callee) -> Option<&'a str> {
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

/// Does running `e` never throw, and never leave its statement? What isn't known to be so may.
fn quiet(cx: &Ctx, e: &Expr) -> bool {
    match &e.kind {
        E::Lit(_) | E::Local(..) | E::Global(_) | E::Closure(_) | E::FnRef(..) => true,
        E::ArrayLit(xs) | E::Tuple(xs) | E::Variant { args: xs, .. } => {
            xs.iter().all(|x| quiet(cx, x))
        }
        E::Upcast(x) | E::WrapSome(x) | E::ToDyn { expr: x, .. } => quiet(cx, x),
        // An async function throws into its promise.
        E::Call { callee, args } => {
            let is_async = match callee {
                Callee::Def(d, _) => cx.try_fn(*d).is_some_and(|i| i.is_async && !i.is_generator),
                _ => false,
            };
            (is_async || settles_after(cx, callee)) && args.iter().all(|x| quiet(cx, x))
        }
        _ => false,
    }
}

/// What a body does with its locals.
pub(super) struct Locals<'a, 'm> {
    cx: &'a Ctx<'m>,
    /// Those assigned after their `let`, or captured by a closure (which may assign them, or
    /// change the array they hold): their value at an `await` is not known.
    changed: FxHashSet<LocalId>,
    /// Where each is used, but as the array a `push` adds to.
    uses: FxHashMap<LocalId, Vec<Span>>,
}

impl<'a, 'm> Locals<'a, 'm> {
    pub(super) fn of(cx: &'a Ctx<'m>, f: &FnDef) -> Self {
        let mut out = Locals {
            cx,
            changed: FxHashSet::default(),
            uses: FxHashMap::default(),
        };
        walk::block(&f.body.block, &mut out);
        out
    }

    /// Is `l` named once, but for what is pushed to it, and never changed otherwise?
    pub(super) fn used_once(&self, l: LocalId) -> bool {
        let uses = self.uses.get(&l).map_or(&[][..], |u| u);
        let pushes = uses.iter().filter(|s| **s == PUSHED).count();
        uses.len() == 2 * pushes + 1 && !self.changed.contains(&l)
    }
}

impl Visit for Locals<'_, '_> {
    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                if let E::Local(l, _) = place.kind {
                    self.changed.insert(l);
                }
            }
            E::Closure(k) => {
                if let Some(Some(Def::Fn(f))) = self.cx.defs.get(k.0 as usize) {
                    self.changed.extend(f.captures.iter().map(|c| c.outer));
                }
            }
            E::Local(l, _) => self.uses.entry(*l).or_default().push(e.span),
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::ArrayPush),
                args,
            } => {
                // The visit of the receiver, next, adds the use this takes back.
                if let Some(E::Local(l, _)) = args.first().map(|a| &a.kind) {
                    self.uses.entry(*l).or_default().push(PUSHED);
                }
            }
            _ => {}
        }
    }
}

/// The local an async function keeps the promise it returns in, awaited once its scopes are left
/// (`body::expr::tasks::adopt`): `return p;` is `{ <adopted> = p; …; break <adopt>; }`.
const ADOPTED: &str = "<adopted>";

/// The locals of `f` named [`ADOPTED`].
pub(super) fn adopted(f: &FnDef) -> FxHashSet<LocalId> {
    (f.body.locals.iter().enumerate())
        .filter(|(_, l)| l.name == ADOPTED)
        .map(|(i, _)| LocalId(i as u32))
        .collect()
}

/// Marks a use of a local as the receiver of a `push` (followed by where that use is).
const PUSHED: Span = Span {
    file: velt_common::FileId(u32::MAX),
    lo: 0,
    hi: 0,
};

struct Bodies<'a, 'm> {
    cx: &'a Ctx<'m>,
    body: &'a Block,
    /// [`Locals::changed`] and [`Locals::uses`].
    changed: FxHashSet<LocalId>,
    uses: FxHashMap<LocalId, Vec<Span>>,
    end: u32,
    is_async: bool,
    /// The locals named [`ADOPTED`].
    adopted: FxHashSet<LocalId>,
    held: FxHashMap<Call, (Held, Mode)>,
    caught: &'a Caught,
    /// See [`held_calls`].
    all: bool,
    given: bool,
    /// The locals of the blocks inside an awaited expression.
    temps: FxHashSet<LocalId>,
}

/// The locals a later statement of the block awaits or returns.
type Live = FxHashMap<LocalId, (Held, Mode)>;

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
                    self.returns(e, &mut live);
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
                    self.returns(e, &mut live);
                }
                S::Let { local, init } => {
                    if let Some(e) = init {
                        self.awaits(e, true, &mut live);
                        if let Some(&(how, mode)) = live.get(local) {
                            self.mark(e, how, mode, true, &mut live);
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
                        self.mark(&x, Held::Awaited, Mode::Whole, false, &mut live);
                    }
                }
            }
            // What the statement pushes to an array a later one awaits.
            let mut pushes = Pushes(vec![]);
            walk::stmt(s, &mut pushes);
            for (l, args) in pushes.0 {
                if let Some(&(how, Mode::Each)) = live.get(&l) {
                    self.elements(&args, how, false, &mut live);
                }
            }
        }
    }

    /// The body returns `e`. An async one's promise waits for a promise, but for none of those
    /// an array holds.
    fn returns(&mut self, e: &Expr, live: &mut Live) {
        if within(&self.caught.left, e.span) {
            return;
        }
        match self.is_list(e.ty) {
            true if self.is_async => {}
            true => self.mark(e, Held::Returned(Mode::Each), Mode::Each, true, live),
            false => self.mark(e, Held::Returned(Mode::Whole), Mode::Whole, true, live),
        }
    }

    /// May the promise `e` makes reject? Where its type says nothing of errors, an async function
    /// among what it is made of that shows one, or a call whose function isn't known, may; and so
    /// may one kept earlier, but in a local that holds nothing else than one that doesn't.
    fn may_reject(&self, e: &Expr) -> bool {
        self.rejects(e, 0)
    }

    fn rejects(&self, e: &Expr, depth: u32) -> bool {
        struct Made<'b, 'a, 'm> {
            of: &'b Bodies<'a, 'm>,
            depth: u32,
            found: bool,
        }
        impl Visit for Made<'_, '_, '_> {
            fn expr(&mut self, e: &Expr) {
                let of = self.of;
                self.found |= match &e.kind {
                    E::Call { callee, .. } => match callee {
                        Callee::Def(d, _) => !says_no_error(of.cx, *d),
                        Callee::Intrinsic(_) => false,
                        _ => true,
                    },
                    E::Local(l, _) if holds_promise(of.cx, e.ty) => of.kept_rejects(*l, self.depth),
                    E::Field { .. } | E::Index { .. } | E::Global(_) => holds_promise(of.cx, e.ty),
                    _ => false,
                };
            }
        }
        let error = self.cx.ty.promise_error(e.ty);
        // (An array of promises, kept in a local, says nothing itself.)
        if error.map_or(depth == 0, |t| !self.cx.no_errors(t)) {
            return true;
        }
        if error == Some(self.cx.ty.never) {
            return false;
        }
        let mut made = Made {
            of: self,
            depth,
            found: false,
        };
        walk::expr(e, &mut made);
        made.found
    }

    /// May a promise that the local `l` holds reject? What its `const` says and what is pushed to it;
    /// one that isn't known (a parameter's, one assigned or captured) may.
    fn kept_rejects(&self, l: LocalId, depth: u32) -> bool {
        struct Put<'b, 'a, 'm> {
            of: &'b Bodies<'a, 'm>,
            local: LocalId,
            depth: u32,
            said: bool,
            rejects: bool,
        }
        impl Visit for Put<'_, '_, '_> {
            fn stmt(&mut self, s: &Stmt) {
                if let S::Let { local, init } = &s.kind {
                    if let (true, Some(e)) = (*local == self.local, init) {
                        self.said = true;
                        self.rejects |= self.of.rejects(e, self.depth);
                    }
                }
            }
            fn expr(&mut self, e: &Expr) {
                if let E::Call {
                    callee: Callee::Intrinsic(Intrinsic::ArrayPush),
                    args,
                } = &e.kind
                {
                    if matches!(args[0].kind, E::Local(l, _) if l == self.local) {
                        let mut pushed = args[1..].iter();
                        self.rejects |= pushed.any(|x| self.of.rejects(x, self.depth));
                    }
                }
            }
        }
        if depth == MAX_KEPT || self.changed.contains(&l) {
            return true;
        }
        let mut put = Put {
            of: self,
            local: l,
            depth: depth + 1,
            said: false,
            rejects: false,
        };
        walk::block(self.body, &mut put);
        !put.said || put.rejects
    }

    fn is_list(&self, t: TyId) -> bool {
        matches!(self.cx.ty.kind(t), TyKind::Array(_) | TyKind::Tuple(_))
    }

    /// May an error thrown at `at` be caught before the install?
    fn may_catch(&self, at: Span) -> bool {
        self.all || within(&self.caught.tries, at)
    }

    /// The `await`s of `e`. `sure`: `e` runs whenever its statement does.
    fn awaits(&mut self, e: &Expr, sure: bool, live: &mut Live) {
        match &e.kind {
            E::Await(x) => {
                self.mark(x, Held::Awaited, Mode::Whole, sure, live);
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
                for s in &b.stmts {
                    let S::Expr(Expr {
                        kind: E::Assign { place, value },
                        ..
                    }) = &s.kind
                    else {
                        continue;
                    };
                    if let (E::Local(l, _), E::WrapSome(p)) = (&place.kind, &value.kind) {
                        if self.adopted.contains(l) {
                            self.returns(p, live);
                        }
                    }
                }
                let mut found = Found::default();
                walk::block(b, &mut found);
                for x in found.awaited {
                    self.mark(&x, Held::Awaited, Mode::Whole, false, live);
                }
            }
            _ => walk::children(e, &mut |x| self.awaits(x, sure, live)),
        }
    }

    /// The local's value where `at` awaits it is the one its `let` gave it, but for what `push`
    /// added (module docs).
    fn known(&self, l: LocalId, mode: Mode, at: Span) -> bool {
        if self.changed.contains(&l) || self.may_catch(at) {
            return false;
        }
        let mut uses = self.uses.get(&l).into_iter().flatten();
        while let (Mode::Each, Some(s)) = (mode, uses.next()) {
            if *s == PUSHED {
                uses.next();
            } else if *s != at && (s.file != at.file || s.lo < at.hi) {
                return false;
            }
        }
        true
    }

    /// What is awaited or returned of the call or local, kept in `held` or `live`.
    fn note<K: std::hash::Hash + Eq>(
        map: &mut FxHashMap<K, (Held, Mode)>,
        k: K,
        how: Held,
        mode: Mode,
    ) {
        let h = map.entry(k).or_insert((how, mode));
        if how == Held::Awaited {
            *h = (how, mode);
        }
    }

    /// `mode` of the value `e` is `how`. `sure`: always, when the statement runs; a local's calls
    /// count only then.
    fn mark(&mut self, e: &Expr, how: Held, mode: Mode, sure: bool, live: &mut Live) {
        match &e.kind {
            E::Local(l, _) if (sure || self.temps.contains(l)) && self.known(*l, mode, e.span) => {
                // One awaited as a promise and as an array holds neither known.
                if live.get(l).is_none_or(|h| h.1 == mode) {
                    Self::note(live, *l, how, mode);
                }
            }
            E::Call { callee, args } => {
                if self.is_list(e.ty) != (mode == Mode::Each) {
                    return;
                }
                Self::note(&mut self.held, call_at(e), how, mode);
                if mode == Mode::Each || !settles_after(self.cx, callee) {
                    return;
                }
                let all = matches!(callee, Callee::Intrinsic(Intrinsic::PromiseAll));
                let settled = settling(self.cx, callee).is_some_and(|n| n.contains("Settled"));
                // A `Promise.all` that rejects settles before the other promises do.
                let caught = self.may_catch(e.span)
                    || !self.caught.thrown.contains(&call_at(e))
                    || (self.given && matches!(how, Held::Returned(_)));
                if all && caught && self.may_reject(e) {
                    return;
                }
                let Some((first, rest)) = args.split_first() else {
                    return;
                };
                if self.may_catch(e.span) && !rest.iter().all(|x| quiet(self.cx, x)) {
                    return;
                }
                let mode = if all || settled {
                    Mode::Each
                } else {
                    Mode::Whole
                };
                self.mark(first, how, mode, sure, live);
            }
            E::ArrayLit(xs) | E::Tuple(xs) if mode == Mode::Each => {
                self.elements(xs, how, sure, live)
            }
            E::Upcast(x)
            | E::Downcast(x)
            | E::WrapSome(x)
            | E::UnwrapSome(x, _)
            | E::UnwrapVariant { expr: x, .. }
            | E::ToDyn { expr: x, .. } => self.mark(x, how, mode, sure, live),
            E::Variant { args, .. } => {
                for x in args {
                    self.mark(x, how, mode, sure, live);
                }
            }
            E::If { then, els, .. } => {
                self.mark(then, how, mode, false, live);
                self.mark(els, how, mode, false, live);
            }
            E::Logical { lhs, rhs, .. } => {
                self.mark(lhs, how, mode, sure, live);
                self.mark(rhs, how, mode, false, live);
            }
            E::Match { arms, .. } => {
                for a in arms {
                    self.mark(&a.body, how, mode, false, live);
                }
            }
            E::Block(b) => {
                // The temporaries it binds what it gives to (`Promise.all` of promises of
                // different types), which run whenever it does.
                let made = b.stmts.iter().filter_map(|s| match s.kind {
                    S::Let { local, .. } => Some(local),
                    _ => None,
                });
                self.temps.extend(made);
                if let Some(x) = &b.value {
                    self.mark(x, how, mode, sure, live);
                }
                for s in b.stmts.iter().rev() {
                    if let S::Let {
                        local,
                        init: Some(x),
                    } = &s.kind
                    {
                        if let Some(&(how, mode)) = live.get(local) {
                            self.mark(x, how, mode, sure, live);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// The promises `xs`, evaluated in that order, are each `how`: where an error may be caught,
    /// one that a later element's error would leave going is not.
    fn elements(&mut self, xs: &[Expr], how: Held, sure: bool, live: &mut Live) {
        for (i, x) in xs.iter().enumerate() {
            if !self.may_catch(x.span) || xs[i + 1..].iter().all(|y| quiet(self.cx, y)) {
                self.mark(x, how, Mode::Whole, sure, live);
            }
        }
    }
}

/// Does a statement hold a `return`, a `throw`, or a `break` or `continue` out of it?
#[derive(Default)]
pub(super) struct Exits {
    /// The statement is a loop: a `break` or `continue` with no label stays in it.
    looped: bool,
    pub(super) found: bool,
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
