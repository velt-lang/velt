//! `...rest` in object patterns (`const { children, ...rest } = props;`, also in parameters and
//! nested patterns). A declaration whose pattern has one is taken apart through a hidden
//! temporary, as one with defaults is (`pattern_defaults.rs`); after the named keys, the rest is
//! the object of the temporary's other own properties, in the temporary's order, as in
//! JavaScript:
//!
//! - an object type, an interface of fields or a class instance: the anonymous object type of
//!   the other public fields (TypeScript's `Omit<T, "children">`; a class instance's methods and
//!   getters live on its prototype, so the rest has none), filled by the spread `{ ...#d }`,
//!   which copies an optional field only while it is present;
//! - a `Record<string, V>`: a copy of the record without the named keys
//!   (`const rest = { ...#d };`, then each named key deleted from it by `[RECORD_DELETE_FRESH]`,
//!   which skips what a walk under way needs: no one else holds the copy yet), also a
//!   `Record<string, V>`.
//!
//! Any other type (a type parameter, an interface with methods, a record with a closed key
//! type) is an error saying it is not supported yet, and so is a class instance with a
//! TypeScript `private` field the pattern doesn't take: JS copies it into the rest, while the
//! rest's type has no such field.

use velt_common::Diagnostic;
use velt_syntax::ast::{self, Expr, ExprKind as E, Pattern, PatternKind as P, VarKind};

use super::pattern::BindCtx;
use super::pattern_defaults::{ident, mk, pat};
use super::{FnCx, Want};
use crate::hir::{self, StmtKind as S, TyKind};

/// Does `p` contain an object pattern with `...rest`?
pub(super) fn has_object_rest(p: &Pattern) -> bool {
    match &p.kind {
        P::Object { fields, rest } => {
            rest.is_some() || fields.iter().any(|(_, f)| has_object_rest(f))
        }
        P::Array { elems, .. } => elems.iter().any(has_object_rest),
        P::Default { pattern, .. } => has_object_rest(pattern),
        P::Ident(_) | P::Wildcard => false,
    }
}

