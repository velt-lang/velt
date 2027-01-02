//! Members of declaration bodies: modifiers (`private protected public readonly static async
//! override abstract`, accessors `get` / `set`), fields
//! (including optional `name?: T`), methods and constructors of `struct`/`class`/`extend`, and the
//! fields and (optionally defaulted) methods of `interface`.

use super::{Fail, PResult, Parser};
use crate::ast::*;
use crate::lexer::{Kw, Tok};

mod abstracts;

/// Modifiers seen before a member name.
#[derive(Default)]
pub(super) struct Modifiers {
    readonly: bool,
    is_static: bool,
    is_async: bool,
    is_override: bool,
    is_private: bool,
    /// `public` is the default visibility; accepted for TypeScript familiarity.
    is_public: bool,
    is_protected: bool,
    is_getter: bool,
    is_setter: bool,
    /// `declare name: T;` (a class field TypeScript emits no initializer for).
    is_declare: bool,
    /// `abstract name(): T;`: a method without a body (in an `abstract class`).
    is_abstract: bool,
    /// `unsafe name() { … }`: an unsafe method (docs/internals/design/c-ffi.md).
    is_unsafe: bool,
}

impl Modifiers {
    /// Modifiers other than the visibility of a constructor.
    fn any_but_visibility(&self) -> bool {
        self.readonly
            || self.is_static
            || self.is_async
            || self.is_override
            || self.is_getter
            || self.is_setter
            || self.is_declare
            || self.is_abstract
            || self.is_unsafe
    }

    fn ctor_visibility(&self) -> CtorVisibility {
        if self.is_private {
            CtorVisibility::Private
        } else if self.is_protected {
            CtorVisibility::Protected
        } else {
            CtorVisibility::Public
        }
    }
}

/// One member of a `struct`/`class`/`extend` body.
pub(super) enum Member {
    Field(Field),
    Method(Method),
    /// The constructor, who may call it, and the fields its parameter properties declare.
    Constructor(FnDecl, CtorVisibility, Vec<Field>),
}

impl<'a> Parser<'a> {
    /// Modifiers are only modifiers when another name follows, so a member may be named `static`.
    fn parse_modifiers(&mut self) -> Modifiers {
        let mut m = Modifiers::default();
        // `async [Symbol.asyncDispose]()`: a symbol key also follows a modifier, and so do the
        // `*` of a generator method (`static *items()`) and a quoted name
        // (`readonly "r-o": number` in an interface).
        while Self::is_name(self.nth(1))
            || matches!(
                self.nth(1),
                Tok::LBracket
                    | Tok::Star
                    | Tok::PrivateName
                    | Tok::Str(_)
                    | Tok::Int(_)
                    | Tok::Float(_)
            )
        {
            // Only `static`, `get` and `set` apply across a line break, as in TypeScript and
            // JavaScript; any other modifier before one is the member's name (`async` / `foo()
            // {}` is a field `async` and a method `foo`).
            let across_lines = self.at_kw(Kw::Static) || self.at_word("get") || self.at_word("set");
            if !across_lines && self.line_break_after(0) {
                break;
            }
            let flag = match self.cur_kw() {
                Some(Kw::Readonly) => &mut m.readonly,
                Some(Kw::Static) => &mut m.is_static,
                Some(Kw::Async) => &mut m.is_async,
                Some(Kw::Declare) => &mut m.is_declare,
                None if self.at_word("mut") => {
                    self.reject_mut_modifier();
                    continue;
                }
                // `override` is contextual (not in the keyword list), so it arrives as an identifier.
                None if self.at_word("override") => &mut m.is_override,
                None if self.at_word("abstract") => &mut m.is_abstract,
                None if self.at_word("unsafe") => &mut m.is_unsafe,
                None if self.at_word("private") && !m.is_public && !m.is_protected => {
                    &mut m.is_private
                }
                None if self.at_word("public") && !m.is_private && !m.is_protected => {
                    &mut m.is_public
                }
                None if self.at_word("protected") && !m.is_private && !m.is_public => {
                    &mut m.is_protected
                }
                // `get name(` (or `get [Symbol.toStringTag](`) starts a getter; `get(` /
                // `get: T` are a member named `get`.
                None if self.at_word("get") && self.at_accessor_name() => &mut m.is_getter,
                None if self.at_word("set") && self.at_accessor_name() => &mut m.is_setter,
                _ => break,
            };
            if *flag {
                // `abstract abstract m()`: a name follows (the loop's condition), so this is
                // the modifier again, not the member's name (TypeScript's TS1030).
                let span = self.cur_span();
                let word = self.text(span.lo, span.hi).to_string();
                self.error(
                    format!("`{word}` modifier already seen (TypeScript's TS1030)"),
                    span,
                );
                self.bump();
                continue;
            }
            *flag = true;
            self.bump();
        }
        m
    }

