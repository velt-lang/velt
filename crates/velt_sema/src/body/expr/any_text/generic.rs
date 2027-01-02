//! Text operations whose choice of conversion depends on the type arguments.

use crate::body::FnCx;
use crate::hir::{self, ExprKind as H, Intrinsic, TyId, TyKind};
use crate::hook_calls::{self as hooks, ty, HookTy};

impl FnCx<'_, '_> {
    /// A parameter `T` or a union such as `T | string | null` can contain an
    /// `any` at a particular call. A generic class containing a field of type
    /// `T` still has the text of the class.
    pub(super) fn param_or_member(&mut self, t: TyId) -> bool {
        // Nested arrays join their elements too, at every depth.
        let mut t = self.without_nothing(t);
        while let TyKind::Array(elem) = *self.cx.ty.kind(t) {
            t = self.without_nothing(elem);
        }
        match self.cx.ty.kind(t) {
            TyKind::Param(_) => true,
            TyKind::Adt(_, args) if !args.is_empty() => {
                self.cx.union_members(t).is_some_and(|ms| {
                    ms.iter()
                        .any(|&m| matches!(self.cx.ty.kind(m), TyKind::Param(_)))
                })
            }
            _ => false,
        }
    }

    /// For an array of such elements, select the same hook as `dynamic_list_join`
    /// at a dynamic instantiation. Reuse the checked receiver and separator (including
    /// the default argument). The condition is constant and only one call runs.
    pub(crate) fn param_list_text(&mut self, call: hir::Expr) -> hir::Expr {
        let H::Call { args, .. } = &call.kind else {
            return call;
        };
        let Some(list) = args.first() else {
            return call;
        };
        let TyKind::Array(elem) = *self.cx.ty.kind(list.ty) else {
            return call;
        };
        if call.ty != self.cx.ty.str_ || !self.writes_dynamic_text() || !self.param_or_member(elem)
        {
            return call;
        }
        let Some(any) = self.any_ty() else {
            return call;
        };
        let (span, str_) = (call.span, self.cx.ty.str_);
        let sep = match args.as_slice() {
            [_, sep] if sep.ty == str_ => sep.clone(),
            [_] => self.mk(H::Lit(hir::Lit::Str(",".into())), str_, span),
            _ => return call,
        };
        self.note_dyn_members();
        let probe = self.intrinsic(Intrinsic::NullAs, vec![], list.ty, span);
        let cond = self.intrinsic(Intrinsic::HoldsDynamic, vec![probe], self.cx.ty.bool_, span);
        let value = self.share_if_place(list.clone());
        let value = self.coerce(value, any);
        let site = self.text_site(span);
        let then = hooks::any_join(ty::Any::of(value), ty::Str::of(sep), ty::Str::of(site))
            .emit(self, str_, span);
        let kind = H::If {
            cond: Box::new(cond),
            then: Box::new(then),
            els: Box::new(call),
        };
        self.mk(kind, str_, span)
    }
}
