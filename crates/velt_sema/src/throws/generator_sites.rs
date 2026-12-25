//! Inferred error types of generator types written without one (https://veltlang.com/docs/reference/async/
//! "Errors").
//!
//! TypeScript's `AsyncGenerator<T>` (and `Generator<T>`) may throw any value from `next()`, so
//! such a type written without Velt's error type argument in a user module is a site, as a
//! `Promise<T>` is (`promise_sites`): a generator whose body throws `E`, stored where the site's
//! type is expected (a returned value, a typed variable or field, an argument), adds `E` to that
//! site's set, and the program is checked again with `AsyncGenerator<T, E>` written there. The
//! result type of a generator function is no site: its errors are what its body throws. A
//! generator of another error type is no value of such a type once it took errors (its results
//! are laid out by the error type).
//! TypeScript's two- and three-argument spellings (`AsyncGenerator<T, void, unknown>`) are sites
//! too; a written Velt error type is not.

use velt_common::Span;

use velt_syntax::ast;

use crate::ctx::{Ctx, Item};
use crate::hir::{TyId, TyKind};

impl Ctx<'_> {
    /// The generator type `t` (`Generator<T, never>` / `AsyncGenerator<T, never>`) written at
    /// `span` in module `module` without an error type: with what is stored into it as its error
    /// type (`never` until something is), recording the site.
    pub(crate) fn generator_site(&mut self, t: TyId, span: Span, module: usize) -> TyId {
        let Some((_, args)) = self.generator_result(t) else {
            return t;
        };
        let never = self.ty.never;
        let user = self.scopes.get(module).is_some_and(|s| !s.is_std);
        if args.len() < 2
            || args[1] != never
            || !user
            || span == Span::DUMMY
            || self.fn_sites.generator_ret
        {
            return t;
        }
        let e = self.site_error(span, module).unwrap_or(never);
        let g = self.with_generator_error(t, e);
        self.record_fn_site(span, module, g);
        g
    }

    /// Is `item` written with `args` a generator type without Velt's error type
    /// (`AsyncGenerator<T>`, or TypeScript's `AsyncGenerator<T, void, unknown>`)?
    pub(crate) fn generator_site_written(&self, item: Item, args: &[ast::TypeExpr]) -> bool {
        matches!(item, Item::Def(d) if self.is_generator_class(d) || self.is_iteration(d))
            && (args.len() == 1 || crate::ts_protocol::ts_spelling(args))
    }

    /// [`Ctx::generator_site`] of `t` when `site`, else `t`.
    pub(crate) fn generator_site_if(
        &mut self,
        site: bool,
        t: TyId,
        span: Span,
        module: usize,
    ) -> TyId {
        match site {
            true => self.generator_site(t, span, module),
            false => t,
        }
    }

    /// The error type of a promise or generator type (`Promise<T, E>`, `AsyncGenerator<T, E>`,
    /// `Generator<T, E, N>`): what awaiting it or its `next()` throws.
    pub(in crate::throws) fn rejection_error(&self, t: TyId) -> Option<TyId> {
        match self.ty.kind(t) {
            TyKind::Promise(_, e) => Some(*e),
            TyKind::Adt(d, args) if args.len() >= 2 && self.is_generator_class(*d) => Some(args[1]),
            TyKind::Dyn(d, args) if args.len() == 2 && self.is_iteration(*d) => Some(args[1]),
            _ => None,
        }
    }

    /// [`Ctx::rejection_error`] of `ret`, the result of a function type, as what takes the type's
    /// errors. `None` for an iteration interface where they are `written` (`throws F`): the call
    /// throws those, and its iterator what its own type says.
    pub(super) fn fn_rejection(&self, ret: TyId, written: bool) -> Option<TyId> {
        let iterated = matches!(self.ty.kind(ret), TyKind::Dyn(..));
        self.rejection_error(ret).filter(|_| !(written && iterated))
    }

    /// The promise or generator type `t` with error type `e`.
    pub(super) fn with_rejection_error(&mut self, t: TyId, e: TyId) -> TyId {
        match *self.ty.kind(t) {
            TyKind::Promise(v, _) => self.ty.promise_rejecting(v, e),
            _ => self.with_generator_error(t, e),
        }
    }

    /// The iteration interface `to` is or holds, with the errors `from` implements it with: what a
    /// class with a `[Symbol.iterator]()` that throws is where an `Iterable<T>` is expected. `None`
    /// for a promise or generator, which has an error type itself, and for any other type.
    pub(super) fn as_iterated(&mut self, from: TyId, to: TyId) -> Option<TyId> {
        let to = self.promise_part(to)?;
        let TyKind::Dyn(i, _) = *self.ty.kind(to) else {
            return None;
        };
        if self.promise_part(from).is_some() {
            return None;
        }
        let (_, args, _) = self.find_impl(from, i)?;
        args.get(1).map(|&e| self.with_generator_error(to, e))
    }

    /// Is `t` a type whose sites take error types (a promise or a generator type)?
    pub(super) fn takes_rejections(&self, t: TyId) -> bool {
        self.rejection_error(t).is_some()
    }

    /// Can a generator of type `used` have been typed by generator site type `g`: the same class
    /// and type arguments, error types ignored (`None`: not two generator types).
    pub(super) fn generator_site_matches(
        &self,
        g: TyId,
        used: TyId,
        m: impl Fn(TyId, TyId) -> bool,
    ) -> Option<bool> {
        let (d, xs, e, ys) = match (self.ty.kind(g), self.ty.kind(used)) {
            (TyKind::Adt(d, xs), TyKind::Adt(e, ys)) if self.is_generator_class(*d) => {
                (d, xs, e, ys)
            }
            (TyKind::Dyn(d, xs), TyKind::Dyn(e, ys)) if self.is_iteration(*d) => (d, xs, e, ys),
            _ => return None,
        };
        if d != e || xs.len() != ys.len() || xs.len() < 2 {
            return None;
        }
        let same = (xs.iter().zip(ys).enumerate())
            .filter(|(i, _)| *i != 1)
            .all(|(_, (x, y))| m(*x, *y));
        Some(same)
    }
}