    /// After `get` / `set`: is the next token a name (or the next tokens a symbol key) followed
    /// by `(`?
    pub(super) fn at_accessor_name(&mut self) -> bool {
        let key = self.member_key_len(1, true);
        match key {
            0 => self.nth(2) == Tok::LParen,
            n => self.nth(1 + n) == Tok::LParen,
        }
    }

    /// One `struct`/`class`/`extend` member.
    pub(super) fn parse_member(&mut self) -> PResult<Member> {
        let lo = self.cur_lo();
        if self.at(Tok::At) {
            return self.parse_decorated_member(lo);
        }
        if self.at_static_block() {
            return Ok(Member::Field(self.parse_static_block(lo)?));
        }
        let mods = self.parse_modifiers();
        if self.at_kw(Kw::Constructor) && self.nth(1) == Tok::LParen {
            let (ctor, fields) = self.parse_constructor(lo, &mods)?;
            return Ok(Member::Constructor(ctor, mods.ctor_visibility(), fields));
        }
        let star = self.at(Tok::Star).then(|| self.cur_span());
        if star.is_some() {
            self.bump();
        }
        let literal = self.at_literal_name();
        let name = match self.peek() {
            // A quoted method name, reported below (a quoted field name is not supported yet).
            Tok::Str(_) if matches!(self.nth(1), Tok::LParen | Tok::Lt) => self.parse_prop_key()?,
            _ => self.parse_member_name()?,
        };
        let mods = self.private_name_mods(mods, &name);
        if literal && self.at_method_start() {
            self.reject_literal_method_name(&name);
        }
        // `m?(x: T): R`: an optional method (below, once its signature is read).
        let optional = star.is_none()
            && self.at(Tok::Question)
            && matches!(self.nth(1), Tok::LParen | Tok::Lt);
        if optional {
            self.bump();
        }
        if !self.at_method_start() {
            if let Some(s) = star {
                self.error("`*` marks a generator method: expected `(`", s);
            }
            if mods.is_abstract {
                return self.abstract_property(lo, name, &mods);
            }
            self.override_field = mods.is_override.then_some(name.span);
            let of_class = self.class_type.is_some();
            return Ok(Member::Field(
                self.parse_field_rest(lo, name, &mods, of_class)?,
            ));
        }
        if mods.readonly {
            self.error("`readonly` is not allowed on methods", name.span);
        }
        if mods.is_declare {
            self.error(
                "'declare' modifier cannot appear on class elements of this kind",
                name.span,
            );
        }
        self.decorated_params = true;
        self.setter_param = mods.is_setter;
        // `this` of a static method is the class itself.
        let class = self.class_type.take_if(|_| mods.is_static);
        let sig = self.parse_sig_rest(lo, name, mods.is_async, star.is_some());
        self.class_type = class.or(self.class_type.take());
        self.setter_param = false;
        let mut sig = sig?;
        if optional && !self.at(Tok::LBrace) {
            return self.optional_method(lo, sig, &mods);
        }
        sig.is_unsafe = mods.is_unsafe;
        self.unsafe_implicit_method(&sig);
        self.check_accessor(&sig, &mods);
        if mods.is_abstract {
            return self.abstract_method(sig, &mods);
        }
        if self.at(Tok::Semi) || (!self.at(Tok::LBrace) && self.line_break_before()) {
            return self.method_overload(sig, &mods);
        }
        let body = self.parse_member_body(false)?;
        Ok(Member::Method(Method {
            decl: FnDecl {
                sig,
                body: body.into(),
                overloads: vec![],
            },
            is_static: mods.is_static,
            is_private: mods.is_private,
            is_protected: mods.is_protected,
            is_getter: mods.is_getter,
            is_setter: mods.is_setter,
            is_override: mods.is_override,
            is_abstract: false,
            is_property: false,
        }))
    }

