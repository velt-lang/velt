//! Arguments of string and array methods that are rewritten before the call: a replacer that an
//! expression makes (`s.replace(re, wrap(f))`), a `lastIndexOf` position that may be NaN, and an
//! `undefined` written as `splice`'s count.

use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E};

use super::assign_paths::is_pure_value;
use super::method_value::{is_path, strip_parens};
use super::regex_args::expr;
use crate::body::places::is_place;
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
                E::Call { .. }
                    | E::Index { .. }
                    | E::Member { .. }
                    | E::Binary { .. }
                    | E::NonNull(_)
                    | E::Cast { .. }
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

    /// The arguments of `xs.splice(i, undefined, …)` or `toSpliced`, with the count JavaScript
    /// converts it to, 0: a count left out deletes to the end, and std's default would take an
    /// `undefined` as one. `None` for another call. (A variable that may be `undefined` is an
    /// error there.)
    pub(super) fn spliced_none(
        &mut self,
        callee: &ast::Expr,
        args: &[ast::Expr],
    ) -> Option<Vec<ast::Expr>> {
        let E::Member { object, prop, .. } = &callee.kind else {
            return None;
        };
        let count = args
            .get(1)
            .filter(|_| matches!(prop.name.as_str(), "splice" | "toSpliced"))?;
        if !matches!(strip_parens(count).kind, E::Lit(ast::Lit::Undefined)) {
            return None;
        }
        let t = self.peek_ty(object)?;
        self.cx.ty.array_elem(t)?;
        let mut args = args.to_vec();
        args[1].kind = E::Lit(ast::Lit::Int {
            value: velt_common::U128::new(0),
            suffix: None,
        });
        Some(args)
    }

    /// `s.lastIndexOf(t, p)` with a `p` that is a `number`: std takes an integer, which NaN converts
    /// to as 0, where JavaScript searches from the end for it: the call with `p !== p ? <the end> :
    /// p`. `Err(s)` for another call, and for a `p` that is a number's literal.
    pub(super) fn last_index_from(
        &mut self,
        s: hir::Expr,
        prop: &ast::Ident,
        args: &[ast::Expr],
        exp: Option<TyId>,
        span: Span,
    ) -> Result<hir::Expr, hir::Expr> {
        let [text, from] = args else {
            return Err(s);
        };
        let number = |e: &ast::Expr| {
            matches!(
                &strip_parens(e).kind,
                E::Lit(ast::Lit::Int { .. } | ast::Lit::Float { .. })
            )
        };
        let known = number(from)
            || match &strip_parens(from).kind {
                E::Unary { expr, .. } => number(expr),
                // What is made here.
                E::Cond { then, .. } => {
                    matches!(then.kind, E::Lit(ast::Lit::Float { value, .. }) if value == LAST)
                }
                _ => false,
            };
        let string = prop.name == "lastIndexOf" && s.ty == self.cx.ty.str_;
        if !string || known || self.cx.scopes[self.module].is_std {
            return Err(s);
        }
        if self.remembered_type(from) != Some(self.cx.ty.f64) {
            return Err(s);
        }
        if matches!(strip_parens(from).kind, E::Ident(_)) {
            let args = [text.clone(), or_end(from)];
            return Ok(self.method_call_on(s, prop, &[], &args, exp, span));
        }
        // Another `p` goes into a hidden variable, after the string and the text where it may change
        // or replace them.
        let at = from.span;
        if is_place(&s) && is_pure_value(text) && is_pure_value(from) {
            let value = self.expr(from, None, Want::Move);
            return Ok(self.with_temp("<from>", value, at, span, |lw, from| {
                let args = [text.clone(), or_end(from)];
                lw.method_call_on(s, prop, &[], &args, exp, span)
            }));
        }
        Ok(self.with_temp("<string>", s, span, span, |lw, s| {
            let str_ = Some(lw.cx.ty.str_);
            let t = lw.expr(text, str_, Want::Move);
            lw.with_temp("<text>", t, text.span, span, |lw, text| {
                let value = lw.expr(from, None, Want::Move);
                lw.with_temp("<from>", value, at, span, |lw, from| {
                    let recv = lw.expr(s, None, Want::Borrow);
                    let args = [text.clone(), or_end(from)];
                    lw.method_call_on(recv, prop, &[], &args, exp, span)
                })
            })
        }))
    }
}

/// `n !== n ? <the end> : n` for the variable `n`.
fn or_end(n: &ast::Expr) -> ast::Expr {
    let span = n.span;
    let nan = expr(
        E::Binary {
            op: ast::BinaryOp::NotEq,
            lhs: Box::new(n.clone()),
            rhs: Box::new(n.clone()),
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
    expr(
        E::Cond {
            cond: Box::new(nan),
            then: Box::new(end),
            els: Box::new(n.clone()),
        },
        span,
    )
}
