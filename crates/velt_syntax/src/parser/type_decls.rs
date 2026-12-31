//! Nominal type declarations and their headers: `struct`/`class` (generics, `extends`,
//! `implements`), `interface`, `extend` blocks and `enum` (numeric or string members).
//! The members inside the bodies are parsed by `members`.

use super::members::Member;
use super::{Fail, PResult, Parser};
use crate::ast::*;
use crate::lexer::{Kw, Tok};
use velt_common::Span;

impl<'a> Parser<'a> {
    /// A struct has no subclasses, so `protected` would mean `private`.
    fn reject_protected(&mut self, member: &Member) {
        let name = match member {
            Member::Field(f) if f.is_protected => &f.name,
            Member::Method(m) if m.is_protected => &m.decl.sig.name,
            _ => return,
        };
        self.error(
            "a `struct` has no `protected` members: nothing extends it, so use `private`",
            name.span,
        );
    }

    /// Loops over `{ member* }`, skipping `;`/`,` separators; `member` parses one member.
    fn parse_members(&mut self, mut member: impl FnMut(&mut Self) -> PResult<()>) -> PResult<()> {
        self.expect(Tok::LBrace)?;
        loop {
            match self.peek() {
                Tok::RBrace => {
                    self.bump();
                    return Ok(());
                }
                Tok::Eof => {
                    self.error_expected("`}`");
                    return Ok(());
                }
                Tok::Semi | Tok::Comma => self.bump(),
                _ => {
                    self.member_with_recovery(&mut member);
                }
            }
        }
    }

    /// `struct|class Name<T> [extends Base<T>] [implements A, B] { members }`
    pub(super) fn parse_type_decl(&mut self, is_class: bool) -> PResult<TypeDecl> {
        self.bump(); // struct / class
        let name = self.parse_decl_name()?;
        self.parse_type_decl_rest(name, is_class, false)
    }

    /// At `abstract class` (no line break after `abstract`, as in TypeScript).
    pub(super) fn at_abstract_class(&mut self) -> bool {
        self.at_word("abstract") && self.nth(1) == Tok::Kw(Kw::Class) && !self.line_break_after(0)
    }

    /// `abstract class Name … { members }`
    pub(super) fn parse_abstract_class(&mut self) -> PResult<TypeDecl> {
        self.bump(); // abstract
        self.bump(); // class
        let name = self.parse_decl_name()?;
        self.parse_type_decl_rest(name, true, true)
    }

    /// At `const K = class` / `let K = class`: a class expression bound to a variable.
    pub(super) fn at_class_binding(&mut self) -> bool {
        !self.for_js
            && Self::is_ident_like(self.nth(1))
            && self.nth(2) == Tok::Eq
            && self.nth(3) == Tok::Kw(Kw::Class)
    }