    /// An optional method without a body (`m?(x: T): R;`, `m?<T>(x: T): T;`): a field of its
    /// function type that may be `undefined`, as in an interface; a subclass may define the
    /// method. With a body (`m?() { … }`) it is a method: the mark only widens its type.
    fn optional_method(&mut self, lo: u32, sig: FnSig, mods: &Modifiers) -> PResult<Member> {
        if sig.is_async || mods.is_getter || mods.is_setter || mods.is_unsafe {
            self.error(
                "an optional method without a body cannot be `async`, `get`, `set` or `unsafe`",
                sig.name.span,
            );
        }
        let name = sig.name.clone();
        let span = self.span_from(lo);
        self.expect_member_end()?;
        let ty = Self::method_sig_type(sig, span);
        Ok(Member::Field(Field {
            name,
            ty: super::types::or_undefined(ty),
            default: None,
            readonly: false,
            optional: true,
            is_private: mods.is_private,
            is_protected: mods.is_protected,
            is_static: mods.is_static,
            decorators: vec![],
            declared_only: true,
            span,
        }))
    }

    /// After a method signature ending in `;` or a line break: a TypeScript-form overload, attached to the
    /// method of the same name that follows (`FnDecl::overloads`).
    fn method_overload(&mut self, sig: FnSig, mods: &Modifiers) -> PResult<Member> {
        while self.eat(Tok::Semi) {}
        if mods.is_getter || mods.is_setter {
            self.error("an accessor cannot be overloaded", sig.name.span);
        }
        self.signature_defaults(&sig);
        if self.at(Tok::RBrace) || self.at(Tok::Eof) {
            self.missing_implementation(&sig.name);
            return Err(Fail);
        }
        match self.parse_member()? {
            Member::Method(mut m) if m.decl.sig.name.name == sig.name.name => {
                // TypeScript's TS2387 / TS2388, at the implementation.
                if m.is_static != mods.is_static && m.decl.overloads.is_empty() {
                    let msg = match mods.is_static {
                        true => "this method's overload signatures are `static`, so it must be `static` too (TypeScript's TS2387)",
                        false => "this method's overload signatures are not `static`, so it must not be `static` either (TypeScript's TS2388)",
                    };
                    self.error(msg, m.decl.sig.name.span);
                }
                if (m.is_private, m.is_protected) != (mods.is_private, mods.is_protected) {
                    self.error(
                        "overload signatures must all be public, private or protected (TypeScript's TS2385)",
                        sig.name.span,
                    );
                }
                self.overloads_agree_on_unsafe([&sig], &m.decl.sig);
                m.decl.overloads.insert(0, sig);
                Ok(Member::Method(m))
            }
            Member::Method(m) => {
                self.wrong_implementation_name(&sig.name, m.decl.sig.name.span);
                Ok(Member::Method(m))
            }
            other => {
                self.missing_implementation(&sig.name);
                Ok(other)
            }
        }
    }

    /// A member named `#x` is private (ES private name): `private` / `public` on it are errors
    /// (TS18010), and `#constructor` is reserved (TS18012).
    fn private_name_mods(&mut self, mut mods: Modifiers, name: &Ident) -> Modifiers {
        if !name.is_private_name() {
            return mods;
        }
        if mods.is_private || mods.is_public || mods.is_protected {
            self.error(
                "an accessibility modifier cannot be used with a private name",
                name.span,
            );
        }
        if name.name == "#constructor" {
            self.error("'#constructor' is a reserved word", name.span);
        }
        mods.is_private = true;
        mods.is_protected = false;
        mods
    }

    /// Accessor shapes: a getter takes no parameters or type parameters (its type may be
    /// inferred from its body, as for other methods); a setter takes exactly one parameter and
    /// declares no return type. Neither is `async`.
    fn check_accessor(&mut self, sig: &FnSig, mods: &Modifiers) {
        let span = sig.name.span;
        if mods.is_getter && mods.is_setter {
            self.error("a member cannot be both a getter and a setter", span);
            return;
        }
        let what = match (mods.is_getter, mods.is_setter) {
            (true, _) => "getter",
            (_, true) => "setter",
            _ => return,
        };
        if mods.is_getter && (!sig.params.is_empty() || !sig.generics.is_empty()) {
            self.error("a getter cannot have parameters", span);
        }
        if mods.is_setter && (sig.params.len() != 1 || !sig.generics.is_empty()) {
            self.error("a setter must have exactly one parameter", span);
        }
        if mods.is_setter && sig.ret.is_some() {
            self.error("a setter cannot have a return type", span);
        }
        if sig.is_async {
            self.error(format!("a {what} cannot be `async`"), span);
        }
        if sig.is_generator {
            self.error(format!("a {what} cannot be a generator"), span);
        }
    }

