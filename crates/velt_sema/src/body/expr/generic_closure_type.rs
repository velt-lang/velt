//! The generic function type of a generic closure that none is expected for (`generic_values.rs`):
//! `{ async go<T>(w: T): Promise<T> { … } }`, `[<T,>(w: T): T => w]`.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::FnCx;
use crate::defs::Bound;
use crate::generic_fns::FnParts;
use crate::hir::{TyId, TyKind};

impl FnCx<'_, '_> {
    /// The function type of an async arrow with parameters `params` and the result type `ret`, by
    /// what is written alone; `want` has the types of the parameters as they are written.
    pub(super) fn written_async_type(
        &mut self,
        params: &[ast::ArrowParam],
        ret: &ast::TypeExpr,
        want: TyId,
    ) -> Option<TyId> {
        let TyKind::FnPtr { params: pts, .. } = self.cx.ty.kind(want).clone() else {
            return None;
        };
        // Errors in the types are reported by the check of the closure.
        self.trial_with(|s| {
            let v = s.closure_ret_annotation(ret, true);
            let ptys = s.closure_param_types(params, Some(&pts), None);
            s.closure_type(ptys, false, v, None, true)
        })
    }

    /// `parts` of an async closure's own type, its promise rejecting with the set of the type's
    /// site: what is stored into the type fills it (`slot_promise_want`).
    pub(super) fn with_site_rejection(&mut self, mut parts: FnParts) -> FnParts {
        if let Some(v) = self.cx.ty.promise_payload(parts.ret) {
            let set = (parts.site).and_then(|s| self.cx.site_error(s, self.module));
            let set = set.unwrap_or(self.cx.ty.never);
            parts.ret = self.cx.ty.promise_rejecting(v, set);
        }
        parts
    }

    /// The parts of the generic function type of a closure of function type `fty` (its own
    /// `own` type parameters numbered after the `m` in scope), renumbered as
    /// `Ctx::generic_fn_type` takes them (the implementor before the own ones).
    pub(super) fn closure_parts(
        &mut self,
        fty: TyId,
        m: usize,
        own: usize,
        bounds: Vec<Vec<Bound>>,
        constraints: Vec<Option<TyId>>,
        span: Span,
    ) -> Option<FnParts> {
        let TyKind::FnPtr {
            params,
            ret,
            throws,
            rest,
        } = self.cx.ty.kind(fty).clone()
        else {
            return None;
        };
        let shift: Vec<TyId> = (0..m)
            .chain(m + 1..m + 1 + own)
            .map(|p| self.cx.ty.param(p as u32))
            .collect();
        let sub = |cx: &mut crate::ctx::Ctx, t: TyId| cx.subst(t, &shift);
        let throws = (throws != self.cx.ty.never).then(|| sub(self.cx, throws));
        let user = self.cx.scopes.get(self.module).is_some_and(|s| !s.is_std);
        Some(FnParts {
            site: user.then_some(span),
            params: params.iter().map(|t| sub(self.cx, *t)).collect(),
            ret: sub(self.cx, ret),
            throws,
            rest,
            rest_form: None,
            bounds: bounds
                .into_iter()
                .map(|bs| {
                    bs.into_iter()
                        .map(|b| Bound {
                            iface: b.iface,
                            args: b.args.iter().map(|a| sub(self.cx, *a)).collect(),
                        })
                        .collect()
                })
                .collect(),
            constraints: constraints
                .into_iter()
                .map(|c| c.map(|t| sub(self.cx, t)))
                .collect(),
        })
    }
}
