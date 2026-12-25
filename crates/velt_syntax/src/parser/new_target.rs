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
    /// with a `new.target` of its own. An arrow's body has the one around it. So with `super`,
    /// which a class member's body has ([`parse_member_body`](Self::parse_member_body)).
    pub(super) fn parse_body_of(&mut self, ctor: bool) -> PResult<Block> {
        let member = std::mem::take(&mut self.member_body);
        let outer = std::mem::replace(&mut self.in_ctor, ctor);
        let no_super = std::mem::replace(&mut self.no_super, !member);
        let body = self.parse_fn_body();
        self.in_ctor = outer;
        self.no_super = no_super;
        body
    }

    /// The body of a class's method, accessor, constructor (`ctor`) or static block; also that of
    /// a declared function, whose `super` the type checker refuses.
    pub(super) fn parse_member_body(&mut self, ctor: bool) -> PResult<Block> {
        self.member_body = true;
        self.parse_body_of(ctor)
    }

    /// `super` at `span`: an error where it isn't a class member's.
    pub(super) fn check_super(&mut self, span: velt_common::Span) {
        if self.no_super {
            self.error(
                "`super` is that of the function or object method it is written in, not the class's: use it in a method of a class or in an arrow function there",
                span,
            );
        }
    }
}
