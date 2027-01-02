//! Arrow functions: `x => e`, `(a, b: T): R => { ... }`, `(a): R throws E => e`, `async (x) => e`,
//! defaults and optional parameters (`(x: T = 1, y?: U) => …`),
//! and generic arrows `<T>(x: T) => x` (also `<T,>`, as `.tsx` requires). A `<` where an
//! expression starts is a generic arrow if `<T,`, `<T extends` or `<T =` follow (or these with
//! `const` before the name), or if type parameters, a parameter list and `=>` parse; otherwise the
//! primary parser makes it JSX.
//!
//! `(`-started arrows are recognized by speculatively parsing a parameter list followed by `=>`;
//! on failure the parser rewinds and the `(` is parsed as a parenthesized expression.

use super::param_patterns::ParamDefault;
use super::{PResult, Parser};
use crate::ast::*;
use crate::lexer::{Kw, Tok};
use velt_common::Span;

/// Parameters, return type and `throws` clause of an arrow.
type ArrowHead = (Vec<ArrowParam>, Option<TypeExpr>, Option<TypeExpr>);

impl<'a> Parser<'a> {
    /// Can an arrow start at the cursor: `async`, `<` (type parameters), `(` or `name =>`? A
    /// cheap check before `try_parse_arrow`.
    #[inline]
    pub(super) fn may_start_arrow(&mut self) -> bool {
        match self.peek() {
            Tok::Lt | Tok::LParen | Tok::Kw(Kw::Async) => true,
            t => Self::is_ident_like(t) && self.nth(1) == Tok::FatArrow,
        }
    }

    /// Parses an arrow function if one starts here; otherwise consumes nothing and returns `None`.
    pub(super) fn try_parse_arrow(&mut self) -> PResult<Option<Expr>> {
        let lo = self.cur_lo();
        let async_kw = self.at_kw(Kw::Async);
        if async_kw && self.line_break_after(0) {
            // `async` [no LineTerminator here] ArrowParameters, as in TypeScript.
            let span = self.cur_span();
            self.error(
                "a line break is not permitted after `async` in an arrow function (as in TypeScript)",
                span,
            );
        }
        if self.nth(usize::from(async_kw)) == Tok::Lt {
            return self.try_generic_arrow(lo, async_kw);
        }
        let is_async = async_kw
            && (self.nth(1) == Tok::LParen
                || (Self::is_ident_like(self.nth(1)) && self.nth(2) == Tok::FatArrow));
        let off = usize::from(is_async);
        if Self::is_ident_like(self.nth(off)) && self.nth(off + 1) == Tok::FatArrow {
            if is_async {
                self.bump();
            }
            let name = self.take_ident();
            self.check_binding_name(&name);
            self.no_line_break_before_arrow();
            self.bump(); // =>
            let params = vec![ArrowParam {
                name,
                pattern: None,
                ty: None,
                default: None,
                optional: false,
                rest: false,
            }];
            return self
                .finish_arrow(lo, vec![], (params, None, None), is_async)
                .map(Some);
        }
        if !self.may_start_arrow_params(off) {
            return Ok(None);
        }
        let head = self.speculate(|p| {
            if is_async {
                p.bump();
            }
            p.parse_arrow_head()
        });
        match head {
            Some(head) => self.finish_arrow(lo, vec![], head, is_async).map(Some),
            None => Ok(None),
        }
    }

