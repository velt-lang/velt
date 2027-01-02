//! The check of an expression by its kind ([`super`]), the last thing asked of one.

use velt_common::Span;
use velt_syntax::ast;

use super::*;

impl FnCx<'_, '_> {
    /// Calls, operators and members nest as deep as a chain of them is long, each link inside the check of the
    /// next, so each has a function of its own: the frame of one with every kind in it is as large as the
    /// largest (`call::call_unnoted`).
    pub(super) fn expr_by_kind(
        &mut self,
        e: &ast::Expr,
        exp: Option<TyId>,
        want: Want,
    ) -> hir::Expr {
        use ast::ExprKind as A;
        match &e.kind {
            A::Call { .. } => self.call_by_kind(e, exp, want),
            A::Binary { op, lhs, rhs } => self.binary_by_kind((*op, lhs, rhs), exp, want, e.span),
            A::Member { object, .. } if !self.is_never_param(object) => {
                self.member_by_kind(e, exp, want)
            }
            _ => self.other_by_kind(e, exp, want),
        }
    }

    #[inline(never)]
    fn binary_by_kind(
        &mut self,
        (op, lhs, rhs): (ast::BinaryOp, &ast::Expr, &ast::Expr),
        exp: Option<TyId>,
        want: Want,
        span: Span,
    ) -> hir::Expr {
        if !matches!(op, ast::BinaryOp::Or | ast::BinaryOp::Nullish) {
            return self.binary(op, lhs, rhs, exp, want, span);
        }
        self.logical_lhs.push(lhs.span);
        let h = self.binary(op, lhs, rhs, exp, want, span);
        self.logical_lhs.pop();
        h
    }

    #[inline(never)]
    fn member_by_kind(&mut self, e: &ast::Expr, exp: Option<TyId>, want: Want) -> hir::Expr {
        let ast::ExprKind::Member {
            object,
            prop,
            optional,
        } = &e.kind
        else {
            return self.other_by_kind(e, exp, want);
        };
        self.field_read_or_not(prop.span, |s| {
            s.member_expr(object, prop, *optional, exp, want, e.span)
        })
    }

    /// The call `e`: as most are, or as [`Self::special_call`] knows it.
    #[inline(never)]
    fn call_by_kind(&mut self, e: &ast::Expr, exp: Option<TyId>, want: Want) -> hir::Expr {
        use ast::ExprKind as A;
        let span = e.span;
        if let Some(h) = self.special_call(e, exp, want) {
            return h;
        }
        match &e.kind {
            A::Call {
                callee,
                type_args,
                args,
                optional,
            } => {
                let outer = std::mem::take(&mut self.fresh_call);
                let called = self.generic_guard_called(callee, args, span);
                let given = called.as_ref().map_or(&args[..], std::slice::from_ref);
                let call = self.call(callee, type_args, given, *optional, exp, span);
                let call = match *optional {
                    true => call,
                    false => self.narrowed_by_guard(callee, args, exp, call, span),
                };
                let inferred = std::mem::replace(&mut self.fresh_call, outer);
                self.note_widening_call(e, callee, inferred && type_args.is_empty());
                self.predicate_checked(call, span)
            }
            _ => self.other_by_kind(e, exp, want),
        }
    }

    /// A call whose arguments or callee say that it is checked another way; `None` for any other.
    #[inline(never)]
    fn special_call(&mut self, e: &ast::Expr, exp: Option<TyId>, want: Want) -> Option<hir::Expr> {
        use ast::ExprKind as A;
        let span = e.span;
        Some(match &e.kind {
            // A member call that may pass its object to a function taking `this` (this_fn_call.rs).
            A::Call {
                callee,
                type_args,
                args,
                optional,
            } if self.this_fn_call_site(callee, type_args, args, *optional) => {
                // `o?.a.m?.(x)`: a `?.` link below the callee's object short-circuits the whole
                // call (chain.rs); the callee's own (`o?.m?.(x)`) is this_fn_call.rs's.
                if *optional {
                    if let Some(h) = self.short_circuit_call(e, exp) {
                        return Some(h);
                    }
                }
                self.this_fn_member_call(callee, args, *optional, span)
            }
            A::Call {
                callee,
                type_args,
                args,
                optional,
            } if !*optional && args.iter().any(|a| matches!(a.kind, A::Spread(_))) => {
                self.call_spreading(callee, type_args, args, exp, span)
            }
            // A destructuring default (`pattern_defaults::undefined_or`): applies on `undefined`.
            A::Call { callee, args, .. }
                if args.len() == 2
                    && matches!(&callee.kind, A::Ident(i) if i.name == super::super::pattern_defaults::UNDEFINED_OR) =>
            {
                self.undefined_or(&args[0], &args[1], exp, span)
            }
            A::Call { callee, args, .. } if matches!(&callee.kind, A::Ident(i) if i.name == super::super::REST_SYMBOLS) => {
                self.rest_symbols((&args[0], &args[1]), &args[2..], span)
            }
            // `Object.assign` onto a variable or field path gives that place itself, used as
            // the consumer wants it (`const r = Object.assign(t, s)` names `t`'s object).
            A::Call {
                callee,
                type_args,
                args,
                optional: false,
            } if self.object_assign_callee(callee) => match self.callable_assign(e, exp, span) {
                Some(h) => h,
                None => match self.deferred_assign(args, exp, span) {
                    Some(h) => h,
                    None => self.object_assign_value(type_args, args, (exp, want), span),
                },
            },
            A::Call { callee, args, .. } if this_type::is_this_satisfies(callee, args) => {
                self.this_satisfies(e, want, exp, span)
            }
            _ => return None,
        })
    }

