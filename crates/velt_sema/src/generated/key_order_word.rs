//! `__keyOrder(v)` in generated code (docs/internals/design/source-generators.md "Access and
//! scope"): the key order word of the struct or object value `v`, whose type's objects each list
//! their keys in an order of their own (the model's `Type.perObject`; `crate::key_order`, #1593).
//! A generated writer, such as `JSON.stringify`'s, loops over it to write the keys in the order
//! `Object.keys` lists them: the low 4 bits hold the number of fields, nibble `k` (bits
//! `4 + 4k`) the index of the field of the `k`-th key in the model's `Type.fields`.
//!
//! `__keyOrder(v, k)` is the index of the field of `v`'s `k`-th key, the number of its fields
//! past the last: also of a class value whose objects carry their own order (a class with a
//! field it only declares, `key_order::ordered_classes`), whose word is of another kind and
//! whose fields may be more than a word's nibbles hold.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir::{self, AdtKind, TyKind};

/// The name of the form.
pub const KEY_ORDER: &str = "__keyOrder";

/// The name of the form that sets the word (`__setKeyOrder(v, w)`): `JSON.parse<T>`'s reader
/// gives an object it built the order of the text's keys.
pub const SET_KEY_ORDER: &str = "__setKeyOrder";

impl FnCx<'_, '_> {
    /// `__keyOrder(v)` checked: `Intrinsic::KeyOrderWord` of `v`, borrowed; `__keyOrder(v, k)`:
    /// of `v` and the `u64` `k`.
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
        let (arg, at) = match args {
            [arg] => (arg, None),
            [arg, k] => (arg, Some(k)),
            _ => {
                self.cx.err(
                    format!("`{KEY_ORDER}` takes a struct or object value, and a key's position"),
                    span,
                );
                return Some(self.error_expr(span));
            }
        };
        let x = self.expr(arg, None, crate::body::Want::Borrow);
        let object = match self.cx.ty.kind(x.ty).clone() {
            TyKind::Adt(d, _) => {
                self.cx.adt(d).is_some_and(|a| a.kind != AdtKind::Class)
                    || (at.is_some() && crate::key_order::ordered_classes_in(self.cx).contains(&d))
            }
            _ => false,
        };
        if !object {
            let tn = self.cx.display(x.ty);
            let msg = match at {
                None => format!("`{KEY_ORDER}` takes a struct or object value, not `{tn}`"),
                Some(_) => format!(
                    "`{KEY_ORDER}` takes a struct or object value, or a class value with its own \
                     key order, not `{tn}`"
                ),
            };
            self.cx.err(msg, arg.span);
            return Some(self.error_expr(span));
        }
        let u64_ = self.cx.ty.u64;
        let mut args = vec![x];
        if let Some(k) = at {
            args.push(self.expr(k, Some(u64_), crate::body::Want::Move));
        }
        Some(self.intrinsic(hir::Intrinsic::KeyOrderWord, args, u64_, span))
    }

    /// `__setKeyOrder(v, w)` checked: `Intrinsic::KeyOrderSet` of `v`, borrowed, and the `u64`
    /// `w`.
    pub(crate) fn generated_set_key_order(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Expr],
        span: Span,
    ) -> Option<hir::Expr> {
        let ast::ExprKind::Ident(id) = &callee.kind else {
            return None;
        };
        if id.name != SET_KEY_ORDER || !self.cx.in_generated_file(callee.span) {
            return None;
        }
        let [arg, word] = args else {
            self.cx.err(
                format!("`{SET_KEY_ORDER}` takes a struct or object value and a `u64` word"),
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
            let msg = format!("`{SET_KEY_ORDER}` takes a struct or object value, not `{tn}`");
            self.cx.err(msg, arg.span);
            return Some(self.error_expr(span));
        }
        let u64_ = self.cx.ty.u64;
        let w = self.expr(word, Some(u64_), crate::body::Want::Move);
        let unit = self.cx.ty.unit;
        Some(self.intrinsic(hir::Intrinsic::KeyOrderSet, vec![x, w], unit, span))
    }
}
