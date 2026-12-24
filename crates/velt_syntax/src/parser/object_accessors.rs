//! Getters and setters in object literals: the value a property holds for one, and those whose
//! key is an expression (#6005).

use velt_common::Span;

use super::{Fail, PResult, Parser};
use crate::ast::*;
use crate::lexer::Tok;

impl Parser<'_> {
    /// `get [prefix + name]() { … }`, `set [f()](v) { … }`: an accessor whose key is an expression,
    /// known only at run time, written as [`Self::parse_computed_prop`] writes such a property:
    /// `...computedKey(key, objectGet(() => { … }))`. `None` (nothing consumed) for a key the
    /// compiler may know: a constant's `[KEY]`, an enum member's or a literal. One named by a
    /// well-known symbol is reported: nothing that asks for the symbol (`String(o)`) would find
    /// it, as sema says of such a property.
    pub(super) fn try_run_time_accessor(&mut self) -> PResult<Option<ObjectProp>> {
        if self.nth(1) != Tok::LBracket {
            return Ok(None);
        }
        if self.well_known_key_len(1) > 0 {
            let span = self.cur_span();
            self.error(
                "a getter or setter named by a well-known symbol is not supported in an object literal yet: declare a class with it",
                span,
            );
            self.skip_rest_of_object();
            return Err(Fail);
        }
        let len = self.member_key_len(1, true);
        if len > 0 && self.nth(1 + len) == Tok::LParen {
            return Ok(None);
        }
        let start = self.cur_lo();
        let kw = self.cur_span();
        let setter = self.at_word("set");
        self.bump(); // get, set
        let lo = self.cur_lo();
        self.bump(); // [
        let key = self.allow_in(|p| p.parse_assign())?;
        self.expect(Tok::RBracket)?;
        let key_span = self.span_from(lo);
        let name = Ident {
            name: COMPUTED_KEY_FN.into(),
            span: key_span,
        };
        let ObjectProp::KeyValue(name, arrow) = self.finish_method_prop(start, name, false)? else {
            unreachable!("ICE: a method property is a key and a value");
        };
        let value = self.accessor_value(arrow, setter, kw);
        let callee = self.mk_expr(ExprKind::Ident(name), key_span);
        let call = ExprKind::Call {
            callee: Box::new(callee),
            type_args: vec![],
            args: vec![key, value],
            optional: false,
        };
        let span = self.span_from(start);
        Ok(Some(ObjectProp::Spread(self.mk_expr(call, span))))
    }

    /// The value of an accessor property: [`OBJECT_GET_FN`] or [`OBJECT_SET_FN`] of `arrow`.
    pub(super) fn accessor_value(&mut self, arrow: Expr, setter: bool, kw: Span) -> Expr {
        self.check_accessor_params(&arrow, setter, kw);
        let f = if setter { OBJECT_SET_FN } else { OBJECT_GET_FN };
        let name = Ident {
            name: f.into(),
            span: kw,
        };
        let callee = self.mk_expr(ExprKind::Ident(name), kw);
        let span = arrow.span;
        let call = ExprKind::Call {
            callee: Box::new(callee),
            type_args: vec![],
            args: vec![arrow],
            optional: false,
        };
        self.mk_expr(call, span)
    }
}
