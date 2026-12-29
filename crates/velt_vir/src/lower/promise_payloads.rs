//! One type for the promises of a value type the program takes out of an `any` that may hold a
//! promise that rejects (`hir::Program::any_rejecting`, #5937). A `Promise<T>` that can't reject
//! keeps a plain `T` in its result slot, one that can a `Result<T, E>`; an `any` cast to
//! `{ p: Promise<T> }` may hold either, whatever `E` is. For those `T` every promise is one that
//! rejects with `any` ([`Cx::promise_type`], for every type through `Cx::canon`): the object the
//! `any` holds is then of the type it is cast to, and the cast gives that object, as in
//! JavaScript, not a converted copy. An async function whose promise is such a one leaves a
//! `Result` with an `any` too (`Cx::fn_throws`). Where the program's types say what a promise
//! rejects with, the `any` is taken as that (`FnLower::route_error`).
//!
//! `Promise.all` turns promises of `T` into one of `T[]` and reads both slots as one, so an array
//! has the layout of what it holds in the end. A type parameter among the value types (a cast in a
//! generic function) stands for every type: all the program's promises are such ones then.

use velt_sema::hir::{DefId, TyId, TyKind};

use super::record;
use super::Cx;

/// How often [`Cx::find_rejecting`] names the types again: once more for a promise of a promise.
const ROUNDS: usize = 3;

/// The value types whose promises all reject with `any`.
#[derive(Default)]
pub(super) struct Rejecting {
    types: rustc_hash::FxHashSet<TyId>,
    /// Every value type is one (a cast in a generic function).
    all: bool,
    /// With one error type for all: can_throw/ says which reject.
    found: bool,
}

impl Rejecting {
    pub(super) fn is_empty(&self) -> bool {
        !self.all && !self.found && self.types.is_empty()
    }
}

impl Cx<'_> {
    /// Finds the value types (module docs), before any type is asked for: their canonical forms
    /// depend on which they are.
    pub(super) fn find_rejecting(&mut self) {
        let (hir, o) = (self.hir, super::record::between());
        if hir.types().one_error.is_some() {
            self.rejecting.found = true;
            return;
        }
        if hir.any_rejecting().is_empty() {
            return;
        }
        self.rejecting.all = (hir.any_rejecting().all(o).iter()).any(|&t| self.mentions_params(t));
        for _ in 0..ROUNDS {
            let found = (hir.any_rejecting().all(o).iter())
                .map(|&t| {
                    let t = self.canon(t);
                    self.held_in_the_end(t)
                })
                .collect();
            let same = self.rejecting.types == found;
            self.rejecting.types = found;
            // Without the answers so far: promise types have others now.
            self.anon = Default::default();
            if same {
                break;
            }
        }
    }

    /// `T` of `T[]`, `T[][]`, …; any other type itself.
    fn held_in_the_end(&self, mut t: TyId) -> TyId {
        while let TyKind::Array(e) = *self.raw_kind(t) {
            t = e;
        }
        t
    }

    /// `any`, when a promise of the canonical type `value` rejects with it whatever its own error
    /// type is (module docs), or the one error type every promise has.
    fn rejects_with(&mut self, value: TyId) -> Option<TyId> {
        if self.rejecting.found {
            let e = self.hir.types().one_error;
            return e.filter(|_| self.promise_rejects(value));
        }
        let one = self.rejecting.all
            || !self.rejecting.is_empty()
                && (self.rejecting.types).contains(&self.held_in_the_end(value));
        one.then(|| self.any_ty())
    }

    /// The canonical type of a promise of the canonical types `value` and `error`.
    pub(super) fn promise_type(&mut self, value: TyId, error: TyId) -> TyKind {
        // One whose error is a type parameter is matched by it (`extend<V, E> Promise<V, E>`).
        let error = match self.mentions_params(error) {
            true => error,
            false => match self.rejects_with(value) {
                Some(e) => e,
                None if self.rejecting.found => self.intern(TyKind::Never),
                None => error,
            },
        };
        TyKind::Promise(value, error)
    }

    /// What `f<targs>` throws: for an async function, what the promise of its call rejects with.
    pub(super) fn fn_throws(&mut self, d: DefId, targs: &[TyId]) -> Option<TyId> {
        let t = self.own_throws(d, targs);
        let f = self.fn_def(d);
        if !f.is_async || f.is_generator || self.rejecting.is_empty() {
            return t;
        }
        let value = self.async_result(f);
        let value = self.subst(value, targs);
        match self.rejecting.found {
            true => self.rejects_with(value),
            false => self.rejects_with(value).or(t),
        }
    }

    /// What the code of `f<targs>` throws by its own type.
    pub(super) fn own_throws(&mut self, d: DefId, targs: &[TyId]) -> Option<TyId> {
        let t = self.type_throws(d, targs)?;
        self.instance_throws(d, targs).then_some(t)
    }

    /// What the type of `f<targs>` says it throws at most, whether it does or not (can_throw/).
    pub(super) fn type_throws(&mut self, d: DefId, targs: &[TyId]) -> Option<TyId> {
        // With one error type for all the type says nothing: any function may throw it, and
        // can_throw/ finds which do.
        if let Some(e) = self.hir.types().one_error {
            return (!self.plain_fn(d)).then_some(e);
        }
        // A generated body is what runs, and says for itself what it throws.
        let (d, targs) = match self.generated_body(d, targs) {
            Some(body) => (body, &[][..]),
            None => (d, targs),
        };
        let t = self.fn_def(d).throws.map(|e| self.subst(e, targs));
        self.error_ty(t)
    }

    /// Does the promise type `p` of an async extern, whose slot has no error, have the layout of
    /// one that rejects?
    pub(super) fn extern_rejects(&mut self, p: TyId) -> bool {
        record::answer("extern_rejects", p, |_| {
            !self.rejecting.is_empty() && self.promise_error(p).is_some()
        })
    }
}
