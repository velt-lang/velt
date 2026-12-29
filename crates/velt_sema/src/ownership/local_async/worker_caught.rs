//! Where an error may be caught before it gets out to what runs the body (E2, `super::worker_late`),
//! so that the program goes on without what the error skipped: an `await` of other work
//! (`super::worker_awaits`). An error leaves a body when it is thrown outside every `try` that
//! swallows errors; one in a promise, when that promise is awaited or returned there. In any other
//! form (`const b = boot(); await b.catch(log);`, `Promise.allSettled([b])`) it may be caught.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::Span;

use crate::ctx::Ctx;
use crate::hir::{
    Block, Callee, Def, DefId, Expr, ExprKind as E, FnDef, Intrinsic, LocalId, Stmt, StmtKind as S,
    TyId, TyKind,
};
use crate::ownership::local_closures::walk::{self, Visit};

use super::types::is_dynamic;
use super::worker_awaits::{
    adopted, call_at, settles_after, settling, within, Call, Exits, Locals,
};
use super::worker_uses::Use;

/// Where in a body an error may be caught, so that what runs next goes on without the rest of
/// what threw it.
#[derive(Default)]
pub(super) struct Caught {
    /// The statements of the `try` blocks that have a `catch`, or a `finally` that leaves them.
    pub(super) tries: Vec<Span>,
    /// Of those, the ones with a `finally` that leaves them, whose `return`s are lost too.
    pub(super) left: Vec<Span>,
    /// The calls whose promise's error leaves the body ([`Leaves`]).
    pub(super) thrown: FxHashSet<Call>,
}

impl Caught {
    pub(super) fn of(cx: &Ctx, f: &FnDef) -> Caught {
        let mut tries = Tries(Caught::default());
        walk::block(&f.body.block, &mut tries);
        let mut v = Leaves {
            cx,
            caught: tries.0,
            locals: Locals::of(cx, f),
            given: FxHashMap::default(),
            adopted: adopted(f),
            ends: f.body.block.value.as_deref().cloned().into_iter().collect(),
        };
        walk::block(&f.body.block, &mut v);
        for e in std::mem::take(&mut v.ends) {
            v.leaves(&e);
        }
        v.caught
    }

    /// May an error of what `u`, a use in this body, runs be caught here?
    pub(super) fn catches(&self, cx: &Ctx, u: &Use) -> bool {
        cx.ty.promise_error(u.ty) != Some(cx.ty.never)
            && (within(&self.tries, u.span)
                || (holds_promise(cx, u.ty) && !self.thrown.contains(&u.call)))
    }
}

/// May a value of type `t` be a promise, or an array of them?
pub(super) fn holds_promise(cx: &Ctx, t: TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::Promise(..) | TyKind::Param(..) => true,
        TyKind::Array(x) | TyKind::Option(x, _) => holds_promise(cx, *x),
        TyKind::Tuple(xs) => xs.iter().any(|x| holds_promise(cx, *x)),
        _ => is_dynamic(cx, t),
    }
}

/// With one error type for all: is nothing seen that `d` throws, or that a promise it returns
/// rejects with? One that isn't async and gives on the promise of a call (`return boot();`) throws
/// nothing itself.
pub(super) fn says_no_error(cx: &Ctx, d: DefId) -> bool {
    struct Calls<'a, 'm> {
        cx: &'a Ctx<'m>,
        seen: &'a mut FxHashSet<DefId>,
        quiet: bool,
    }
    impl Visit for Calls<'_, '_> {
        fn expr(&mut self, e: &Expr) {
            let E::Call { callee, .. } = &e.kind else {
                return;
            };
            self.quiet &= !holds_promise(self.cx, e.ty)
                || match callee {
                    Callee::Def(g, _) => quiet(self.cx, *g, self.seen),
                    Callee::Intrinsic(_) => true,
                    _ => false,
                };
        }
    }
    fn quiet(cx: &Ctx, d: DefId, seen: &mut FxHashSet<DefId>) -> bool {
        if !seen.insert(d) {
            return true;
        }
        if !cx.throws_unsaid(d) {
            return false;
        }
        let Some(Some(Def::Fn(f))) = cx.defs.get(d.0 as usize) else {
            return true;
        };
        let std = cx.try_fn(d).is_some_and(|i| cx.modules[i.module].is_std);
        if std || f.is_async || !holds_promise(cx, f.ret) {
            return true;
        }
        let mut calls = Calls {
            cx,
            seen,
            quiet: true,
        };
        walk::block(&f.body.block, &mut calls);
        calls.quiet
    }
    quiet(cx, d, &mut FxHashSet::default())
}

