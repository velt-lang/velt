//! Expressions that only JavaScript has, in a module that is only written as JavaScript
//! ([`crate::ParseOptions::for_js`]): no type of the tree is their own, and the option's
//! documentation says how each is read.

use super::{PResult, Parser};
use crate::ast::*;
use crate::lexer::{Kw, Tok};
use velt_common::Span;

impl<'a> Parser<'a> {
    /// `new (x as any).part(v)`, after `new`, in a module only written as JavaScript: a call of what
    /// stands before the arguments ([`crate::ParseOptions::for_js`]).
    pub(super) fn new_of_expr(&mut self) -> PResult<ExprKind> {
        let lo = self.cur_lo();
        let mut callee = self.parse_primary()?;
        loop {
            let object = Box::new(callee);
            let kind = if self.eat(Tok::Dot) {
                ExprKind::Member {
                    object,
                    prop: self.parse_ident()?,
                    optional: false,
                }
            } else if self.eat(Tok::LBracket) {
                let index = Box::new(self.allow_in(|p| p.parse_expr())?);
                self.expect(Tok::RBracket)?;
                ExprKind::Index {
                    object,
                    index,
                    more: vec![],
                    optional: false,
                }
            } else {
                callee = *object;
                break;
            };
            let span = self.span_from(lo);
            callee = self.mk_expr(kind, span);
        }
        let args = match self.at(Tok::LParen) {
            true => self.parse_args()?,
            false => vec![],
        };
        Ok(ExprKind::Call {
            callee: Box::new(callee),
            type_args: vec![],
            args,
            optional: false,
        })
    }

    /// At `class` in an expression, in a module only written as JavaScript: the class in a block of
    /// its own (its name is known only there), as [`crate::ParseOptions::for_js`] says.
    pub(super) fn parse_class_expr(&mut self) -> PResult<ExprKind> {
        let lo = self.cur_lo();
        self.bump(); // class
        let named = self.at_ident_like() && !self.at_kw(Kw::Extends) && !self.at_kw(Kw::Implements);
        let name = match named {
            true => self.take_ident(),
            false => Ident {
                name: String::new(),
                span: Span::new(self.file, lo, lo),
            },
        };
        let kind = ItemKind::Class(self.parse_type_decl_rest(name, true, false)?);
        let span = self.span_from(lo);
        let item = Item {
            kind,
            exported: false,
            span,
        };
        let stmt = Stmt {
            kind: StmtKind::Item(Box::new(item)),
            span,
        };
        Ok(ExprKind::Arrow {
            type_params: Few::default(),
            params: Few::default(),
            ret: None,
            throws: None,
            body: ArrowBody::Block(Box::new(Block {
                stmts: vec![stmt],
                span,
            })),
            is_async: false,
        })
    }
}
