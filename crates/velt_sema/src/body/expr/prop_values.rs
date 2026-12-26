//! The value of one property of an object literal, checked against the type its field, slot or
//! record value expects.

use velt_syntax::ast;

use crate::body::{FnCx, Want};
use crate::hir::{self, TyId, TyKind};

impl FnCx<'_, '_> {
    /// The value of field `name` of an object literal of its own type. Converted to an `any`
    /// or `unknown` (`dynamic`: `const u: unknown = { a: null }`), a `null` field (TypeScript's
    /// type `null`) is an `any` holding `null`, and so is one in a nested object or array
    /// literal (`{ b: { c: null } }`, `{ a: [null, 1] }`). A conditional, `&&`, `||` or `??`
    /// with an `any` value is an `any` there too (`{ q: c ? 1 : a.q }`, `any_join`), and so is an
    /// array whose elements are written through the property (`written_literals.rs`).
    pub(super) fn anon_prop_value(
        &mut self,
        name: &ast::Ident,
        value: Option<&ast::Expr>,
        dynamic: bool,
    ) -> hir::Expr {
        // One that gets a value of another type through a type the object is seen at.
        let opened = dynamic && self.opened_field(name.span);
        let hinted = opened
            || value.is_some_and(|v| {
                dynamic && (super::any_hints::dynamic_hinted(v) || self.holds_written_literal(v))
            });
        let any = match hinted {
            true => self.any_ty(),
            false => None,
        };
        // `{ value: null }` with nothing expected: TypeScript types the property `null`, and a
        // later write of another value is its error. The same object converted to another type
        // (`init as unknown as Ctx`, sigx's component context) is written through that type,
        // which Node allows: so the field is an `any` holding `null`, which takes it.
        let null = value.is_some_and(|v| crate::body::narrow::nothing_word(v) == Some("null"));
        // `{ signal: signal }` of a generic function: the field has its type, as `typeof signal`
        // (`crate::typeof_generic`), else (no type from its declaration) an `any`, as for
        // `typeof signal` (`Ctx::resolve_field_type`).
        let generic = match value.map(|v| &v.kind) {
            Some(ast::ExprKind::Ident(id)) => self.names_generic_fn(id),
            None => self.names_generic_fn(name),
            _ => None,
        };
        let any = match generic {
            Some(d) => match self.cx.generic_query_type(d, name.span) {
                Some(t) => Some(t),
                None => self.any_ty(),
            },
            None => any,
        };
        let any = match null && any.is_none() {
            true => self.any_ty(),
            false => any,
        };
        // `{ t: "b" } as const`, and `{ t: [1, "b"] } as const`.
        let any = match (any, value) {
            (None, Some(v)) if self.in_as_const => {
                (self.kept_literal(v)).or_else(|| self.as_const_tuple_ty(v))
            }
            _ => any,
        };
        // `{ m: a }` (or `{ a }`) of a value of widening literals: a `string` field, unless
        // under `as const`.
        let h = self.prop_value(name, value, any, true);
        // An array of anything is the field's value as an `any`: a field that holds anything is one
        // a view of the object can have at `number[]` (`crate::view_refusal`).
        let h = match any {
            Some(t) if opened && !self.is_any(h.ty) || hinted && self.array_of_any(h.ty) => {
                self.coerce(h, t)
            }
            _ => h,
        };
        match (any, value) {
            _ if self.in_as_const => h,
            (None, Some(v)) => self.widened_ref(v, h),
            (None, None) if self.widening_name(name) => self.widen_value(h),
            _ => h,
        }
    }

    fn array_of_any(&self, t: TyId) -> bool {
        matches!(*self.cx.ty.kind(t), TyKind::Array(e) if self.is_any(e))
    }

    /// The generic function of this module's scope (not a local) `id` names.
    fn names_generic_fn(&mut self, id: &ast::Ident) -> Option<crate::hir::DefId> {
        if !self.is_fn_item(id) {
            return None;
        }
        match self.lookup_item(&id.name, id.span) {
            Some(crate::ctx::Item::Def(d)) => {
                (!self.cx.fn_info(d).generics.names.is_empty()).then_some(d)
            }
            _ => None,
        }
    }

