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
//!   (`const rest = { ...#d };`, then the named keys deleted from it by `[RECORD_TAKE_FRESH]`, all
//!   in one step where it is a shaped record, without what a walk under way needs: no one else
//!   holds the copy yet), also a `Record<string, V>`;
//! - a value of a type parameter bounded by a type with fields: an `Omit<T, "children">` with the
//!   fields each instantiation has ([`FnCx::parameter_rest`]).
//!
//! Any other type (an interface with methods, a record with a closed key
//! type) is an error saying it is not supported yet, and so is a class instance with a
//! TypeScript `private` field the pattern doesn't take: JS copies it into the rest, while the
//! rest's type has no such field.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast::{self, Expr, ExprKind as E, Pattern, PatternKind as P, VarKind};

use super::pattern::BindCtx;
use super::pattern_defaults::{ident, mk, pat};
use super::places::set_place_mode;
use super::{FnCx, Want};
use crate::hir::{self, StmtKind as S, TyKind, UseMode};

/// What is known of the spread of an object literal, or of an element, while it is checked.
#[derive(Default)]
pub(crate) struct SpreadRead {
    /// The keys it leaves out, those an object pattern took before its `...rest`: a proxy's traps
    /// don't run for them.
    pub taken: Vec<String>,
    /// Is the literal being checked such a `...rest`? It leaves fields out on purpose.
    pub rest: bool,
    /// The source just read, where its type has no field for the plan to name it by but its objects
    /// may keep other keys (`FnCx::plan_sources`).
    pub fieldless: Option<hir::Expr>,
    /// The source just read, to read again, and what says that it is there where it may be missing.
    pub base: Option<(hir::Expr, Option<hir::Expr>)>,
}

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
        if self.partial_object_ty(ty).is_some() {
            let value = self.expr(tmp, None, Want::Borrow);
            let value = self.partial_own(value);
            let name = ast::Ident {
                name: format!("#d{}", self.f.locals.len()),
                span,
            };
            self.hidden_local(name.clone(), value, false, out);
            return self.object_rest_decl(kind, rest, taken, &mk(E::Ident(name), span), out);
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
            // what a walk under way needs (`[RECORD_TAKE_FRESH]`).
            let writes_at = self.cx.object_copies.record_writes.len();
            if !taken.is_empty() {
                let obj = self.expr(&mk(E::Ident(rest.clone()), span), None, Want::Borrow);
                let call = self.record_take_keys(obj, taken, span);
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
            if self.parameter_rest(kind, rest, taken, (tmp, ty), out) {
                return;
            }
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
        let Some(mut fields) = self.cx.object_fields("...rest", ty, None, span) else {
            return self.declare_rest(kind, rest, err, None, out);
        };
        self.cx.add_protected_fields(ty, &mut fields);
        fields.retain(|f| !taken.contains(&f.name));
        let rest_ty = self.cx.anon_type_with(&fields, self.module);
        let copy = mk(E::Object(vec![ast::ObjectProp::Spread(tmp.clone())]), span);
        self.spread_read.taken = taken.to_vec();
        self.spread_read.rest = true;
        let init = self.expr_coerce(&copy, rest_ty, Want::Move);
        self.spread_read.taken.clear();
        self.spread_read.rest = false;
        self.declare_rest(kind, rest, rest_ty, Some(init), out);
    }

    /// `...rest` of `tmp`, a value of a type parameter `T` bounded by a type with fields or a class, or the
    /// rest of one: an `Omit<T, "kind">` with the fields each instantiation has
    /// (`Intrinsic::SpreadObject`, `Ctx::reduce_rest`). False, with nothing done, for any other.
    fn parameter_rest(
        &mut self,
        kind: VarKind,
        rest: &ast::Ident,
        taken: &[String],
        (tmp, ty): (&Expr, hir::TyId),
        out: &mut Vec<hir::Stmt>,
    ) -> bool {
        let span = rest.span;
        // (No place: a field of the bound that `T` lacks is nothing to omit, and no mistake.)
        let form = |kind| ast::TypeExpr {
            kind,
            span: Span::DUMMY,
        };
        let named = |name: &str, args| {
            let path = vec![ident(name, Span::DUMMY)];
            form(ast::TypeExprKind::Named { path, args })
        };
        let whole = match self.cx.ty.kind(ty).clone() {
            TyKind::Param(p) if self.bound_has_fields(p) => {
                self.env.params.get(p as usize).map(|n| named(n, vec![]))
            }
            TyKind::Op(hir::TyOp::Inline(f), args) if self.is_rest_form(f) => {
                self.cx.inline_form_in(f, &args, &self.env.params)
            }
            _ => None,
        };
        // (A program's own `Omit` is another type.)
        let (Some(whole), None) = (whole, self.cx.lookup_item(self.module, "Omit")) else {
            return false;
        };
        let mut keys: Vec<ast::TypeExpr> = (taken.iter())
            .map(|k| {
                let (lit, negative) = (ast::Lit::Str(k.clone()), false);
                form(ast::TypeExprKind::Literal(ast::SignedLit { lit, negative }))
            })
            .collect();
        let keys = match keys.len() {
            0 => named("never", vec![]),
            1 => keys.remove(0),
            _ => form(ast::TypeExprKind::Union(keys)),
        };
        let env = self.env.clone();
        let rest_ty = (self.cx).resolve_type(&named("Omit", vec![whole, keys]), &env);
        if let TyKind::Op(hir::TyOp::Inline(i), _) = *self.cx.ty.kind(rest_ty) {
            self.cx.rest_form(i);
        }
        let mut value = self.expr(tmp, None, Want::Borrow);
        set_place_mode(&mut value, UseMode::Borrow);
        let unit = self.cx.ty.unit;
        self.requirement(
            vec![ty, rest_ty, unit, unit, unit],
            (rest_ty, rest_ty, span),
        );
        let init = self.mk(
            hir::ExprKind::Call {
                callee: hir::Callee::Intrinsic(hir::Intrinsic::SpreadObject),
                args: vec![value],
            },
            rest_ty,
            span,
        );
        self.declare_rest(kind, rest, rest_ty, Some(init), out);
        true
    }

    /// Is type parameter `p` bounded by a type with fields, or by a class?
    fn bound_has_fields(&mut self, p: u32) -> bool {
        let class = self.cx.constraint_of(p);
        self.bounds.get(p as usize).is_some_and(|b| !b.is_empty())
            || class.is_some_and(|c| self.cx.class_of(c).is_some())
    }

    /// Is form `f` the type of such a rest, or an `Omit` written so?
    pub(super) fn is_rest_form(&self, f: u32) -> bool {
        matches!(&self.cx.type_level.inline.form_ty(f).kind,
            ast::TypeExprKind::Named { path, .. } if path.len() == 1 && path[0].name == "Omit")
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
            kind: S::LetPat {
                pat: Box::new(pat),
                init: Box::new(init),
            },
            span,
        });
    }
}
