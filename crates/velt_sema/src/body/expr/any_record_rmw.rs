//! `r[k] op= v`, `r.name++` and `--r.name` on an open record of `any` (`Record<string, any>`):
//! as on a member of an `any` (`dynamic_rmw`), the key's value, `undefined` for a missing key,
//! is combined as JavaScript does it and the result written back. The record and the key are
//! evaluated once, before the right-hand side:
//!
//! ```text
//! { let <object> = …; let <key> = …;   // an object that is not a place, or one the key or the
//!                                      // value may put another in the place of; a key that is
//!                                      // no literal
//!   let <new> = r[<key>] op v;
//!   r[<key>] = <new>;
//!   <new> }                            // the value, where one is wanted; of `r[k]++` the old one
//! ```

use velt_common::Span;
use velt_syntax::ast;

use super::assign_paths::{is_literal, is_pure_value};
use super::dynamic_arith::DynRmw;
use super::record::{record_parts, RecordKey};
use super::setters::synth;
use crate::any::Dynamic;
use crate::body::{FnCx, Want};
use crate::hir;

const KEY: &str = "<record key>";
const NEW: &str = "<record new>";

impl FnCx<'_, '_> {
    /// `rmw` on `target`, a key of the checked record `obj`. `Err(obj)`: not a key of an open
    /// record of `any`.
    pub(super) fn any_record_rmw(
        &mut self,
        obj: hir::Expr,
        target: &ast::Expr,
        rmw: DynRmw<'_>,
        as_value: bool,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let (object, key) = record_parts(target);
        let open = match self.record_args(obj.ty) {
            Some((k, v)) => {
                self.cx.dynamic(v) == Some(Dynamic::Any)
                    && self.record_keys(k).is_none()
                    && !self.record_view_key(obj.ty, &key)
            }
            None => false,
        };
        if !open {
            return Err(obj);
        }
        if !self.require_mutable(&obj, "assign to a key of") {
            if let DynRmw::Assign(_, value) = rmw {
                self.check_args_loose(std::slice::from_ref(value));
            }
            return Ok(self.error_expr(span));
        }
        let mut stmts = vec![];
        self.push_scope();
        let mut obj = obj;
        let fixed = match (&key, &rmw) {
            (RecordKey::Index(e) | RecordKey::Computed(e), _) if !is_pure_value(e) => false,
            (_, DynRmw::Assign(_, value)) => is_pure_value(value),
            _ => true,
        };
        match fixed {
            true => self.hoist_object(&mut obj, &mut stmts),
            false => self.hoist_held_object(&mut obj, &mut stmts),
        }
        let ident = |name: &str| {
            let name = name.to_string();
            synth(ast::ExprKind::Ident(ast::Ident { name, span }), span)
        };
        let (key_ref, new_ref) = (ident(KEY), ident(NEW));
        let key = match key {
            RecordKey::Index(e) | RecordKey::Computed(e) if !is_literal(e) => {
                let h = self.expr(e, None, Want::Borrow);
                self.bind_temp(KEY, h, &mut stmts);
                RecordKey::Index(&key_ref)
            }
            key => key,
        };
        let cur = self.record_read(obj.clone(), key, span);
        let cur = self.collapse_dynamic_option(cur);
        let (new, value) = match self.dynamic_rmw_value(cur, rmw, &mut stmts, span) {
            Ok(v) => v,
            Err(v) => {
                self.pop_scope();
                return Ok(match v {
                    Some(v) => self.bottom_after(stmts, v, span),
                    None => self.error_expr(span),
                });
            }
        };
        let ty = new.ty;
        let new = self.bind_temp(NEW, new, &mut stmts);
        let set = self.record_assign(obj, object, key, None, target, &new_ref, span);
        stmts.push(hir::Stmt {
            kind: hir::StmtKind::Expr(set),
            span,
        });
        let value = as_value.then(|| match value {
            Some(v) => v,
            None => self.read_temp(new, ty, span),
        });
        self.pop_scope();
        Ok(self.asserted_block(stmts, value, span))
    }
}