    /// The value of property `name`: `value`, or the variable `name` for `{ name }`. A function
    /// named there is adapted to an expected function type as an initializer is
    /// (`adapted_prop_fn`). `plain`: the literal is of an object type, not an interface's
    /// (`StoredRead::plain`).
    pub(super) fn prop_value(
        &mut self,
        name: &ast::Ident,
        value: Option<&ast::Expr>,
        exp: Option<TyId>,
        plain: bool,
    ) -> hir::Expr {
        self.note_answer(name, value, exp);
        // Where a union is expected (`union_context.rs`).
        let exp = exp.or_else(|| value.and_then(|v| self.context_of(v)));
        // A function no context types, whose callers leave out what has a default.
        let typed = match value.map(|v| (v, &v.kind)) {
            Some((v, ast::ExprKind::Arrow { params, .. })) if exp.is_none() => {
                self.defaults_typed(v, params)
            }
            _ => None,
        };
        let value = typed.as_ref().or(value);
        if let Some(h) = self.adapted_prop_fn(name, value, exp) {
            return h;
        }
        let h = match value {
            Some(v) => self.expr(v, exp, Want::Move),
            None => {
                let h = self.ident_expr(name, exp, Want::Move);
                self.shown_value(h, name.span)
            }
        };
        // A function not written here, stored as the property (`literal_this.rs`).
        self.stored_value(name, value, &h, plain);
        // A promise that rejects, stored into a field or record value whose `Promise<T>` is
        // written without an error type: that site takes its errors (`throws::promise_sites`).
        // The literal converts its values to the expected types after the site is no longer
        // the target, so the value seeds it here; one rejecting with error-set variables is
        // converted as written instead (`Ctx::promise_store_of_vars`).
        if let Some(exp) = exp.filter(|&e| !self.cx.promise_store_of_vars(h.ty, e)) {
            self.cx.seed_promise_site(h.ty, exp);
        }
        h
    }

    /// [`Self::prop_value`] for a field of an object type. A value that may be null written
    /// for an optional field without a presence flag (`watched`, `anon::absent_is_null`) is
    /// remembered: Node finds the key of `{ b: undefined }`, which such a field cannot hold
    /// (`crate::absent_fields`).
    pub(super) fn field_value(
        &mut self,
        name: &ast::Ident,
        value: Option<&ast::Expr>,
        exp: Option<TyId>,
        watched: bool,
    ) -> hir::Expr {
        let h = self.prop_value(name, value, exp, true);
        if !watched {
            return h;
        }
        let nullable = crate::absent_fields::literal_may_be_null(self.cx, &h);
        if nullable {
            let store = (name.name.clone(), h.span);
            self.cx.object_copies.null_literals.push(store);
        }
        h
    }
}

impl FnCx<'_, '_> {
    /// [`Self::defaults_typed`] of arrow `e` where no type is expected of its parameters (`exp`): the value
    /// of a variable, or of a type parameter (`wrap((s: string, t = "d") => …)("a")`).
    pub(super) fn left_out_typed(&mut self, e: &ast::Expr, exp: Option<TyId>) -> Option<ast::Expr> {
        let open = match exp.map(|t| self.cx.ty.kind(t).clone()) {
            None | Some(TyKind::Param(_) | TyKind::Error) => true,
            // The bound `(...a: any[]) => any` says nothing of the parameters.
            Some(TyKind::FnPtr { params, rest, .. }) if rest && params.len() == 1 => true,
            // A class's field, whose type the check before found from this arrow so typed.
            _ => self.cx.takes_left_out(e.span),
        };
        match &e.kind {
            ast::ExprKind::Arrow { params, .. } if open => self.defaults_typed(e, params),
            _ => None,
        }
    }

    /// Arrow `e` with its untyped parameters typed by their defaults (`typed_by_defaults`), when
    /// a caller leaves one out (`body::asked_defaults`).
    fn defaults_typed(&mut self, e: &ast::Expr, params: &[ast::ArrowParam]) -> Option<ast::Expr> {
        let typed = velt_syntax::typed_by_defaults(params)?;
        let given = |p: &ast::ArrowParam| p.default.is_none() && !p.optional && !p.rest;
        let first = params.iter().rposition(given).map_or(0, |i| i + 1);
        if !self.cx.defaults_left_out(e.span, params.len(), first) {
            return None;
        }
        let mut e = e.clone();
        if let ast::ExprKind::Arrow { params, .. } = &mut e.kind {
            *params = typed;
        }
        Some(e)
    }
}
