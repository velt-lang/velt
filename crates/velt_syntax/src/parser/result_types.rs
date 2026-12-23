//! Result types of functions: a type or a type predicate, and what a `(` starts in the result type
//! of an arrow function, where the `=>` after the matching `)` may be the arrow's own.
//!
//! A function type's parameters need no names in Velt (`(string[]) => void`), so elsewhere a `(…)`
//! before `=>` is a parameter list. In an arrow's result type TypeScript's rule decides:
//! `(): (string[]) => body` returns `string[]`, `(): (xs: string[]) => void => body` a function.

use super::{Fail, PResult, Parser};
use crate::ast::*;
use crate::lexer::{Kw, Tok};

impl<'a> Parser<'a> {
    /// A return type: a type, or a type predicate (`x is T`, `this is T`, `asserts x is T`,
    /// `asserts x`).
    pub(super) fn parse_ret_type(&mut self) -> PResult<TypeExpr> {
        self.parse_ret_type_in(false)
    }

    /// [`Self::parse_ret_type`]; `arrow`: at the end of an arrow's result type, where a `=>` may
    /// be the arrow's.
    pub(super) fn parse_ret_type_in(&mut self, arrow: bool) -> PResult<TypeExpr> {
        let lo = self.cur_lo();
        let asserts = self.at_word("asserts")
            && (Self::is_ident_like(self.nth(1)) || self.nth(1) == Tok::Kw(Kw::This))
            && !matches!(self.nth(2), Tok::Lt | Tok::Dot | Tok::LBracket);
        let off = usize::from(asserts);
        let named = Self::is_ident_like(self.nth(off)) || self.nth(off) == Tok::Kw(Kw::This);
        if !(named && (asserts || self.nth_word(off + 1, "is"))) {
            return self.parse_type_in(arrow);
        }
        if asserts {
            self.bump();
        }
        let param = Box::new(self.take_ident());
        let ty = if self.at_word("is") {
            self.bump();
            Some(Box::new(self.parse_type_in(arrow)?))
        } else {
            None
        };
        Ok(TypeExpr {
            kind: TypeExprKind::Predicate { param, ty, asserts },
            span: self.span_from(lo),
        })
    }

    /// Runs `f` with `arrow_result` set to `arrow`.
    pub(super) fn with_arrow_result<T>(
        &mut self,
        arrow: bool,
        f: impl FnOnce(&mut Self) -> PResult<T>,
    ) -> PResult<T> {
        let outer = std::mem::replace(&mut self.arrow_result, arrow);
        let r = f(self);
        self.arrow_result = outer;
        r
    }

    /// At a `(` whose `)` is followed by `=>`: does it start a function type as TypeScript
    /// decides it (`()`, `(...`, or a parameter's name or pattern followed by `:`, `,`, `?`, `=`
    /// or the `)`)? `(string) => …` does, `string` being a parameter's name there.
    pub(super) fn starts_fn_type(&mut self) -> bool {
        let first = self.nth(1);
        match first {
            Tok::RParen | Tok::DotDotDot => true,
            Tok::LBracket | Tok::LBrace => {
                let mut named = false;
                self.speculate(|p| {
                    p.bump(); // (
                    p.parse_binding_pattern()?;
                    named = Self::ends_param_name(p.peek());
                    Err::<(), _>(Fail) // only looked at: rewound either way
                });
                named
            }
            t if Self::is_ident_like(t) || t == Tok::Kw(Kw::This) => {
                Self::ends_param_name(self.nth(2))
            }
            _ => false,
        }
    }

    /// May `t` follow the name or pattern of a function type's parameter?
    fn ends_param_name(t: Tok) -> bool {
        matches!(
            t,
            Tok::Colon | Tok::Comma | Tok::Question | Tok::Eq | Tok::RParen
        )
    }
}
