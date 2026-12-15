//! `Object.defineProperty(x, key, { value, … })` of a value held as `object` or `any` (#2554;
//! sigx's `Object.defineProperty(result as object, "dispose", { value, enumerable: false })`):
//! JavaScript adds the property to the object, whose Velt type may not declare it. The call is
//! std's `addedDefine(x, key, value, enumerable, writable, configurable, given)`
//! (std/lang/hooks/added_props.velt, rt_abi.md "Added properties"), with `x` as its result. A
//! field the object's type declares gets the value; another key is kept in std's table of added
//! properties, which the `any` slots of object types read (velt_vir `any_added_props.rs`), so
//! `x.key`, `x.key = v`, `key in x` and a conversion to a type with a field `key` find it.

use velt_common::std_hooks::{hook_index as ix, HOOKS};
use velt_common::Span;
use velt_syntax::ast;

use super::in_keys::InKey;
use crate::body::{FnCx, Want};
use crate::hir::{self, ExprKind as H};

impl FnCx<'_, '_> {
    /// `Object.defineProperty(x, key, descriptor)` with `x` of a dynamic type (module docs), or
    /// `None` for another `x`.
    pub(super) fn any_define_property(
        &mut self,
        args: &[ast::Expr],
        span: Span,
    ) -> Option<hir::Expr> {
        let [o, key, desc] = args else {
            return None;
        };
        // `globalThis`'s properties are its variables (`crate::global_this`).
        if matches!(&super::object_builtins::strip_parens(o).kind, ast::ExprKind::Ident(i) if i.name == "globalThis")
        {
            return None;
        }
        let ot = self.trial_type(o)?;
        self.cx.dynamic(ot)?;
        let any = self.any_ty()?;
        let Some(d) = self.descriptor(desc) else {
            self.check_args_loose(args);
            return Some(self.error_expr(span));
        };
        let Some(value) = d.value else {
            self.cx.err(
                "`Object.defineProperty` of an `object` or `any` value without a `value` is not supported yet",
                desc.span,
            );
            self.check_args_loose(args);
            return Some(self.error_expr(span));
        };
        let Some(f) = self.cx.hook_fn(&HOOKS[ix::added_define], span) else {
            self.check_args_loose(args);
            return Some(self.error_expr(span));
        };
        // Node lists an enumerable property in `Object.keys`, printing and JSON, which read an
        // object's fixed shape in Velt.
        if d.enumerable == Some(true) {
            self.not_yet(
                "`Object.defineProperty` of an enumerable property on an `object` or `any` value is not supported yet",
                desc.span,
                "Velt keeps a property its type doesn't declare apart from the object's fields, where `Object.keys`, printing and `JSON.stringify` don't see it: leave `enumerable` out (it is `false` by default)",
            );
            self.check_args_loose(args);
            return Some(self.error_expr(span));
        }
        // Not enumerable: a field of that name, which Velt lists, may stand for it
        // (`object_copies::added_hidden` refuses where that would show).
        let ast::ExprKind::Lit(ast::Lit::Str(k)) = &super::object_builtins::strip_parens(key).kind
        else {
            self.cx.err(
                "`Object.defineProperty` of an `object` or `any` value with a key known only at run time is not supported yet: write the key as a string literal",
                key.span,
            );
            self.check_args_loose(args);
            return Some(self.error_expr(span));
        };
        if !self.cx.added_hidden.contains(k) {
            self.cx.added_hidden.push(k.clone());
        }
        self.cx.added_props = true;
        // In JavaScript's order: the object, the key, then the descriptor's value.
        let mut lets = vec![];
        let x = self.expr(o, None, Want::Borrow);
        let x = self.temp("<define>", x, &mut lets);
        let str_ = self.cx.ty.str_;
        let k = self.expr(key, Some(str_), Want::Borrow);
        let k = self.coerce(k, str_);
        let k = self.temp("<define key>", k, &mut lets);
        let v = self.expr(value, Some(any), Want::Move);
        let v = self.coerce(v, any);
        let held = self.share_if_place(x.clone());
        let held = self.coerce(held, any);
        let attrs = [d.enumerable, d.writable, d.configurable];
        // Which attributes the descriptor names (the hook's `given`): one defined again keeps
        // those it leaves out, and Node compares only those it names.
        let given = attrs
            .iter()
            .enumerate()
            .filter(|(_, b)| b.is_some())
            .fold(0u128, |m, (i, _)| m | (1 << i));
        let flags = attrs.map(|b| self.bool_lit_at(b.unwrap_or(false), desc.span));
        let mut call_args = vec![held, k, v];
        call_args.extend(flags);
        let i64_ = self.cx.ty.i64;
        call_args.push(self.mk(H::Lit(hir::Lit::Int(given)), i64_, desc.span));
        let call = H::Call {
            callee: hir::Callee::Def(f, vec![]),
            args: call_args,
        };
        let call = self.mk(call, self.cx.ty.unit, span);
        lets.push(hir::Stmt {
            span,
            kind: hir::StmtKind::Expr(call),
        });
        Some(self.with_lets(lets, x))
    }

    /// May a value of the program's object type or class `t` have the property `key` added
    /// while the program runs: does the program give `Object.defineProperty` that key?
    pub(super) fn may_be_added(&mut self, t: hir::TyId, key: &InKey) -> bool {
        let InKey::Str(k) = key else {
            return false;
        };
        if !self.cx.objects.brands.added.iter().any(|a| a == k) {
            return false;
        }
        match self.cx.ty.kind(t) {
            hir::TyKind::Adt(d, _) => {
                (self.cx.adt(*d)).is_some_and(|a| !self.cx.scopes[a.module].is_std)
            }
            _ => false,
        }
    }

    /// `key in obj` of a property the object's type doesn't declare and `defineProperty` may
    /// add: asked of the object held as `any` (`Intrinsic::AnyHas`, whose slot reads std's
    /// table of added properties).
    pub(super) fn added_in(&mut self, obj: hir::Expr, key: &str, span: Span) -> hir::Expr {
        let Some(any) = self.any_ty() else {
            return self.bool_lit_at(false, span);
        };
        let held = self.share_if_place(obj);
        let held = self.coerce(held, any);
        let k = self.str_lit(key, span);
        self.any_has(held, k, span, span)
    }
}