    /// `[async] <T, …>(params)[: R] => body` at the cursor, else nothing consumed and `None` (a
    /// JSX element, or `async < x`). `<T,`, `<T extends` and `<T =` can only be type parameters:
    /// those commit, so a broken arrow gets arrow diagnostics.
    fn try_generic_arrow(&mut self, lo: u32, is_async: bool) -> PResult<Option<Expr>> {
        let off = usize::from(is_async);
        let name = self.first_type_param(off);
        let committed = Self::is_ident_like(self.nth(name))
            && matches!(
                self.nth(name + 1),
                Tok::Comma | Tok::Kw(Kw::Extends) | Tok::Eq
            );
        if committed {
            if is_async {
                self.bump();
            }
            let type_params = self.parse_generic_params()?;
            let head = self.parse_arrow_head()?;
            return self.finish_arrow(lo, type_params, head, is_async).map(Some);
        }
        if !self.may_start_uncommitted_generic_arrow(off) {
            return Ok(None);
        }
        let parsed = self.speculate(|p| {
            if is_async {
                p.bump();
            }
            let type_params = p.parse_generic_params()?;
            if !p.may_start_arrow_params(0) {
                return Err(super::Fail);
            }
            Ok((type_params, p.parse_arrow_head()?))
        });
        match parsed {
            Some((type_params, head)) => {
                self.finish_arrow(lo, type_params, head, is_async).map(Some)
            }
            None => Ok(None),
        }
    }

    /// Where the name of the first type parameter is, if the `<` at `pos + off` starts any: after
    /// the `const` of `<const T>`.
    fn first_type_param(&mut self, off: usize) -> usize {
        let constant =
            self.nth(off + 1) == Tok::Kw(Kw::Const) && Self::is_ident_like(self.nth(off + 2));
        off + 1 + usize::from(constant)
    }

    /// Cheap pre-check before speculating on a `<` at `pos + off` that did not commit: the only
    /// type parameter lists left are `<T>`, `<const T>` and `<>`, and a parameter list must follow. So an
    /// element (`<p>text`, `<div class=…>`, `<a>{x}`) is ruled out without parsing anything.
    fn may_start_uncommitted_generic_arrow(&mut self, off: usize) -> bool {
        let name = self.first_type_param(off);
        let gt = match self.nth(name) {
            Tok::Gt => name,
            t if Self::is_ident_like(t) && self.nth(name + 1) == Tok::Gt => name + 1,
            _ => return false,
        };
        self.nth(gt + 1) == Tok::LParen
    }

    /// Cheap pre-check before speculating: `()`, `(name`, `(...`, `([` or `({`, and the matching
    /// `)` is followed by `=>` or a return type's `:` (so a parenthesized expression is not tried
    /// as an arrow).
    fn may_start_arrow_params(&mut self, off: usize) -> bool {
        if self.nth(off) != Tok::LParen {
            return false;
        }
        let first = self.nth(off + 1);
        (matches!(
            first,
            Tok::RParen | Tok::DotDotDot | Tok::LBracket | Tok::LBrace
        ) || Self::is_ident_like(first)
            || first == Tok::Kw(Kw::This))
            && matches!(
                self.after_matching_paren(off),
                Some(Tok::FatArrow | Tok::Colon)
            )
    }

    /// `( params ) [: Ret [throws E]] =>`
    fn parse_arrow_head(&mut self) -> PResult<ArrowHead> {
        let queries = self.queries;
        let mut params = self.parse_arrow_params()?;
        if let Some((span, _)) = self.this_param.take() {
            self.param_error(
                "an arrow function cannot have a 'this' parameter (TypeScript's TS2730)",
                span,
            );
        }
        let (mut ret, throws) = if self.eat(Tok::Colon) {
            (
                Some(self.parse_ret_type_in(true)?),
                self.parse_throws_clause_in(true)?,
            )
        } else {
            (None, None)
        };
        if self.at(Tok::FatArrow) {
            self.no_line_break_before_arrow();
        }
        self.expect(Tok::FatArrow)?;
        self.answer_arrow(queries, &mut params, &mut ret);
        Ok((params, ret, throws))
    }

    /// At `=>`: reports a line break before it (TS1200). Reported even while speculating, as
    /// the head is not parsed again: a failed attempt drops the diagnostic with the rest.
    fn no_line_break_before_arrow(&mut self) {
        if self.line_break_before() {
            let span = self.cur_span();
            self.diags.push(velt_common::Diagnostic::error(
                "a line break is not permitted before `=>` (as in TypeScript): put it on the line of the parameters",
                span,
            ));
        }
    }