    /// After a member name: `(` or `<` starts a method signature.
    fn at_method_start(&mut self) -> bool {
        self.at(Tok::LParen) || self.at(Tok::Lt)
    }

    /// `[?]: Type [= default] ;` after a field name.
    fn parse_field_rest(
        &mut self,
        lo: u32,
        name: Ident,
        mods: &Modifiers,
        of_class: bool,
    ) -> PResult<Field> {
        let optional = self.eat(Tok::Question);
        // `x!: T`: the program says that `x` is set before it is read, as for `let x!: T`.
        // Whether something sets it is checked like any field's.
        let sure = (!optional && of_class && self.at(Tok::Bang) && self.nth(1) == Tok::Colon)
            .then(|| self.cur_span());
        if sure.is_some() {
            self.bump();
        }
        if !optional && self.at(Tok::Eq) {
            return self.parse_untyped_field(lo, name, mods);
        }
        if !self.eat(Tok::Colon) {
            self.error_expected(if optional { "`:`" } else { "`:` or `(`" });
            return Err(Fail);
        }
        // `override x: T`: the base class's `x` is found by its name with or without the word.
        if mods.is_async || mods.is_getter || mods.is_setter || mods.is_unsafe {
            self.error(
                "`async`, `get`, `set` and `unsafe` are not allowed on fields",
                name.span,
            );
        }
        let ty = self.parse_type()?;
        let default = if self.eat(Tok::Eq) {
            Some(self.parse_assign()?)
        } else {
            None
        };
        if let Some(d) = &default {
            self.name_fn(&name.name, d);
        }
        if let Some(at) = sure {
            if mods.is_static {
                self.error("a static field cannot have a `!` (TypeScript's TS1255)", at);
            } else if default.is_some() {
                self.error(
                    "a field with a value cannot have a `!` (TypeScript's TS1263)",
                    at,
                );
            }
        }
        if let (true, Some(d)) = (mods.is_declare, &default) {
            self.error("initializers are not allowed in ambient contexts", d.span);
        }
        let span = self.span_from(lo);
        self.expect_member_end()?;
        Ok(Field {
            name,
            ty,
            default,
            readonly: mods.readonly,
            optional,
            is_private: mods.is_private,
            is_protected: mods.is_protected,
            is_static: mods.is_static,
            decorators: vec![],
            declared_only: mods.is_declare,
            span,
        })
    }

    /// `name = init;`: the type comes from the initializer (`field_types`).
    fn parse_untyped_field(&mut self, lo: u32, name: Ident, mods: &Modifiers) -> PResult<Field> {
        self.bump(); // =
        let default = self.parse_assign()?;
        self.name_fn(&name.name, &default);
        let ty = super::field_types::field_type_of(&default);
        let span = self.span_from(lo);
        self.expect_member_end()?;
        Ok(Field {
            name,
            ty,
            default: Some(default),
            readonly: mods.readonly,
            optional: false,
            is_private: mods.is_private,
            is_protected: mods.is_protected,
            is_static: mods.is_static,
            decorators: vec![],
            declared_only: false,
            span,
        })
    }

    /// A field or interface member ends with `;`, `,` or the closing `}`.
    pub(super) fn expect_member_end(&mut self) -> PResult<()> {
        // A line break ends a member too (TypeScript's automatic semicolon insertion).
        if self.eat(Tok::Semi)
            || self.eat(Tok::Comma)
            || self.at(Tok::RBrace)
            || self.line_break_before()
        {
            return Ok(());
        }
        self.error_expected("`;`");
        Err(Fail)
    }

