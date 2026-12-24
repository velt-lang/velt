//! Arguments of string methods that are rewritten before the call: a replacer that an expression
//! makes (`s.replace(re, wrap(f))`), and a `lastIndexOf` position that may be NaN.

use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E};

use super::method_value::{is_path, strip_parens};
use super::regex_args::{expr, ident_expr, named_type};
use crate::body::{FnCx, Want};
use crate::hir::{self, TyId};

/// A position past every string's end.
const LAST: f64 = 9007199254740991.0;

impl FnCx<'_, '_> {
    /// The place of the replacement of `s.replace(re, f)` or `s.replaceAll(re, f)` in `args`,
    /// where `re` is a regex and `f` is an expression that makes a function (`wrap(g)`, `fs[0]`,
    /// `c ? f : g`): not an arrow, nor a variable or path, which the adapter calls by name.
    pub(super) fn made_replacer(&mut self, prop: &ast::Ident, args: &[ast::Expr]) -> Option<usize> {
        let [re, f] = args else {
            return None;
        };
        let replaces = matches!(prop.name.as_str(), "replace" | "replaceAll");
        if !replaces || self.cx.scopes[self.module].is_std {
            return None;
        }
        let f = strip_parens(f);
        let made =
            !is_path(f) && !matches!(f.kind, E::Arrow { .. } | E::Lit(_) | E::Template { .. });
        (made && self.is_regexp_arg(re) && self.makes_function(f)).then_some(1)
    }

    /// Is `e` a function, asked with a remembered trial where its form doesn't tell?
    fn makes_function(&mut self, e: &ast::Expr) -> bool {
        self.is_function_valued(e)
            || (matches!(
                e.kind,
                E::Call { .. } | E::Index { .. } | E::Member { .. } | E::Binary { .. }
            ) && self
                .remembered_type(e)
                .is_some_and(|t| self.is_function_type(t)))
    }

    /// `s.replace(re, f)` with the function `f` at `args[at]` made first, and called by name
    /// (`made_replacer`). A regex that is made too is made before it, as in JavaScript.
    pub(super) fn with_made_replacer(
        &mut self,
        s: &ast::Expr,
        prop: &ast::Ident,
        args: &[ast::Expr],
        at: usize,
        exp: Option<TyId>,
        span: Span,
    ) -> hir::Expr {
        let mut args = args.to_vec();
        let re = strip_parens(&args[0]).clone();
        if !is_path(&re) && self.regex_shape(&re).is_none() {
            let made = self.expr(&re, None, Want::Move);
            return self.with_temp("<regex>", made, re.span, span, |lw, r| {
                args[0] = r.clone();
                lw.with_made_replacer(s, prop, &args, at, exp, span)
            });
        }
        let f = self.expr(&args[at], None, Want::Move);
        self.with_temp("<replacer>", f, args[at].span, span, |lw, f| {
            args[at] = f.clone();
            let recv = lw.expr(s, None, Want::Borrow);
            lw.method_call_on(recv, prop, &[], &args, exp, span)
        })
    }

    /// The arguments of `s.lastIndexOf(t, p)` with a `p` that is a `number`: std takes an integer,
    /// which NaN converts to as 0, where JavaScript searches from the end for it. `None` for
    /// another call, and for a `p` that is a literal.
    pub(super) fn last_index_from(
        &mut self,
        prop: &ast::Ident,
        args: &[ast::Expr],
    ) -> Option<Vec<ast::Expr>> {
        let [text, from] = args else {
            return None;
        };
        let literal = |e: &ast::Expr| match &strip_parens(e).kind {
            E::Lit(_) => true,
            E::Unary { expr, .. } => matches!(strip_parens(expr).kind, E::Lit(_)),
            _ => false,
        };
        if prop.name != "lastIndexOf" || literal(from) || self.cx.scopes[self.module].is_std {
            return None;
        }
        if self.remembered_type(from) != Some(self.cx.ty.f64) {
            return None;
        }
        // `((n: number) => n !== n ? <the end> : n)(p)`: `p` is evaluated once, in its place.
        let span = from.span;
        let n = || ident_expr("<from>", span);
        let nan = expr(
            E::Binary {
                op: ast::BinaryOp::NotEq,
                lhs: Box::new(n()),
                rhs: Box::new(n()),
            },
            span,
        );
        let end = expr(
            E::Lit(ast::Lit::Float {
                value: LAST,
                suffix: None,
            }),
            span,
        );
        let body = expr(
            E::Cond {
                cond: Box::new(nan),
                then: Box::new(end),
                els: Box::new(n()),
            },
            span,
        );
        let arrow = expr(
            E::Arrow {
                type_params: vec![],
                params: vec![ast::ArrowParam {
                    name: ast::Ident {
                        name: "<from>".into(),
                        span,
                    },
                    pattern: None,
                    ty: Some(named_type("number", span)),
                    default: None,
                    optional: false,
                    rest: false,
                }],
                ret: None,
                throws: None,
                body: ast::ArrowBody::Expr(Box::new(body)),
                is_async: false,
            },
            span,
        );
        let call = E::Call {
            callee: Box::new(arrow),
            type_args: vec![],
            args: vec![from.clone()],
            optional: false,
        };
        Some(vec![text.clone(), expr(call, span)])
    }
}
