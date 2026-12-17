//! Variadic tuple types (#943): `[A, ...T]`. A spread of a tuple type is its elements
//! (`[A, ...[B, C]]` is `[A, B, C]`); one of a type parameter (`readonly [Ref<A, R>, ...A]` with
//! `A extends unknown[]`, sigx's `useData`) is the deferred `TyOp::TupleRest`
//! (`crate::tuple_rest`), reduced once its type arguments are known. Inside a form that is
//! deferred as a whole (`type_level::inline`) it defers that form, as before. Two spreads of type
//! parameters in one tuple, and a spread of an array type (`[A, ...B[]]`), whose length a tuple
//! can't say, are errors.

use velt_common::Diagnostic;
use velt_syntax::ast;

use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};
use crate::resolve::TyEnv;

impl Ctx<'_> {
    /// Tuple type `[t0, t1, …]`, its spreads expanded.
    pub(crate) fn resolve_tuple(&mut self, ts: &[ast::TypeExpr], env: &TyEnv) -> TyId {
        let mut out = vec![];
        // The element that is a spread of a type parameter, with where it is written.
        let mut generic: Option<(usize, velt_common::Span)> = None;
        for t in ts {
            let ast::TypeExprKind::TupleRest(inner) = &t.kind else {
                out.push(self.resolve_type(t, env));
                continue;
            };
            let r = self.resolve_type(inner, env);
            let r = self.subst(r, &env.args);
            match self.ty.kind(r).clone() {
                TyKind::Tuple(xs) => out.extend(xs),
                TyKind::Error => return self.ty.error,
                // A spread of a type parameter is the deferred `TupleRest` also inside a form
                // deferred as a whole (an alias over `[string, ...A]` keeps its shape), but not
                // in a pattern that binds names (`[infer F, ...infer R]`), refused as before.
                _ if self.has_type_params(r)
                    && generic.is_none()
                    && env.locals.is_empty()
                    && !matches!(self.ty.kind(r), TyKind::Array(_)) =>
                {
                    generic = Some((out.len(), t.span));
                    out.push(r);
                }
                _ if self.has_type_params(r) && self.defer_param_form() => return self.ty.error,
                // `[X, ...T[]]`: an array rest, whose length a tuple can't say (below).
                TyKind::Array(_) => {
                    self.error(
                        Diagnostic::error(
                            "variadic tuple types (`[A, ...T]`) are not supported yet (#943)",
                            t.span,
                        )
                        .with_note("a tuple with an array rest (`[X, ...T[]]`) is not supported yet: its length would not be known; write the elements out, or use an array (`(X | T)[]`)"),
                    );
                    return self.ty.error;
                }
                _ if self.has_type_params(r) && generic.is_none() => {
                    generic = Some((out.len(), t.span));
                    out.push(r);
                }
                _ if self.has_type_params(r) => {
                    // The first spread is a union of tuples (`[...U, ...A]`), not a parameter.
                    let first = generic.map(|(k, _)| out[k]);
                    let msg = match first.is_some_and(|f| !self.has_type_params(f)) {
                        true => "a tuple type with a spread of a union and another spread is not supported yet (#943)",
                        false => "a tuple type with two spreads of type parameters is not supported",
                    };
                    self.error(
                        Diagnostic::error(msg, t.span)
                        .with_note("a value's elements can't be split between them; spread one type parameter, and write the other's elements out"),
                    );
                    return self.ty.error;
                }
                // A union of tuples (`[X, ...([P] | [P, Q])]`) distributes over its members, as in
                // TypeScript (`reduce_tuple_rest`, below).
                _ if generic.is_none() && self.union_members(r).is_some() => {
                    generic = Some((out.len(), t.span));
                    out.push(r);
                }
                _ => {
                    self.error(
                        Diagnostic::error(
                            "variadic tuple types (`[A, ...T]`) are not supported yet (#943)",
                            t.span,
                        )
                        .with_note("a tuple has a fixed number of elements; write them out (`[A, B, C]`), or use an array (`A[]`)"),
                    );
                    return self.ty.error;
                }
            }
        }
        match generic {
            Some((k, span)) if !self.has_type_params(out[k]) => {
                self.reduce_tuple_rest(k as u32, out, span)
            }
            Some((k, span)) => self.tuple_rest(out, k, span),
            None => self.ty.intern(TyKind::Tuple(out)),
        }
    }
}