    #[inline(never)]
    fn other_by_kind(&mut self, e: &ast::Expr, exp: Option<TyId>, want: Want) -> hir::Expr {
        use ast::ExprKind as A;
        let span = e.span;
        match &e.kind {
            A::Lit(l) => self.lit(l, exp, span, false),
            A::Template { quasis, exprs } => self.template(quasis, exprs, span),
            A::Ident(id) if id.name == velt_syntax::ARRAY_HOLE => {
                self.cx.err(
                    "a hole in an array literal (`[1, , 2]`) is only allowed in a destructuring assignment (`[a, , b] = xs`); write `undefined`",
                    span,
                );
                self.error_expr(span)
            }
            // A property already reported (`assign_pattern::reject_cover_inits`).
            A::Ident(id) if id.name == assign_pattern::REPORTED => self.error_expr(span),
            A::Ident(id) => match self.kind_name_value(id, exp, want) {
                Some(h) => h,
                None => self.ident_expr(id, exp, want),
            },
            A::This => self.this_expr(want, span),
            A::Super => {
                self.cx.err(
                    "`super` can only be used as `super(...)` in a constructor, `super.method(...)`, `super.x` of an accessor or `super[Symbol.split](...)`",
                    span,
                );
                self.error_expr(span)
            }
            A::Unary { op, expr } => self.unary(*op, expr, exp, span),
            A::Assign {
                op: Some(op),
                target,
                value,
            } if self.late_let_rmw(e) => self.late_let_compound(*op, target, value, exp, span),
            A::Assign { op, target, value } => self.assign_value(*op, target, value, exp, span),
            A::Update { op, prefix, target } if self.late_let_rmw(e) => {
                self.late_let_update(*op, *prefix, target, exp, span)
            }
            A::Update { op, prefix, target } => self.update(*op, *prefix, target, true, span),
            A::Cond { cond, then, els } => self.ternary(cond, then, els, exp, span),
            A::Comma(items) => self.comma(items, exp, want, span),
            A::New { class, args } => {
                let outer = self.note_never_args(args);
                let written = self.cx.fn_sites.value_args.len();
                self.note_written_args(class, args);
                let h = self.new_expr(class, args, exp, span);
                self.cx.fn_sites.value_args.truncate(written);
                self.f.never_args = outer;
                // Keys holding an overload set would compare by identity (`overload_sets.rs`).
                match self.reject_set_keys(h.ty, span) {
                    true => self.error_expr(span),
                    false => h,
                }
            }
            // `x as never` and `x!` of a parameter declared `never` (never_params.rs).
            A::Cast { expr, .. } | A::NonNull(expr) if self.is_never_param(e) => {
                self.expr(expr, None, want)
            }
            A::Member { object, prop, .. } if self.is_never_param(object) => {
                self.never_member(&prop.name, prop.span)
            }
            A::Index { object, index, .. } if self.is_never_param(object) => {
                self.cx
                    .err("a value of type `never` has no elements", index.span);
                self.error_expr(span)
            }
            A::Index {
                object,
                index,
                more,
                optional,
            } => match more.is_empty() {
                true => {
                    let h = self.index_expr(object, index, *optional, exp, want, span);
                    self.note_keyed_read(object, index, &h);
                    h
                }
                false => self.multi_index_expr(object, index, more, *optional, span),
            },
            A::Arrow { .. } => self.closure(e, exp, true),
            A::Function(d) => self.function_expr(d, exp, span),
            A::Array(elems) => self.array_made((e, elems), exp, span),
            A::NumArray(n) => self.num_array(n, exp, span),
            A::Object(props) => {
                self.per_use_spreads(props);
                let taken = self.reject_cover_inits(props);
                self.object_lit(taken.as_deref().unwrap_or(props), exp, span)
            }
            A::StructLit { name, props } => self.struct_lit(name, props, exp, span),
            A::Spread(_) => self.unsupported_expr("spread arguments (`f(...xs)`)", span),
            A::Await(inner) => {
                self.await_asks(inner, exp, span);
                self.await_expr(inner, exp, span)
            }
            A::Yield { arg, delegate } => self.yield_expr(arg.as_deref(), *delegate, span),
            // `xs as const`: a narrower type of the same value (`readonly_arrays::as_const`).
            A::Cast { expr, ty } if member::is_as_const(ty) => self.as_const(expr, exp, want),
            // `o as this` where `this` is returned: noted (`this_type::asserted_return`).
            A::Cast { expr, ty } if self.is_this_assertion(expr, ty) => {
                let h = self.cast(expr, ty, want, span);
                self.this_cast_spans.insert(h.span);
                h
            }
            A::Cast { expr, ty } => {
                self.cast_asks(expr, ty);
                self.cast(expr, ty, want, span)
            }
            A::InstanceOf { expr, ty } => self.instanceof(expr, ty, span),
            A::Paren(inner) => self.expr(inner, exp, want),
            A::Unsafe(inner) => self.unsafe_expr(inner, exp, want),
            A::NonNull(inner) => self.non_null(inner, exp, want, span),
            A::Jsx(el) => self.jsx(el),
            A::Call { .. } | A::Binary { .. } | A::Member { .. } => self.expr_by_kind(e, exp, want),
        }
    }
}