impl FnCx<'_, '_> {
    /// `kind rest = <tmp without the keys taken>;` (see the module docs).
    pub(super) fn object_rest_decl(
        &mut self,
        kind: VarKind,
        rest: &ast::Ident,
        taken: &[String],
        tmp: &Expr,
        out: &mut Vec<hir::Stmt>,
    ) {
        let span = rest.span;
        let err = self.cx.ty.error;
        let Some(ty) = self.temp_ty(tmp) else {
            return self.declare_rest(kind, rest, err, None, out);
        };
        if self.cx.ty.is_bottom(ty) {
            return self.declare_rest(kind, rest, err, None, out);
        }
        if let Some((k, _)) = self.record_args(ty) {
            if !matches!(self.cx.ty.kind(k), TyKind::Str) {
                let tn = self.cx.display(ty);
                self.cx.error(
                    Diagnostic::error(
                        format!("`...rest` of a record with a closed key type (`{tn}`) is not supported yet"),
                        span,
                    )
                    .with_note("read the other keys by name, or type the value `Record<string, V>`"),
                );
                return self.declare_rest(kind, rest, err, None, out);
            }
            let copy = mk(E::Object(vec![ast::ObjectProp::Spread(tmp.clone())]), span);
            let v = ast::VarDecl {
                kind,
                pattern: pat(P::Ident(rest.clone()), span),
                ty: None,
                init: Some(copy),
                span,
                c_const: false,
                c_global: None,
            };
            self.var_decl(&v, span, out);
            // Deleting the taken keys from the new copy is no write to a record anyone else
            // holds (`crate::object_copies`), and the deletes hold no code of the program's. No
            // one else holds the copy and no walk has started on it yet, so the deletes skip
            // what a walk under way needs (`[RECORD_DELETE_FRESH]`).
            let writes_at = self.cx.object_copies.record_writes.len();
            for key in taken {
                let obj = self.expr(&mk(E::Ident(rest.clone()), span), None, Want::Borrow);
                let key = mk(E::Lit(ast::Lit::Str(key.clone())), span);
                let method = velt_common::std_key!(record_delete_fresh);
                let call = self.record_call(obj, method, std::slice::from_ref(&key), span);
                out.push(hir::Stmt {
                    kind: S::Expr(call),
                    span,
                });
            }
            self.cx.object_copies.record_writes.truncate(writes_at);
            return;
        }
        let object = match self.cx.ty.kind(ty) {
            TyKind::Adt(d, _) => self.cx.adt(*d).is_some(),
            _ => false,
        };
        if !object {
            let tn = self.cx.display(ty);
            self.cx.error(
                Diagnostic::error(
                    format!("`...rest` of a value of type `{tn}` is not supported yet"),
                    span,
                )
                .with_note("`...rest` takes the rest of an object type, an interface of fields, a class instance or a `Record<string, V>`"),
            );
            return self.declare_rest(kind, rest, err, None, out);
        }
        let class = self.cx.class_of(ty).is_some();
        if class && self.cx.object_copies.left_out.has_own(span) {
            // The program shows the rest: the fields its type doesn't have come with a copy
            // (`expr/spread_class.rs`).
            let copy = mk(E::Object(vec![ast::ObjectProp::Spread(tmp.clone())]), span);
            let copy = self.expr(&copy, None, Want::Move);
            let name = format!("<copy@{}:{}>", span.lo, self.f.locals.len());
            self.hidden_local(ident(&name, span), copy, false, out);
            let copy = mk(E::Ident(ident(&name, span)), span);
            return self.object_rest_decl(kind, rest, taken, &copy, out);
        }
        // In a program that doesn't compile with such copies.
        let left_out = &self.cx.object_copies.left_out;
        let hidden = match left_out.is_off() {
            true => self.ts_private_field(ty, taken),
            false => None,
        };
        if let Some(name) = hidden {
            let tn = self.cx.display(ty);
            self.cx.error(
                Diagnostic::error(
                    format!("`...rest` of a class instance with `private` fields (`{tn}`) is not supported yet"),
                    span,
                )
                .with_note(format!(
                    "JavaScript copies `{name}` into the rest, but TypeScript leaves it out of the rest's type, which Velt cannot express yet"
                ))
                .with_note("take the fields you need by name, or make them public"),
            );
            return self.declare_rest(kind, rest, err, None, out);
        }
        let Some(mut fields) = self.cx.object_fields("...rest", ty, None, span) else {
            return self.declare_rest(kind, rest, err, None, out);
        };
        self.cx.add_protected_fields(ty, &mut fields);
        fields.retain(|f| !taken.contains(&f.name));
        let rest_ty = self.cx.anon_type_with(&fields, self.module);
        if class {
            self.note_copied_less((&[Some(ty)], taken), rest_ty, span);
        }
        let copy = mk(E::Object(vec![ast::ObjectProp::Spread(tmp.clone())]), span);
        self.rest_taken = taken.to_vec();
        let init = self.expr_coerce(&copy, rest_ty, Want::Move);
        self.rest_taken.clear();
        self.declare_rest(kind, rest, rest_ty, Some(init), out);
    }

    /// A TypeScript `private` field of class instance type `ty` that the pattern doesn't take
    /// (`#private` fields are not own properties in the JS sense the rest copies: they stay
    /// out, as in JS).
    fn ts_private_field(&self, ty: hir::TyId, taken: &[String]) -> Option<String> {
        let TyKind::Adt(d, _) = self.cx.ty.kind(ty) else {
            return None;
        };
        self.cx
            .adt(*d)?
            .fields
            .iter()
            .find(|f| {
                f.private_to.is_some() && !f.name.starts_with('#') && !taken.contains(&f.name)
            })
            .map(|f| f.name.clone())
    }

    /// `kind rest = init;` with `rest` of type `ty` (`init` absent after an error).
    fn declare_rest(
        &mut self,
        kind: VarKind,
        rest: &ast::Ident,
        ty: hir::TyId,
        init: Option<hir::Expr>,
        out: &mut Vec<hir::Stmt>,
    ) {
        let span = rest.span;
        let init = init.unwrap_or_else(|| self.error_expr(span));
        let ctx = BindCtx::Let {
            mutable: kind == VarKind::Let,
            place: false,
        };
        let p = pat(P::Ident(ident(&rest.name, span)), span);
        let pat = self.pattern(&p, ty, ctx);
        out.push(hir::Stmt {
            kind: S::LetPat { pat, init },
            span,
        });
    }
}