    /// `const K = class [K] … { … };`: the class `K`. A class expression's own name, if any,
    /// must be the variable's (it names the class, also in `console.log`).
    pub(super) fn parse_class_binding(&mut self) -> PResult<TypeDecl> {
        self.bump(); // const / let
        let name = self.parse_binding_ident()?;
        self.bump(); // =
        self.bump(); // class
        if self.at_ident_like() && !self.at_kw(Kw::Extends) && !self.at_kw(Kw::Implements) {
            let own = self.take_ident();
            if own.name != name.name {
                self.error(
                    format!(
                        "a named class expression must have the name of the variable it initializes: declare `class {} {{ … }}`, or write `const {} = class {{ … }}`",
                        own.name, name.name
                    ),
                    own.span,
                );
            }
        }
        let decl = self.parse_type_decl_rest(name, true, false)?;
        // The `;` after the class body may be left out, as after a declaration.
        self.eat(Tok::Semi);
        Ok(decl)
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

    fn parse_type_decl_rest(
        &mut self,
        name: Ident,
        is_class: bool,
        is_abstract: bool,
    ) -> PResult<TypeDecl> {
        let generics = self.parse_generic_params()?;
        let extends = self.parse_class_extends(is_class)?;
        let mut implements = Vec::new();
        if self.eat_kw(Kw::Implements) {
            implements = self.parse_type_list()?;
        }
        let mut decl = TypeDecl {
            name,
            generics,
            extends,
            implements,
            fields: vec![],
            constructor: None,
            ctor_visibility: CtorVisibility::Public,
            methods: vec![],
            is_abstract,
            c_type: false,
            c_struct: false,
            decorators: vec![],
        };
        let class = is_class.then(|| instance_type(&decl));
        let outer = std::mem::replace(&mut self.class_type, class);
        let no_super = std::mem::take(&mut self.no_super);
        let members = self.parse_members(|p| {
            let member = p.parse_member()?;
            if !is_class {
                p.reject_private_name(member_name(&member));
                p.reject_protected(&member);
            }
            if let Member::Method(m) = &member {
                if m.is_abstract && !is_abstract {
                    let msg = match is_class {
                        true => "abstract methods can only appear in an abstract class (TypeScript's TS1244): declare `abstract class`",
                        false => "only classes can have abstract methods",
                    };
                    p.error(msg, m.decl.sig.name.span);
                }
            }
            if let (Some(at), None) = (p.override_field.take(), &decl.extends) {
                p.error(
                    "`override` is not allowed on fields of a class that does not extend another (TypeScript's TS4112)",
                    at,
                );
            }
            p.add_type_member(&mut decl, member);
            if let Some(setter) = p.abstract_setter.take() {
                p.add_type_member(&mut decl, Member::Method(setter));
            }
            Ok(())
        });
        self.class_type = outer;
        self.no_super = no_super;
        members?;
        let class = instance_type(&decl);
        self.type_setters(&mut decl.methods, &decl.fields, Some(&class));
        Ok(decl)
    }

    /// `extends Base<T>`: one base class. On a struct, or with several bases, the clause is
    /// reported and (for structs) dropped, but still parsed so the declaration is checked.
    fn parse_class_extends(&mut self, is_class: bool) -> PResult<Option<TypeExpr>> {
        if !self.at_kw(Kw::Extends) {
            return Ok(None);
        }
        let span = self.cur_span();
        self.bump();
        let base = self.parse_heritage_type()?;
        if self.at(Tok::Comma) {
            let span = self.cur_span();
            self.error(
                "a class can extend at most one class (use `implements` for interfaces)",
                span,
            );
            self.bump();
            self.parse_type_list()?;
        }
        if !is_class {
            self.error(
                "a struct cannot use `extends` (structs have no inheritance; use `implements`)",
                span,
            );
            return Ok(None);
        }
        Ok(Some(base))
    }

    fn add_type_member(&mut self, decl: &mut TypeDecl, member: Member) {
        match member {
            Member::Field(f) => decl.fields.push(f),
            Member::Method(m) => decl.methods.push(m),
            Member::Constructor(c, visibility, fields) => {
                if decl.constructor.is_some() {
                    self.error("duplicate constructor", c.sig.name.span);
                }
                decl.constructor = Some(c);
                decl.ctor_visibility = visibility;
                // Parameter properties come before the declared fields, as TypeScript emits
                // them as the first class fields (ES2022 / `useDefineForClassFields`): that
                // order shows in `console.log`, `JSON.stringify` and `Object.keys`.
                decl.fields.splice(0..0, fields);
            }
        }
    }

    /// TS18016: an ES private name outside a class body (a struct, an interface, an `extend`
    /// block, an object literal).
    pub(super) fn reject_private_name(&mut self, name: &Ident) {
        if name.is_private_name() {
            self.error("private names are only allowed in class bodies", name.span);
        }
    }

    /// A type in `extends` / `implements`, an expression with type arguments in TypeScript: its
    /// type arguments may start on the next line (`extends Base` / `<T>`).
    fn parse_heritage_type(&mut self) -> PResult<TypeExpr> {
        self.type_args_any_line = true;
        let ty = self.parse_type_no_union();
        self.type_args_any_line = false;
        ty
    }

    /// `A, B<T>, C` (no unions).
    fn parse_type_list(&mut self) -> PResult<Vec<TypeExpr>> {
        let mut out = vec![self.parse_heritage_type()?];
        while self.eat(Tok::Comma) {
            out.push(self.parse_heritage_type()?);
        }
        Ok(out)
    }

    /// `interface Name<T> extends A, B { field: T; method(): R; withDefault(): R { ... } }`
    pub(super) fn parse_interface(&mut self) -> PResult<ItemKind> {
        let lo = self.cur_lo();
        self.bump(); // interface
        let name = self.parse_ident()?;
        let generics = self.parse_generic_params()?;
        let mut extends = Vec::new();
        if self.eat_kw(Kw::Extends) {
            extends = self.parse_type_list()?;
        }
        self.parse_interface_body(lo, name, generics, extends)
    }

    /// The `{ members }` of an interface (also of a type alias of an object type with
    /// accessors, `type_members::parse_type_alias_item`).
    pub(super) fn parse_interface_body(
        &mut self,
        lo: u32,
        name: Ident,
        generics: Vec<GenericParam>,
        extends: Vec<TypeExpr>,
    ) -> PResult<ItemKind> {
        let mut decl = InterfaceDecl {
            name,
            generics,
            extends,
            fields: vec![],
            methods: vec![],
            call_sigs: vec![],
        };
        let mut index = None;
        self.parse_members(|p| {
            let lo = p.cur_lo();
            let readonly = p.at(Tok::Kw(Kw::Readonly))
                && p.nth(1) == Tok::LBracket
                && Self::is_name(p.nth(2))
                && p.nth(3) == Tok::Colon;
            if readonly {
                p.bump();
            }
            if p.at_index_signature() {
                let sig = p.parse_index_signature(lo, readonly)?;
                match sig.pattern_name() {
                    Some(name) => decl.fields.push(Field {
                        name,
                        ty: sig.value,
                        default: None,
                        readonly,
                        optional: true,
                        is_private: false,
                        is_protected: false,
                        is_static: false,
                        decorators: vec![],
                        declared_only: false,
                        span: sig.span,
                    }),
                    None => p.add_index_signature(&mut index, sig),
                }
                return p.expect_member_end();
            }
            if let Some(sig) = p.parse_call_signature()? {
                decl.call_sigs.push(sig);
                return p.expect_member_end();
            }
            p.parse_interface_member(&mut decl)
        })?;
        let Some(index) = index else {
            return Ok(ItemKind::Interface(decl));
        };
        // An interface with an index signature is the object type it spells out (a type alias):
        // with methods or `extends` that is not supported yet.
        if !decl.methods.is_empty() || !decl.extends.is_empty() {
            self.error(
                format!(
                    "an interface with an index signature and {} is not supported yet (#937)",
                    if decl.extends.is_empty() {
                        "methods"
                    } else {
                        "`extends`"
                    }
                ),
                index.span,
            );
            return Ok(ItemKind::Interface(decl));
        }
        let fields = decl
            .fields
            .into_iter()
            .map(|f| ObjectTypeField {
                name: f.name,
                // An object type's optional field has the `| undefined` an interface's leaves out.
                ty: if f.optional {
                    super::types::or_undefined(f.ty)
                } else {
                    f.ty
                },
                optional: f.optional,
                readonly: f.readonly,
                span: f.span,
                accessors: vec![],
            })
            .collect();
        let span = self.span_from(lo);
        let mut ty = TypeExpr {
            kind: index.into_type(fields),
            span,
        };
        if !decl.call_sigs.is_empty() {
            ty = TypeExpr {
                kind: TypeExprKind::Callable {
                    sigs: decl.call_sigs,
                    members: Box::new(ty),
                },
                span,
            };
        }
        Ok(ItemKind::TypeAlias(TypeAlias {
            name: decl.name,
            generics: decl.generics,
            ty,
        }))
    }

    /// Is the cursor at an `extend` block? `extend` is contextual: a type name or `<` must follow.
    pub(super) fn at_extend(&mut self) -> bool {
        self.at_word("extend") && (self.nth(1) == Tok::Lt || Self::is_ident_like(self.nth(1)))
    }

    /// `extend<T> Target<T> { methods }` — only methods may be added.
    pub(super) fn parse_extend(&mut self) -> PResult<ExtendDecl> {
        self.bump(); // extend
        let generics = self.parse_generic_params()?;
        if let Some(d) = generics.iter().find_map(|g| g.default.as_ref()) {
            self.error(
                "an `extend` block's type parameters cannot have defaults",
                d.span,
            );
        }
        let target = self.parse_type_no_union()?;
        let mut implements = Vec::new();
        if self.eat_kw(Kw::Implements) {
            implements = self.parse_type_list()?;
        }
        let mut methods = Vec::new();
        self.parse_members(|p| {
            let member = p.parse_member()?;
            p.abstract_setter = None;
            let span = match member {
                Member::Method(m) => {
                    p.reject_private_name(&m.decl.sig.name);
                    if m.is_abstract {
                        p.error(
                            "`extend` blocks cannot have abstract methods",
                            m.decl.sig.name.span,
                        );
                    }
                    methods.push(m);
                    return Ok(());
                }
                Member::Field(f) => f.span,
                Member::Constructor(c, _, _) => c.sig.name.span,
            };
            p.error("`extend` blocks can only add methods", span);
            Ok(())
        })?;
        self.type_setters(&mut methods, &[], None);
        Ok(ExtendDecl {
            generics,
            target,
            implements,
            methods,
        })
    }

    /// At `enum` or `const enum`?
    pub(super) fn at_enum(&mut self) -> bool {
        self.at_kw(Kw::Enum) || self.at_kw(Kw::Const) && self.nth(1) == Tok::Kw(Kw::Enum)
    }

    /// `enum Name { A, B = 5, C }` / `enum Dir { Up = "UP", Down = "DOWN" }`
    pub(super) fn parse_enum(&mut self) -> PResult<EnumDecl> {
        // `const enum`: TypeScript inlines its members; as a plain enum it means the same.
        self.eat(Tok::Kw(Kw::Const));
        self.bump(); // enum
        let name = self.parse_binding_ident()?;
        if self.at(Tok::Lt) {
            let span = self.cur_span();
            self.error("enums cannot be generic", span);
            return Err(Fail);
        }
        let mut variants = Vec::new();
        self.parse_members(|p| {
            variants.push(p.parse_variant()?);
            Ok(())
        })?;
        Ok(EnumDecl {
            name,
            variants,
            decorators: vec![],
        })
    }

    fn parse_variant(&mut self) -> PResult<Variant> {
        let lo = self.cur_lo();
        let name = self.parse_ident()?;
        if self.at(Tok::LParen) {
            let span = self.cur_span();
            self.diags.push(
                velt_common::Diagnostic::error("enum members cannot have payloads", span)
                    .with_note("use a discriminated union: `type Shape = { kind: \"circle\"; r: f64 } | { kind: \"empty\" };`"),
            );
            return Err(Fail);
        }
        let discriminant = if self.eat(Tok::Eq) {
            Some(self.parse_assign()?)
        } else {
            None
        };
        let span = self.span_from(lo);
        if !self.eat(Tok::Comma) && !self.at(Tok::RBrace) {
            self.error_expected("`,` or `}`");
            return Err(Fail);
        }
        Ok(Variant {
            name,
            discriminant,
            span,
        })
    }
}

/// The name a member declares (a constructor's is `constructor`).
fn member_name(m: &Member) -> &Ident {
    match m {
        Member::Field(f) => &f.name,
        Member::Method(m) => &m.decl.sig.name,
        Member::Constructor(c, _, _) => &c.sig.name,
    }
}

/// `C<T, U>`: what `this` is in class `decl`.
fn instance_type(decl: &TypeDecl) -> TypeExpr {
    let named = |id: &Ident, args: Vec<TypeExpr>| TypeExpr {
        span: id.span,
        kind: TypeExprKind::Named {
            path: vec![id.clone()],
            args,
        },
    };
    let args = (decl.generics.iter())
        .map(|g| named(&g.name, vec![]))
        .collect();
    named(&decl.name, args)
}
