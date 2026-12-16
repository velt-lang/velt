//! A call's expected result that is only partly known, as a lower-priority source for literal
//! arguments (#5053). `fa(wrap(false), 1)` for `fa<T>(xs: (T | false)[], t: T)`: the inner call
//! `wrap<U>(u: U): U[]` is expected to give a `(false | ?)[]` while the outer call infers `T`, so
//! its context is `U = false | ?`. That holds an unknown, so it types no argument (`args`
//! `context`). But the literal `false` is a member of it, so TypeScript infers `U = false`
//! rather than `boolean`, and `false` then fixes no `T`.

use velt_syntax::ast;

use super::args::Callable;
use crate::body::FnCx;
use crate::hir::{TyId, TyKind};

impl FnCx<'_, '_> {
    /// What the expected result `exp` gives `c`'s `n` type parameters where it is only partly
    /// known: its result's type parameters against the parts of `exp` in the same places (arrays, options,
    /// promises, tuples and generic types' arguments), unknowns included.
    pub(super) fn partial_context(
        &mut self,
        c: &Callable,
        n: usize,
        exp: Option<TyId>,
    ) -> Vec<Option<TyId>> {
        let mut out = vec![None; n];
        if let Some(e) = exp {
            self.partial_parts(c.ret, e, &mut out, 0);
        }
        out
    }

    fn partial_parts(&mut self, pat: TyId, actual: TyId, out: &mut [Option<TyId>], depth: u32) {
        if depth > 16 {
            return;
        }
        let pairs: Vec<(TyId, TyId)> = match (
            self.cx.ty.kind(pat).clone(),
            self.cx.ty.kind(actual).clone(),
        ) {
            (TyKind::Param(k), _) => {
                if let Some(slot @ None) = out.get_mut(k as usize) {
                    *slot = Some(actual);
                }
                return;
            }
            (TyKind::Array(p), TyKind::Array(a)) | (TyKind::Option(p, _), TyKind::Option(a, _)) => {
                vec![(p, a)]
            }
            (TyKind::Promise(p, _), TyKind::Promise(a, _)) => vec![(p, a)],
            (TyKind::Tuple(ps), TyKind::Tuple(as_)) if ps.len() == as_.len() => {
                ps.into_iter().zip(as_).collect()
            }
            (TyKind::Adt(d, ps), TyKind::Adt(d2, as_)) if d == d2 && ps.len() == as_.len() => {
                ps.into_iter().zip(as_).collect()
            }
            _ => return,
        };
        for (p, a) in pairs {
            self.partial_parts(p, a, out, depth + 1);
        }
    }

    /// The type literal argument `arg` is checked against for a parameter of type `pty` that is
    /// a type parameter no argument has fixed yet (`known`), when the partial context (`partial`)
    /// has the literal as a member of its own: that member (`false` of `false | ?`).
    pub(super) fn partial_literal(
        &mut self,
        arg: &ast::Expr,
        pty: TyId,
        known: &[Option<TyId>],
        partial: &[Option<TyId>],
    ) -> Option<TyId> {
        let TyKind::Param(k) = *self.cx.ty.kind(pty) else {
            return None;
        };
        if known.get(k as usize).copied().flatten().is_some() {
            return None;
        }
        let u = partial.get(k as usize).copied().flatten()?;
        if !self.cx.ty.has_error(u) {
            return None;
        }
        self.literal_member(u, arg)
    }
}