    fn parse_constructor(&mut self, lo: u32, mods: &Modifiers) -> PResult<(FnDecl, Vec<Field>)> {
        let name = self.take_ident();
        if mods.any_but_visibility() {
            self.error(
                "a constructor can only be `public`, `protected` or `private`",
                name.span,
            );
        }
        let queries = self.queries;
        let (mut params, mut fields) = self.parse_ctor_params()?;
        if self.queried_since(queries) {
            let known = super::param_queries::of_params(&mut params);
            for f in &mut fields {
                super::param_queries::in_type(&mut f.ty, &known);
            }
        }
        if self.at(Tok::Colon) {
            let span = self.cur_span();
            self.error("a constructor cannot have a return type", span);
            self.bump();
            self.parse_type()?;
        }
        let throws = self.parse_throws_clause()?;
        if self.at(Tok::Semi) {
            self.error(
                "constructor overloads are not supported yet: write one constructor whose parameters take every form (`a: string | number`)",
                name.span,
            );
            return Err(Fail);
        }
        let sig = FnSig {
            name,
            generics: vec![],
            params,
            ret: None,
            throws: throws.map(Box::new),
            is_async: false,
            is_unsafe: false,
            is_decorator: false,
            decorators: vec![],
            generator: None,
            host: None,
            c: None,
            is_generator: false,
            this_param: None,
            span: self.span_from(lo),
        };
        let mut body = self.parse_member_body(true)?;
        self.store_param_props(&mut body, &fields);
        Ok((
            FnDecl {
                sig,
                body: body.into(),
                overloads: vec![],
            },
            fields,
        ))
    }

    /// Interface member: a field (`name[?]: T;`) or a method signature, optionally with a
    /// default body (`[mut] [async] name(): R { ... }`).
    pub(super) fn parse_interface_member(&mut self, decl: &mut InterfaceDecl) -> PResult<()> {
        let lo = self.cur_lo();
        let mods = self.parse_modifiers();
        if self.at(Tok::Star) {
            let span = self.cur_span();
            self.error(
                "interface methods cannot be generators: declare the method's return type (`Generator<T>`), and write `*name()` in the implementing class",
                span,
            );
            self.bump();
        }
        let literal = self.at_literal_name();
        let name = match self.peek() {
            Tok::Str(_) => self.parse_prop_key()?,
            _ => self.parse_member_name()?,
        };
        if mods.is_unsafe {
            self.error(
                "interface members can't be `unsafe`: a call through the interface would need no `unsafe` block",
                name.span,
            );
        }
        if literal && self.at_method_start() {
            self.reject_literal_method_name(&name);
        }
        if mods.is_protected {
            self.error(
                "'protected' modifier cannot appear on a type member (TypeScript's TS1070)",
                name.span,
            );
        }
        self.reject_private_name(&name);
        if self.at(Tok::Question) && matches!(self.nth(1), Tok::LParen | Tok::Lt) {
            // `m?(x: T): R`: an optional member of function type, `m?: (x: T) => R`.
            self.bump();
            let ty = self.parse_method_sig_type(lo, &name)?;
            let span = self.span_from(lo);
            self.expect_member_end()?;
            decl.fields.push(Field {
                name,
                ty: super::types::or_undefined(ty),
                default: None,
                readonly: false,
                optional: true,
                is_private: false,
                is_protected: false,
                is_static: false,
                decorators: vec![],
                declared_only: false,
                span,
            });
            return Ok(());
        }
        if !self.at_method_start() {
            let field = self.parse_field_rest(lo, name, &mods, false)?;
            if let Some(default) = &field.default {
                self.error("interface fields cannot have a default value", default.span);
            }
            if mods.is_private || mods.is_static || mods.is_override {
                self.error(
                    "interface fields cannot be `private`, `static` or `override`",
                    field.name.span,
                );
            }
            decl.fields.push(field);
            return Ok(());
        }
        if mods.readonly
            || mods.is_static
            || mods.is_override
            || mods.is_private
            || mods.is_abstract
        {
            self.error(
                "`readonly`, `static`, `override`, `private` and `abstract` are not allowed on interface methods",
                name.span,
            );
        }
        let sig = self.parse_sig_rest(lo, name, mods.is_async, false)?;
        self.check_accessor(&sig, &mods);
        let body = if self.at(Tok::LBrace) {
            Some(self.parse_body_of(false)?)
        } else {
            self.expect_member_end()?;
            None
        };
        decl.methods.push(InterfaceMethod {
            sig,
            body: body.map(Body::from),
            is_getter: mods.is_getter,
            is_setter: mods.is_setter,
        });
        Ok(())
    }
}
