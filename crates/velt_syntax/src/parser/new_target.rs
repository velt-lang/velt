//! `new.target` in a constructor: the class `new` was called with, which is the class of the
//! object being made. It is parsed as `this.constructor`, with `this` spanning `new` and
//! `constructor` spanning `target`, by which `velt fmt` prints it as written.

use super::{PResult, Parser};
use crate::ast::{Block, ExprKind, Ident};
use crate::lexer::Tok;

impl Parser<'_> {
    /// After `new`: is `.target` next?
    pub(super) fn at_new_target(&mut self) -> bool {
        self.at(Tok::Dot) && self.nth_word(1, "target")
    }

    /// `.target`, after the `new` starting at `lo`.
    pub(super) fn parse_new_target(&mut self, lo: u32) -> ExprKind {
        let new = self.span_from(lo);
        self.bump(); // .
        let target = self.take_ident();
        if !self.in_ctor {
            self.error(
                "`new.target` is supported only in a constructor",
                new.to(target.span),
            );
        }
        ExprKind::Member {
            object: Box::new(self.mk_expr(ExprKind::This, new)),
            prop: Ident {
                name: "constructor".into(),
                span: target.span,
            },
            optional: false,
        }
    }

    /// The body of a constructor (`ctor`), where `new.target` is its class, or of a function
    /// with a `new.target` of its own. An arrow's body has the one around it.
    pub(super) fn parse_body_of(&mut self, ctor: bool) -> PResult<Block> {
        let outer = std::mem::replace(&mut self.in_ctor, ctor);
        let body = self.parse_fn_body();
        self.in_ctor = outer;
        body
    }
}
