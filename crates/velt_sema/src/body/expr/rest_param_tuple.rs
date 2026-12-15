//! Calls of a function whose rest parameter is typed by a type parameter (#943).

use velt_syntax::ast;

use super::args::Callable;
use crate::body::FnCx;
use crate::hir::{TyId, TyKind};

impl FnCx<'_, '_> {
    /// The arguments of a call to a function whose rest parameter is typed by a type parameter
    /// (`function all<S extends unknown[]>(...xs: S)`), as TypeScript infers it: the type
    /// parameter is the tuple of the rest arguments' types (`[number, string]` for `all(1, "a")`,
    /// `[]` for none), and they are passed as that tuple's literal. `None` for another call, or
    /// one whose rest arguments include a spread or don't check on their own (left to the
    /// array they otherwise make).
    pub(super) fn rest_param_tuple(
        &mut self,
        c: &Callable,
        args: &[ast::Expr],
        slots: &mut [Option<TyId>],
    ) -> Option<Vec<ast::Expr>> {
        let at = c.params.len().checked_sub(1).filter(|_| c.rest)?;
        let TyKind::Param(k) = *self.cx.ty.kind(c.params[at].ty) else {
            return None;
        };
        let slot = slots.get_mut(k as usize)?;
        if slot.is_some() || args.len() < at {
            return None;
        }
        let rest = &args[at..];
        if rest
            .iter()
            .any(|a| matches!(a.kind, ast::ExprKind::Spread(_)))
        {
            return None;
        }
        let mut tys = vec![];
        for a in rest {
            let t = self.trial_type(a)?;
            tys.push(self.cx.widened(t));
        }
        *slots.get_mut(k as usize)? = Some(self.cx.ty.intern(TyKind::Tuple(tys)));
        let span = match rest {
            [] => args.last().map_or(c.params[at].span, |a| a.span),
            [first, .., last] => first.span.to(last.span),
            [one] => one.span,
        };
        let mut out = args[..at].to_vec();
        out.push(ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind: ast::ExprKind::Array(rest.to_vec()),
            span,
        });
        Some(out)
    }
}
