//! A generic call whose result is a bare type parameter `T`, expected as `R | undefined`
//! (`v = make(() => "made")` where `v` holds a `Map.get` result): as in TS, `T` is what the
//! arrow argument gives, `R`, so the call is an `R` and the assignment narrows `v` (#4966). The
//! expected result only hints at `T`; taken as it is, it made the arrow's result `R | undefined`.
//! An arrow whose result is that `T`, still unknown, is tried with `T = R`. It keeps `R` when
//! that check reports nothing of its own, else the expected `R | undefined` as before
//! (`make(() => m.get(k))`).
//!
//! A result `T | undefined` expected as `R | null | undefined` hints at `T = R` too, and an arrow may
//! give a `null` all the same (`show(match({ arm: () => here() }))`, where `here` gives one): then `T`
//! is `R | null`, as TypeScript has it from the arrow alone.

use velt_common::Span;
use velt_syntax::ast;

use super::args::{as_arrow, Callable};
use crate::body::{FnCx, Want};
use crate::hir::{TyId, TyKind};

impl FnCx<'_, '_> {
    /// `T` and `R` of a call to `c` expected as `exp`: its result is the bare type parameter
    /// `T`, and `exp` is an `R | undefined` (or `R | null`).
    pub(super) fn ret_core(&self, c: &Callable, exp: Option<TyId>) -> Option<(usize, TyId)> {
        let TyKind::Param(k) = *self.cx.ty.kind(c.ret) else {
            return None;
        };
        let core = self.cx.ty.core(exp?)?;
        Some((k as usize, core))
    }

    /// For arrow `arg` passed for a parameter of type `p_ty` returning `T` (`ret_core`), still
    /// unknown: `known[T]` is `R` when the arrow checks with that result.
    pub(super) fn arrow_result_core(
        &mut self,
        (arg, p_ty, owned): (&ast::Expr, TyId, bool),
        ret_core: Option<(usize, TyId)>,
        slots: &[Option<TyId>],
        known: &mut [Option<TyId>],
    ) {
        let Some((k, core)) = ret_core else {
            return;
        };
        let (Some(a), Some(None)) = (as_arrow(arg), slots.get(k)) else {
            return;
        };
        let TyKind::FnPtr { ret, .. } = self.cx.ty.kind(p_ty) else {
            return;
        };
        if !matches!(self.cx.ty.kind(*ret), TyKind::Param(j) if *j as usize == k) {
            return;
        }
        let mut tried = known.to_vec();
        tried[k] = Some(core);
        let expected = self.cx.subst_known(p_ty, &tried);
        if !matches!(self.cx.ty.kind(expected), TyKind::FnPtr { .. }) {
            return;
        }
        if self
            .trial_with(|s| s.closure(a, Some(expected), owned).ty)
            .is_some()
        {
            known[k] = Some(core);
        }
    }

    /// The slots of an awaited call to `c` whose type is another in the `whole` promise that is expected
    /// than in `context`, which leaves out that its value may be nothing.
    pub(super) fn awaited_wider(
        &mut self,
        c: &Callable,
        (_, whole): (Span, TyId),
        slots: &[Option<TyId>],
        context: &[Option<TyId>],
    ) -> Vec<(u32, TyId)> {
        let whole = self.cx.ty.without_error_types(whole);
        let mut met = slots.to_vec();
        let noted = self.cx.match_context(c.ret, whole, &mut met);
        let differ = (0u32..).zip(met.iter().zip(context));
        let differ = differ.filter_map(|(k, (m, c))| m.filter(|_| m != c).map(|m| (k, m)));
        differ.chain(noted).collect()
    }

    /// For an argument with an arrow (itself, or in a literal) for a parameter of type `p_ty`: each of
    /// `wider` still unknown takes that type, which holds nothing too, when the argument doesn't check
    /// with the type known.
    pub(super) fn arrow_gives_nothing(
        &mut self,
        (arg, p_ty, owned): (&ast::Expr, TyId, bool),
        wider: &[(u32, TyId)],
        slots: &[Option<TyId>],
        known: &mut [Option<TyId>],
    ) {
        for &(k, whole) in wider {
            let at = k as usize;
            let narrow = known.get(at).copied().flatten();
            let Some(narrow) = narrow.filter(|t| slots[at].is_none() && *t != whole) else {
                continue;
            };
            let mut named = vec![];
            crate::types::collect_params(&self.cx.ty, p_ty, &mut named);
            if !named.contains(&k) || !holds_arrow(arg) {
                continue;
            }
            // Once for each: a call in the arrow is asked the same in every check of this one.
            let key = (arg.span, narrow);
            let fits = match self.arrows_give.get(&key) {
                Some(fits) => *fits,
                None => {
                    let expected = self.cx.subst_known(p_ty, known);
                    let fits = self
                        .trial_with(|s| match as_arrow(arg) {
                            Some(a) if matches!(s.cx.ty.kind(expected), TyKind::FnPtr { .. }) => {
                                s.closure(a, Some(expected), owned).ty
                            }
                            _ => s.expr(arg, Some(expected), Want::Move).ty,
                        })
                        .is_some();
                    self.arrows_give.insert(key, fits);
                    fits
                }
            };
            if !fits {
                known[at] = Some(whole);
            }
        }
    }
}

/// Is `e` an arrow, or a literal with one in it?
fn holds_arrow(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Arrow { .. } => true,
        ast::ExprKind::Paren(x) => holds_arrow(x),
        ast::ExprKind::Object(_) | ast::ExprKind::Array(_) => true,
        _ => false,
    }
}