/// Finds the calls whose promise's error leaves the body: those of what it awaits or returns
/// outside every `try` that swallows errors. Any other may be caught
/// (`const b = boot(); await b.catch(log);`).
struct Leaves<'a, 'm> {
    cx: &'a Ctx<'m>,
    caught: Caught,
    locals: Locals<'a, 'm>,
    /// What each local's `let` gives it, and what is pushed to it.
    given: FxHashMap<LocalId, Vec<Expr>>,
    adopted: FxHashSet<LocalId>,
    /// What the body awaits and returns.
    ends: Vec<Expr>,
}

impl Visit for Leaves<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            S::Return(Some(e)) => self.ends.push(e.clone()),
            S::Let {
                local,
                init: Some(e),
            } => self.given.entry(*local).or_default().push(e.clone()),
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Await(x) => self.ends.push((**x).clone()),
            E::Assign { place, value } => {
                if let (E::Local(l, _), E::WrapSome(p)) = (&place.kind, &value.kind) {
                    if self.adopted.contains(l) {
                        self.ends.push((**p).clone());
                    }
                }
            }
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::ArrayPush),
                args,
            } => {
                if let Some(E::Local(l, _)) = args.first().map(|a| &a.kind) {
                    let given = self.given.entry(*l).or_default();
                    given.extend(args[1..].iter().cloned());
                }
            }
            _ => {}
        }
    }
}

impl Leaves<'_, '_> {
    /// `e` is awaited or returned: an error of its promise, or of those in it, leaves the body.
    fn leaves(&mut self, e: &Expr) {
        if within(&self.caught.tries, e.span) {
            return;
        }
        match &e.kind {
            E::Local(l, _) if self.locals.used_once(*l) => {
                for x in self.given.remove(l).unwrap_or_default() {
                    self.leaves(&x);
                }
            }
            E::Call { callee, args } => {
                self.caught.thrown.insert(call_at(e));
                let name = settling(self.cx, callee).unwrap_or("");
                let catches = ["Catch", "Settled", "Else"]
                    .iter()
                    .any(|c| name.contains(c));
                if let (true, false, Some(x)) =
                    (settles_after(self.cx, callee), catches, args.first())
                {
                    self.leaves(x);
                }
            }
            E::ArrayLit(xs) | E::Tuple(xs) | E::Variant { args: xs, .. } => {
                xs.iter().for_each(|x| self.leaves(x));
            }
            E::Upcast(x)
            | E::Downcast(x)
            | E::WrapSome(x)
            | E::UnwrapSome(x, _)
            | E::UnwrapVariant { expr: x, .. }
            | E::ToDyn { expr: x, .. } => self.leaves(x),
            E::If { then, els, .. } => {
                self.leaves(then);
                self.leaves(els);
            }
            E::Logical { lhs, rhs, .. } => {
                self.leaves(lhs);
                self.leaves(rhs);
            }
            E::Match { arms, .. } => arms.iter().for_each(|a| self.leaves(&a.body)),
            E::Block(b) => {
                if let Some(x) = &b.value {
                    self.leaves(x);
                }
            }
            _ => {}
        }
    }
}

/// Finds a body's `try` statements that swallow errors.
struct Tries(Caught);

impl Visit for Tries {
    fn stmt(&mut self, s: &Stmt) {
        let S::Try {
            body,
            catch,
            finally,
        } = &s.kind
        else {
            return;
        };
        let spans = |b: &Block| -> Vec<Span> {
            (b.stmts.iter().map(|s| s.span))
                .chain(b.value.iter().map(|e| e.span))
                .collect()
        };
        // `return`, `break` and `continue` in a `finally` drop the error (and a `return` of the
        // `try`), and so does its `throw`, which another error takes the place of.
        let leaves = finally.as_ref().is_some_and(|b| {
            let mut exits = Exits::default();
            walk::block(b, &mut exits);
            exits.found
        });
        if catch.is_some() || leaves {
            self.0.tries.extend(spans(body));
        }
        if leaves {
            self.0.left.extend(spans(body));
            if let Some((_, b)) = catch {
                self.0.tries.extend(spans(b));
                self.0.left.extend(spans(b));
            }
        }
    }
}
