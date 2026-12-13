//! Optional methods of a class (`m?(x: T): R;`, `m?<T>(x: T): T;`, TypeScript's optional
//! methods). Without a body one is a field of function type that starts as `undefined`, as an
//! interface's optional method is (`m?: (x: T) => R`); a subclass may define it. With a body it
//! is a method: TypeScript's `?` changes only its type then, and the method is always there.

use super::{Member, Modifiers};
use crate::ast::*;
use crate::lexer::Tok;
use crate::parser::{PResult, Parser};
use velt_common::Span;

impl<'a> Parser<'a> {
    /// At the `?` of an optional method, after a class member's name.
    pub(super) fn at_optional_method(&mut self) -> bool {
        self.at(Tok::Question) && matches!(self.nth(1), Tok::LParen | Tok::Lt)
    }

    /// `name?(params): R` after the name, at the `?`.
    pub(super) fn optional_method(
        &mut self,
        lo: u32,
        name: Ident,
        mods: &Modifiers,
        star: Option<Span>,
    ) -> PResult<Member> {
        self.bump(); // ?
        let what = [
            (mods.is_getter || mods.is_setter, "an accessor"),
            (mods.is_async, "`async`"),
            (star.is_some(), "a generator"),
            (mods.readonly, "`readonly`"),
            (mods.is_unsafe, "`unsafe`"),
        ]
        .into_iter()
        .find_map(|(on, word)| on.then_some(word));
        if let Some(what) = what {
            self.error(
                format!("an optional method cannot be {what}: declare it without `?`"),
                name.span,
            );
        }
        self.decorated_params = true;
        let sig = self.parse_sig_rest(lo, name, mods.is_async, star.is_some())?;
        if self.at(Tok::LBrace) {
            let body = self.parse_fn_body()?;
            return Ok(Member::Method(Method {
                decl: FnDecl {
                    sig,
                    body,
                    overloads: vec![],
                },
                is_static: mods.is_static,
                is_private: mods.is_private,
                is_getter: false,
                is_setter: false,
                is_override: mods.is_override,
                is_abstract: false,
                is_property: false,
            }));
        }
        let name = sig.name.clone();
        let ty = self.method_sig_type(lo, sig);
        let span = self.span_from(lo);
        self.expect_member_end()?;
        Ok(Member::Field(Field {
            name,
            ty: crate::parser::types::or_undefined(ty),
            default: None,
            readonly: false,
            optional: true,
            is_private: mods.is_private,
            is_static: mods.is_static,
            decorators: vec![],
            span,
        }))
    }
}