    /// `( params )` of an arrow or an object-literal method: types may be left out (they come
    /// from the context).
    pub(super) fn parse_arrow_params(&mut self) -> PResult<Vec<ArrowParam>> {
        self.expect(Tok::LParen)?;
        let mut params: Vec<ArrowParam> = Vec::new();
        self.parse_this_param()?;
        // A parameter type or default may hold a function type or arrow, whose own parameter
        // list resets it: this list's `this` parameter is restored after them.
        let this_param = self.this_param.clone();
        while !self.at(Tok::RParen) {
            let lo = self.cur_lo();
            let p = self.parse_arrow_param(params.len())?;
            if params.last().is_some_and(|q| q.rest) {
                let span = self.span_from(lo);
                self.param_error("a rest parameter must be the last parameter", span);
            }
            params.push(p);
            if !self.eat(Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RParen)?;
        self.this_param = this_param;
        super::param_patterns::type_defaults_of_earlier(&mut params);
        let checked: Vec<_> = params.iter().map(ParamDefault::of_arrow_param).collect();
        for i in self.check_param_defaults(&checked, false, true) {
            let ty = params[i].ty.take();
            params[i].ty = ty.map(|t| Box::new(super::param_patterns::applied_in_callee(*t)));
        }
        Ok(params)
    }

    /// The `index`-th parameter of an arrow: `x`, `x: T`, `x?: T`, `x = e`, `...xs: T[]`, or a
    /// destructuring pattern (`[k, v]`, `{ a, b }: P`).
    fn parse_arrow_param(&mut self, index: usize) -> PResult<ArrowParam> {
        self.reject_mut_modifier();
        let rest = self.eat(Tok::DotDotDot);
        let (name, pattern) = self.parse_param_binding(index, rest)?;
        let optional = self.eat(Tok::Question);
        let ty = if self.eat(Tok::Colon) {
            Some(self.parse_type()?)
        } else {
            None
        };
        let mut default = if self.eat(Tok::Eq) {
            Some(self.parse_assign()?)
        } else {
            None
        };
        if let Some(d) = &default {
            self.name_fn(&name.name, d);
        }
        if rest {
            if let Some(d) = &default {
                self.param_error("a rest parameter cannot have a default value", d.span);
            }
            // Its type must be an array type, which the type checker tells (an alias of one, or
            // `readonly T[]`, is one too).
        }
        let ty = match (optional, ty) {
            (true, ty) => {
                if let Some(d) = &default {
                    let msg = format!(
                        "parameter `{}` cannot be optional and have a default value",
                        name.name
                    );
                    self.error(msg, d.span);
                }
                let at = ty.as_ref().map_or(name.span.hi, |t| t.span.hi);
                let span = Span::new(self.file, at, at);
                default = Some(self.mk_expr(ExprKind::Lit(Lit::Undefined), span));
                ty.map(super::types::optional_param)
            }
            (false, ty) => ty,
        };
        Ok(ArrowParam {
            name,
            pattern: pattern.map(Box::new),
            ty: ty.map(Box::new),
            default: default.map(Box::new),
            optional,
            rest,
        })
    }

    /// Body after `=>`: a block, or an assignment-level expression.
    fn finish_arrow(
        &mut self,
        lo: u32,
        type_params: Vec<GenericParam>,
        (params, ret, throws): ArrowHead,
        is_async: bool,
    ) -> PResult<Expr> {
        let body = if self.at(Tok::LBrace) {
            ArrowBody::Block(Box::new(self.guarded(|p| p.parse_fn_body())?))
        } else {
            ArrowBody::Expr(Box::new(self.guarded(|p| p.parse_assign())?))
        };
        let span = self.span_from(lo);
        Ok(self.mk_expr(
            ExprKind::Arrow {
                type_params: type_params.into(),
                params: params.into(),
                ret: ret.map(Box::new),
                throws: throws.map(Box::new),
                body,
                is_async,
            },
            span,
        ))
    }
}
