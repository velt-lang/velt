//! Variadic tuple types (#943): `[A, ...T]`. A spread of a tuple type is its elements
//! (`[A, ...[B, C]]` is `[A, B, C]`); one of a type parameter (`readonly [Ref<A, R>, ...A]` with
//! `A extends unknown[]`, sigx's `useData`) is the deferred `TyOp::TupleRest`
//! (`crate::tuple_rest`), reduced once its type arguments are known. Inside a form that is
//! deferred as a whole (`type_level::inline`) it defers that form, as before. A spread of an array
//! type (`readonly [A, ...B[]]`) is an array rest (`crate::array_rest`): read-only only, and last.
//! Two spreads of type parameters in one tuple are an error.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};
use crate::resolve::TyEnv;
use crate::type_level::UNKNOWN;
use crate::types::collect_params;

impl Ctx<'_> {
    /// Tuple type `[t0, t1, …]` (`readonly`: written `readonly [t0, …]`, which matters to one
    /// with an array rest alone), its spreads expanded.
    pub(crate) fn resolve_tuple(
        &mut self,
        ts: &[ast::TypeExpr],
        readonly: bool,
        env: &TyEnv,
    ) -> TyId {
        // What its own elements lose counts for it, and for a tuple type it is an element of.
        let outer = std::mem::take(&mut self.type_level.open_union);
        let t = self.resolve_tuple_elems(ts, readonly, env);
        self.type_level.open_union |= outer;
        t
    }

    fn resolve_tuple_elems(&mut self, ts: &[ast::TypeExpr], readonly: bool, env: &TyEnv) -> TyId {
        let mut out = vec![];
        // The element that is a spread of a type parameter, with where it is written.
        let mut generic: Option<(usize, Span)> = None;
        // The spread of an array after the elements of `out`: its element type.
        let mut rest: Option<(TyId, Span)> = None;
        for t in ts {
            if rest.is_some() {
                self.array_rest_suffix(t.span);
                return self.ty.error;
            }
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
                // In a pattern that binds names, too.
                _ if self.has_type_params(r)
                    && (!env.locals.is_empty() || !matches!(self.ty.kind(r), TyKind::Array(_)))
                    && self.defer_param_form() =>
                {
                    return self.ty.error
                }
                // `[X, ...T[]]`: an array rest.
                TyKind::Array(_) if generic.is_some() => {
                    let first = generic.map_or(0, |(k, _)| k);
                    return self.two_spreads(&out[first..], t.span);
                }
                TyKind::Array(e) => match self.ty.array_rest_of(r).cloned() {
                    Some((fixed, e)) => {
                        out.extend(fixed);
                        rest = Some((e, t.span));
                    }
                    None => rest = Some((e, t.span)),
                },
                _ if self.has_type_params(r) && generic.is_none() => {
                    generic = Some((out.len(), t.span));
                    out.push(r);
                }
                _ if self.has_type_params(r) => {
                    let first = generic.map_or(0, |(k, _)| k);
                    return self.two_spreads(&out[first..], t.span);
                }
                // A union of tuples (`[X, ...([P] | [P, Q])]`) distributes over its members, as in
                // TypeScript (`reduce_tuple_rest`, below).
                _ if generic.is_none() && self.union_members(r).is_some() => {
                    generic = Some((out.len(), t.span));
                    out.push(r);
                }
                _ => return self.unsupported_spread(t.span),
            }
        }
        if let Some((e, span)) = rest {
            return self.written_array_rest(out, e, readonly, span);
        }
        match generic {
            Some((k, span)) if !self.has_type_params(out[k]) => {
                self.reduce_tuple_rest(k as u32, out, span)
            }
            Some((k, span)) => self.tuple_rest(out, k, span),
            None => self.ty.intern(TyKind::Tuple(out)),
        }
    }

    /// `[...fixed, ...rest[]]` as written (its spread at `span`).
    fn written_array_rest(
        &mut self,
        fixed: Vec<TyId>,
        rest: TyId,
        readonly: bool,
        span: Span,
    ) -> TyId {
        // `readonly [X, ...(infer R)[]]`, or an `any` or `unknown` part, in the pattern of a
        // conditional type: matching it by position is not supported.
        let mut params = vec![];
        for &t in fixed.iter().chain([&rest]) {
            collect_params(&self.ty, t, &mut params);
        }
        if self.type_level.open_union {
            return self.open_array_rest(span);
        }
        if params.iter().any(|&p| p >= UNKNOWN) {
            self.error(
                Diagnostic::error(
                    "a tuple type with an array rest (`readonly [X, ...T[]]`) that holds `infer`, `any` or `unknown` is not supported yet in the pattern of a conditional type (#943)",
                    span,
                )
                .with_note("test for the elements' own types, or for an array (`T extends readonly unknown[]`)"),
            );
            return self.ty.error;
        }
        if fixed.is_empty() && !readonly {
            return self.ty.array(rest); // `[...T[]]` is `T[]`.
        }
        if !readonly {
            let mut d = Diagnostic::error(
                "a tuple type with an array rest (`[X, ...T[]]`) is only supported as a `readonly` one (#4885)",
                span,
            )
            .with_note("a `push` or an assignment through a mutable one could put a value where its position allows another type");
            let known = |t: TyId| !self.ty.has_error(t) && !self.has_type_params(t);
            if known(rest) && fixed.iter().all(|&t| known(t)) {
                let t = self.array_rest_type(fixed, rest, span);
                d = d.with_note(format!("write `{}`", self.display(t)));
            }
            self.error(d);
            return self.ty.error;
        }
        // Known only once the type arguments are (`crate::array_rest`).
        if fixed.iter().any(|&t| self.has_type_params(t)) || self.has_type_params(rest) {
            let k = fixed.len();
            let mut elems = fixed;
            elems.push(self.ty.array(rest));
            return self.tuple_rest(elems, k, span);
        }
        self.array_rest_type(fixed, rest, span)
    }

    /// Reports a spread that makes no tuple type Velt has.
    fn unsupported_spread(&mut self, span: Span) -> TyId {
        self.error(
            Diagnostic::error(
                "variadic tuple types (`[A, ...T]`) are not supported yet (#943)",
                span,
            )
            .with_note("a tuple has a fixed number of elements; write them out (`[A, B, C]`), or use an array (`A[]`)"),
        );
        self.ty.error
    }

    /// Reports a tuple type with a second spread, after the elements `from` the first one on.
    fn two_spreads(&mut self, from: &[TyId], span: Span) -> TyId {
        // The first spread is a union of tuples (`[...U, ...A]`), not a parameter.
        let union = (from.first()).is_some_and(|&f| !self.has_type_params(f));
        let msg = match union {
            true => "a tuple type with a spread of a union and another spread is not supported yet (#943)",
            false => "a tuple type with two spreads of type parameters is not supported",
        };
        self.error(Diagnostic::error(msg, span).with_note(
            "a value's elements can't be split between them; spread one type parameter, and write the other's elements out",
        ));
        self.ty.error
    }
}
