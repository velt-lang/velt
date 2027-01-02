//! `xs.splice(i, n);` as a statement: nothing takes the array of removed elements, so the call is
//! std's `[ARRAY_CUT](i, n)`, which makes none (nor one for the items, of which there are none).

use crate::body::FnCx;
use crate::hir::{self, Callee, ExprKind as H, TyKind};

use crate::body::expr::method::Resolved;

impl FnCx<'_, '_> {
    /// `h`, a checked expression whose value is dropped, with a `splice` of an array that inserts
    /// nothing as the method that only removes.
    pub(crate) fn unused_splice(&mut self, mut h: hir::Expr) -> hir::Expr {
        let H::Call {
            callee: Callee::Def(d, _),
            args,
        } = &mut h.kind
        else {
            return h;
        };
        let [recv, _, _, items] = args.as_slice() else {
            return h;
        };
        if !matches!(&items.kind, H::ArrayLit(xs) if xs.is_empty())
            || !matches!(self.cx.ty.kind(recv.ty), TyKind::Array(_))
            || !self.cx.fn_info(*d).name.ends_with("T[].splice")
        {
            return h;
        }
        let (called, ty, span) = (*d, recv.ty, h.span);
        let of_std = |r| matches!(r, Some(Resolved::Def { def, .. }) if def == called);
        if !of_std(self.resolve_method(ty, "splice")) {
            return h;
        }
        let cut = self.resolve_method(ty, velt_common::std_key!(array_cut));
        let Some(Resolved::Def { def, .. }) = cut else {
            return h;
        };
        self.fn_callable(def, "method `splice`".to_string(), span);
        *d = def;
        args.pop();
        h.ty = self.cx.ty.unit;
        h
    }
}
