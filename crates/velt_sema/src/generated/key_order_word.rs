//! `__keyOrder(v)` in generated code (docs/internals/design/source-generators.md "Access and
//! scope"): the key order word of the struct or object value `v`, whose type's objects each list
//! their keys in an order of their own (the model's `Type.perObject`; `crate::key_order`, #1593).
//! A generated writer, such as `JSON.stringify`'s, loops over it to write the keys in the order
//! `Object.keys` lists them: the low 4 bits hold the number of fields, nibble `k` (bits
//! `4 + 4k`) the index of the field of the `k`-th key in the model's `Type.fields`.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir::{self, AdtKind, TyKind};

/// The name of the form.
pub const KEY_ORDER: &str = "__keyOrder";

impl FnCx<'_, '_> {
    /// `__keyOrder(v)` checked: `Intrinsic::KeyOrderWord` of `v`, borrowed.
    pub(crate) fn generated_key_order(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Expr],
        span: Span,
    ) -> Option<hir::Expr> {
        let ast::ExprKind::Ident(id) = &callee.kind else {
            return None;
        };
        if id.name != KEY_ORDER || !self.cx.in_generated_file(callee.span) {
            return None;
        }
        let [arg] = args else {
            self.cx.err(
                format!("`{KEY_ORDER}` takes one struct or object value"),
                span,
            );
            return Some(self.error_expr(span));
        };
        let x = self.expr(arg, None, crate::body::Want::Borrow);
        let object = match self.cx.ty.kind(x.ty) {
            TyKind::Adt(d, _) => self.cx.adt(*d).is_some_and(|a| a.kind != AdtKind::Class),
            _ => false,
        };
        if !object {
            let tn = self.cx.display(x.ty);
            let msg = format!("`{KEY_ORDER}` takes a struct or object value, not `{tn}`");
            self.cx.err(msg, arg.span);
            return Some(self.error_expr(span));
        }
        let u64_ = self.cx.ty.u64;
        Some(self.intrinsic(hir::Intrinsic::KeyOrderWord, vec![x], u64_, span))
    }
}
