//! `"k" in x` gives an `object` `x` (an `unknown` past `typeof x === "object"`) the property `k`, of
//! type `unknown`, as TypeScript's `object & Record<"k", unknown>` has it (#6527). The variable keeps
//! its type: what is known is of the field path `x.k` (`body::field_narrow`), which reads as an
//! `unknown` where the test holds, read from the value held as an `any` reads it, and as what
//! further tests of it say (`typeof x.k === "number"`). It is forgotten as any narrowing of a field
//! path is: where `x` or `x.k` is assigned.

use velt_common::Span;
use velt_syntax::ast;

use super::setters::synth;
use crate::any::Dynamic;
use crate::body::narrow::Fact;
use crate::body::{FnCx, Want};
use crate::hir::{self, LocalId, TyId, TyKind};

impl FnCx<'_, '_> {
    /// Is `t` an `object` or a `Function`, whose properties only a test tells?
    fn untold_object(&self, t: TyId) -> bool {
        matches!(
            self.cx.dynamic(t),
            Some(Dynamic::Object | Dynamic::Function)
        )
    }

    fn unknown_ty(&mut self) -> Option<TyId> {
        let unknown = self.cx.any?.unknown;
        Some(self.cx.ty.intern(TyKind::Dyn(unknown, vec![])))
    }

    /// The facts of `"name" in x` where it holds; `None` unless `x` is a variable or a field path of
    /// type `object`.
    pub(super) fn object_key_facts(
        &mut self,
        x: &ast::Expr,
        name: &str,
        span: Span,
    ) -> Option<Vec<Fact>> {
        let t = self.peek_ty(x)?;
        if !self.untold_object(t) {
            return None;
        }
        let prop = ast::Ident {
            name: name.to_string(),
            span,
        };
        let path = ast::ExprKind::Member {
            object: Box::new(x.clone()),
            prop,
            optional: false,
        };
        let token = self.field_token(&synth(path, span));
        let unknown = self.unknown_ty()?;
        Some(token.map(|t| Fact::Class(t, unknown)).into_iter().collect())
    }

    /// The type of the property at the end of `path` of `root`, an object of type `t`, where a test
    /// said it has it.
    pub(in crate::body) fn told_key_ty(
        &mut self,
        t: TyId,
        root: LocalId,
        path: &[String],
    ) -> Option<TyId> {
        if !self.untold_object(t) {
            return None;
        }
        let token = self.find_token(root, path)?;
        self.narrowed_class(token)?;
        self.unknown_ty()
    }

    /// `object.prop` where a test said the `object` has it (module docs), as an `unknown`, or as what
    /// further tests say; `None` for any other read.
    pub(crate) fn told_key_member(
        &mut self,
        object: &ast::Expr,
        prop: &ast::Ident,
        want: Want,
        span: Span,
    ) -> Option<hir::Expr> {
        if want == Want::BorrowMut || self.f.field_tokens.is_empty() {
            return None;
        }
        let (root, path) = self.member_path(object, prop, false)?;
        let token = self.find_token(root, &path)?;
        self.narrowed_class(token)?;
        let t = self.peek_ty(object)?;
        if !self.untold_object(t) {
            return None;
        }
        let any = self.any_ty()?;
        let unknown = self.unknown_ty()?;
        let obj = self.expr(object, None, Want::Borrow);
        let boxed = match self.coerce_dynamic(obj, any, true) {
            Ok(h) | Err(h) => h,
        };
        let read = match self.dynamic_get(boxed, &prop.name, want, span) {
            Ok(read) => read,
            Err(_) => return Some(self.error_expr(span)),
        };
        let h = match self.coerce_dynamic(read, unknown, false) {
            Ok(h) | Err(h) => h,
        };
        Some(self.narrowed_field(object, prop, h, want, None))
    }
}
