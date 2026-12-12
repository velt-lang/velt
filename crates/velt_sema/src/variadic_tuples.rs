//! Variadic tuple types (#943): `[A, ...T]`. A spread of a tuple type is its elements
//! (`[A, ...[B, C]]` is `[A, B, C]`); one of a type parameter (`readonly [Ref<A, R>, ...A]` with
//! `A extends unknown[]`, sigx's `useData`) is a form deferred until its type arguments are
//! known (`type_level::inline`), as a conditional type over one is. A spread of an array type
//! (`[A, ...B[]]`), whose length a tuple can't say, stays an error.

use velt_common::Diagnostic;
use velt_syntax::ast;

use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};
use crate::resolve::TyEnv;

impl Ctx<'_> {
    /// Tuple type `[t0, t1, …]`, its spreads expanded.
    pub(crate) fn resolve_tuple(&mut self, ts: &[ast::TypeExpr], env: &TyEnv) -> TyId {
        let mut out = vec![];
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
                _ if self.has_type_params(r) && self.defer_param_form() => return self.ty.error,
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
        self.ty.intern(TyKind::Tuple(out))
    }
}
