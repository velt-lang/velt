//! Type expressions: named types with generic arguments, `T[]`, tuples, function types, unions,
//! literal types (`"circle"`, `-1`, `true`), object types (`{ kind: "circle"; r: f64 }`), `null`
//! and `void`; `name?: T` (optional parameters and object-type fields) as `T | undefined`.

use super::{param_queries, Fail, PResult, Parser};
use crate::ast::*;
use crate::lexer::{Kw, Tok};
use velt_common::Span;

use super::index_signatures::IndexSignature;
pub(super) use super::optional_types::{optional_param, or_undefined};

impl<'a> Parser<'a> {
    /// A union type (no conditional type at the top level). Unguarded: its callers are
    /// `parse_type`, which counts the nesting depth once for both.
    pub(super) fn parse_union_type(&mut self) -> PResult<TypeExpr> {
        let lo = self.cur_lo();
        self.eat(Tok::Pipe);
        let first = self.parse_intersection()?;
        if !self.at(Tok::Pipe) {
            return Ok(first);
        }
        let mut members = vec![first];
        while self.eat(Tok::Pipe) {
            members.push(self.parse_intersection()?);
        }
        Ok(TypeExpr {
            kind: TypeExprKind::Union(members),
            span: self.span_from(lo),
        })
    }

    /// `A & B & …` (a leading `&` is allowed), or one type without a top-level union.
    pub(super) fn parse_intersection(&mut self) -> PResult<TypeExpr> {
        let lo = self.cur_lo();
        self.eat(Tok::Amp);
        let first = self.parse_type_no_union()?;
        if !self.at(Tok::Amp) {
            return Ok(first);
        }
        let mut members = vec![first];
        while self.eat(Tok::Amp) {
            members.push(self.parse_type_no_union()?);
        }
        Ok(TypeExpr {
            kind: TypeExprKind::Intersection(members),
            span: self.span_from(lo),
        })
    }

    /// Class name after `instanceof` (generic arguments are speculative, as after `as`).
    pub(super) fn parse_instanceof_type(&mut self) -> PResult<TypeExpr> {
        if !self.at_ident_like() {
            self.error_expected("class name");
            return Err(Fail);
        }
        self.parse_named_type_with(true)
    }

    /// Primary type with `[]` suffixes (no top-level union).
    pub(super) fn parse_type_no_union(&mut self) -> PResult<TypeExpr> {
        self.guarded(|p| {
            let lo = p.cur_lo();
            if p.at_readonly_type() {
                return p.parse_readonly_type();
            }
            let prim = p.parse_type_prim()?;
            let ty = p.parse_array_suffixes(lo, prim);
            p.parse_indexed_suffixes(lo, ty)
        })
    }

    /// `T["k"]` / `T["a" | "b"]` after type `ty` (from `lo`): an indexed access (string keys
    /// only, so `x as T[0]` and the like keep their meaning), with `[]` suffixes after it.
    pub(super) fn parse_indexed_suffixes(
        &mut self,
        lo: u32,
        mut ty: TypeExpr,
    ) -> PResult<TypeExpr> {
        // `T["k"]`, `T[K]`, `T[number]`: an indexed access. As in TypeScript, the `[` must be on
        // the same line as the type (`x: T` and a statement starting with `[`).
        while self.at(Tok::LBracket) && self.nth(1) != Tok::RBracket && !self.line_break_before() {
            self.bump();
            let key = self.parse_type()?;
            self.expect(Tok::RBracket)?;
            let indexed = TypeExpr {
                kind: TypeExprKind::Indexed {
                    object: Box::new(ty),
                    key: Box::new(key),
                },
                span: self.span_from(lo),
            };
            ty = self.parse_array_suffixes(lo, indexed);
        }
        Ok(ty)
    }

    /// `readonly` as a type operator: before an array or tuple type (`readonly T[]`,
    /// `readonly [A, B]`), not a type named `readonly`.
    pub(super) fn at_readonly_type(&mut self) -> bool {
        self.at(Tok::Kw(Kw::Readonly))
            && (Self::is_ident_like(self.nth(1))
                || matches!(
                    self.nth(1),
                    Tok::LBracket | Tok::LParen | Tok::LBrace | Tok::Minus | Tok::Template(..)
                )
                || matches!(self.nth(1), Tok::Str(_) | Tok::Int(_) | Tok::Float(_))
                || matches!(
                    self.nth(1),
                    Tok::Kw(
                        Kw::Void
                            | Kw::Null
                            | Kw::Import
                            | Kw::True
                            | Kw::False
                            | Kw::This
                            | Kw::Typeof
                    )
                ))
    }

    /// `readonly T[]` (TypeScript's `ReadonlyArray<T>`, which it is parsed as) or
    /// `readonly [A, B]` (the tuple type: Velt tuples have no mutating methods). On any other
    /// type it is TypeScript's error TS1354.
    fn parse_readonly_type(&mut self) -> PResult<TypeExpr> {
        let lo = self.cur_lo();
        let kw = self.cur_span();
        self.bump(); // readonly
        let inner = self.parse_type_no_union()?;
        let span = self.span_from(lo);
        match inner.kind {
            TypeExprKind::Array(elem) => Ok(TypeExpr {
                kind: TypeExprKind::Named {
                    path: vec![Ident {
                        name: "ReadonlyArray".into(),
                        span: kw,
                    }],
                    args: vec![*elem],
                },
                span,
            }),
            TypeExprKind::Tuple { elems, .. } => Ok(TypeExpr {
                kind: TypeExprKind::Tuple {
                    elems,
                    readonly: true,
                },
                span,
            }),
            _ => {
                self.error(
                    "'readonly' type modifier is only permitted on array and tuple literal types",
                    kw,
                );
                Ok(inner)
            }
        }
    }

    pub(super) fn parse_array_suffixes(&mut self, lo: u32, mut ty: TypeExpr) -> TypeExpr {
        while self.at(Tok::LBracket) && self.nth(1) == Tok::RBracket {
            self.bump();
            self.bump();
            ty = TypeExpr {
                kind: TypeExprKind::Array(Box::new(ty)),
                span: self.span_from(lo),
            };
        }
        ty
    }

    fn parse_type_prim(&mut self) -> PResult<TypeExpr> {
        let lo = self.cur_lo();
        let span = self.cur_span();
        match self.peek() {
            Tok::Kw(Kw::Null) => {
                self.bump();
                Ok(TypeExpr {
                    kind: TypeExprKind::Null,
                    span,
                })
            }
            Tok::Kw(Kw::Void) => {
                self.bump();
                Ok(TypeExpr {
                    kind: TypeExprKind::Void,
                    span,
                })
            }
            Tok::LBracket => {
                self.bump();
                let elems = self.parse_tuple_elems()?;
                self.expect(Tok::RBracket)?;
                Ok(TypeExpr {
                    kind: TypeExprKind::Tuple {
                        elems,
                        readonly: false,
                    },
                    span: self.span_from(lo),
                })
            }
            Tok::LParen => self.parse_fn_or_paren_type(),
            // `<T>(x: T) => T`: a generic function type.
            Tok::Lt => {
                let type_params = self.parse_generic_params()?;
                let fn_lo = self.cur_lo();
                let ty = Box::new(self.parse_fn_type(fn_lo)?);
                Ok(TypeExpr {
                    kind: TypeExprKind::GenericFunction { type_params, ty },
                    span: self.span_from(lo),
                })
            }
            // `new (a: A) => R`: a construct signature; `abstract new (a: A) => R` also takes
            // abstract classes.
            Tok::Kw(Kw::New) if matches!(self.nth(1), Tok::LParen | Tok::Lt) => {
                self.parse_construct_type(lo, false)
            }
            Tok::Ident
                if self.at_word("abstract")
                    && self.nth(1) == Tok::Kw(Kw::New)
                    && matches!(self.nth(2), Tok::LParen | Tok::Lt)
                    && !self.line_break_after(0) =>
            {
                self.bump(); // abstract
                self.parse_construct_type(lo, true)
            }
            Tok::LBrace => self.parse_object_type(),
            _ if self.at_literal_type() => {
                let negative = self.eat(Tok::Minus);
                let lit = self.literal_at_cursor().expect("ICE: literal type token");
                self.bump();
                Ok(TypeExpr {
                    kind: TypeExprKind::Literal(SignedLit { lit, negative }),
                    span: self.span_from(lo),
                })
            }
            Tok::Ident if self.at_word("undefined") => {
                self.bump();
                Ok(TypeExpr {
                    kind: TypeExprKind::Undefined,
                    span,
                })
            }
            Tok::Kw(Kw::Typeof) => self.parse_type_query(),
            Tok::Kw(Kw::Import) if self.at_import_type() => self.parse_named_type(),
            Tok::Template(..) => self.parse_template_type(),
            Tok::Ident if self.at_word("infer") && Self::is_ident_like(self.nth(1)) => {
                self.parse_infer_type(lo)
            }
            // The polymorphic `this` type (`m(): this`): the type named `this`, which sema
            // resolves to the class of the method.
            Tok::Kw(Kw::This) => {
                self.bump();
                Ok(TypeExpr {
                    kind: TypeExprKind::Named {
                        path: vec![Ident {
                            name: "this".into(),
                            span,
                        }],
                        args: vec![],
                    },
                    span,
                })
            }
            _ if self.at_keyof() => {
                self.bump(); // keyof
                let inner = self.parse_type_no_union()?;
                Ok(TypeExpr {
                    kind: TypeExprKind::KeyOf(Box::new(inner)),
                    span: self.span_from(lo),
                })
            }
            _ if self.at_weak() => {
                self.bump(); // weak
                let inner = self.parse_type_no_union()?;
                Ok(TypeExpr {
                    kind: TypeExprKind::Weak(Box::new(inner)),
                    span: self.span_from(lo),
                })
            }
            t if Self::is_ident_like(t) => self.parse_named_type(),
            _ => {
                self.error_expected("type");
                Err(Fail)
            }
        }
    }

    /// `weak` as a type operator (`weak Node | null`), not a type named `weak`: the word followed,
    /// on the same line, by a type name or `(`. A line break ends a type named `weak` in a member
    /// or declaration written without semicolons (`a: weak` then `b: number`); so does a word that
    /// may follow a whole type (`x as weak as T`, `satisfies`, `is`, `extends`, `implements`, `in`,
    /// `of`), `{`, which may open a body (`f(): weak { … }`), and `[` (`weak[]`). Like `keyof`, it
    /// binds tighter than `|` and `&`.
    pub(super) fn at_weak(&mut self) -> bool {
        const AFTER_A_TYPE: [&str; 7] =
            ["as", "satisfies", "is", "extends", "implements", "in", "of"];
        if !self.at_word("weak") || self.line_break_after(0) {
            return false;
        }
        match self.nth(1) {
            Tok::LParen => true,
            Tok::Ident => !AFTER_A_TYPE.iter().any(|w| self.nth_word(1, w)),
            _ => false,
        }
    }

    /// `keyof` as a type operator (not a type named `keyof`).
    pub(super) fn at_keyof(&mut self) -> bool {
        self.at_word("keyof")
            && (Self::is_ident_like(self.nth(1))
                || matches!(
                    self.nth(1),
                    Tok::Kw(Kw::Typeof | Kw::Import) | Tok::LBrace | Tok::LParen | Tok::LBracket
                ))
    }

    /// `typeof x` / `typeof ns.f` / `typeof obj.field` / `typeof import("m").x` in a type (a type
    /// query). `typeof import("m")` of a whole module and type arguments after the name
    /// (`typeof f<string>`) are not supported yet: they are reported here and parsed as an empty
    /// query, which sema skips.
    fn parse_type_query(&mut self) -> PResult<TypeExpr> {
        let lo = self.cur_lo();
        self.bump(); // typeof
        self.queries += 1;
        let mut path = if self.at_import_type() {
            let head = self.parse_import_type_head()?;
            if !self.at(Tok::Dot) {
                let span = self.span_from(lo);
                if !self.for_js {
                    self.error(
                        "`typeof import(...)` of a whole module is not supported yet (#936)",
                        span,
                    );
                }
                return Ok(TypeExpr {
                    kind: TypeExprKind::Query(vec![]),
                    span,
                });
            }
            vec![head]
        } else if self.at(Tok::Kw(Kw::This)) {
            let span = self.cur_span();
            self.bump();
            vec![Ident {
                name: "this".into(),
                span,
            }]
        } else {
            // `typeof NAME` of a build-time constant (`define`) is the type of its literal.
            if let Some(lit) = self.define_at_cursor() {
                if !(self.nth(1) == Tok::Dot || self.nth(1) == Tok::Lt) {
                    let span = self.cur_span();
                    let named = |name: &str| TypeExprKind::Named {
                        path: vec![Ident {
                            name: name.into(),
                            span,
                        }],
                        args: vec![],
                    };
                    let kind = match lit {
                        Lit::Bool(_) => named("boolean"),
                        Lit::Str(_) => named("string"),
                        Lit::Int { .. } | Lit::Float { .. } => named("number"),
                        Lit::Null => TypeExprKind::Null,
                        Lit::Undefined => TypeExprKind::Undefined,
                    };
                    self.bump();
                    return Ok(TypeExpr {
                        kind,
                        span: self.span_from(lo),
                    });
                }
            }
            vec![self.parse_ident()?]
        };
        while self.at(Tok::Dot) && Self::is_name(self.nth(1)) {
            self.bump();
            path.push(self.take_ident());
        }
        if self.at(Tok::Lt) {
            let args_lo = self.cur_lo();
            let args = self.speculate(|p| p.parse_type_args());
            if args.is_some() {
                let span = self.span_from(args_lo);
                self.error(
                    "type arguments after `typeof f` (an instantiation expression) are not supported yet (#936)",
                    span,
                );
                path.clear();
            }
        }
        Ok(TypeExpr {
            kind: TypeExprKind::Query(path),
            span: self.span_from(lo),
        })
    }

    /// A string / number / `true` / `false` literal (numbers may have a leading `-`).
    fn at_literal_type(&mut self) -> bool {
        match self.peek() {
            Tok::Str(_) | Tok::Int(_) | Tok::Float(_) | Tok::Kw(Kw::True) | Tok::Kw(Kw::False) => {
                true
            }
            Tok::Minus => matches!(self.nth(1), Tok::Int(_) | Tok::Float(_)),
            _ => false,
        }
    }

    /// `{ name: T; readonly other?: U }` (`,` also separates fields; a trailing separator is
    /// allowed).
    fn parse_object_type(&mut self) -> PResult<TypeExpr> {
        let lo = self.cur_lo();
        self.expect(Tok::LBrace)?;
        if self.at_mapped_type() {
            return self.parse_mapped_type(lo);
        }
        let mut fields = Vec::new();
        let mut index: Option<IndexSignature> = None;
        let mut sigs = vec![];
        while !self.at(Tok::RBrace) {
            let flo = self.cur_lo();
            // `readonly` is a modifier only when a field name follows (a field may be named
            // `readonly`).
            let readonly = self.at(Tok::Kw(Kw::Readonly))
                && !matches!(
                    self.nth(1),
                    Tok::Colon | Tok::Question | Tok::Semi | Tok::Comma | Tok::RBrace
                );
            if readonly {
                self.bump();
            }
            if self.at_index_signature() {
                let sig = self.parse_index_signature(flo, readonly)?;
                match sig.pattern_name() {
                    Some(name) => fields.push(ObjectTypeField {
                        name,
                        ty: or_undefined(sig.value),
                        optional: true,
                        readonly,
                        span: sig.span,
                        accessors: vec![],
                    }),
                    None => self.add_index_signature(&mut index, sig),
                }
                if !self.eat_type_member_end() {
                    break;
                }
                continue;
            }
            if let Some(sig) = self.parse_call_signature()? {
                sigs.push(sig);
                if !self.eat_type_member_end() {
                    break;
                }
                continue;
            }
            if let Some(accessor) = self.parse_type_accessor(flo)? {
                self.add_type_accessor(&mut fields, accessor, readonly);
                self.accessor_type = Some(lo);
                if !self.eat_type_member_end() {
                    break;
                }
                continue;
            }
            let name = self.parse_prop_key()?;
            let optional = self.eat(Tok::Question);
            let mut ty = if self.at(Tok::LParen) || self.at(Tok::Lt) {
                self.parse_method_sig_type(flo, &name)?
            } else {
                self.expect(Tok::Colon)?;
                self.parse_type()?
            };
            if optional {
                ty = or_undefined(ty);
            }
            fields.push(ObjectTypeField {
                name,
                ty,
                optional,
                readonly,
                span: self.span_from(flo),
                accessors: vec![],
            });
            if !self.eat_type_member_end() {
                break;
            }
        }
        self.expect(Tok::RBrace)?;
        let span = self.span_from(lo);
        let kind = match index {
            Some(ix) => ix.into_type(fields),
            None => TypeExprKind::Object(fields),
        };
        let ty = TypeExpr { kind, span };
        if sigs.is_empty() {
            return Ok(ty);
        }
        Ok(TypeExpr {
            kind: TypeExprKind::Callable {
                sigs,
                members: Box::new(ty),
            },
            span,
        })
    }

    /// A method signature in an object type or an optional one in an interface (`m(x: T): R`,
    /// `m?(x: T): R`), after its name: a field of function type `(x: T) => R`; a generic one
    /// (`m<T>(x: T): T`, `m?<T>(x: T): T`) is a field of generic function type `<T>(x: T) => T`.
    pub(super) fn parse_method_sig_type(&mut self, lo: u32, name: &Ident) -> PResult<TypeExpr> {
        let sig = self.parse_sig_rest(lo, name.clone(), false, false)?;
        let span = self.span_from(lo);
        Ok(Self::method_sig_type(sig, span))
    }

    /// The function type of method signature `sig` (`parse_method_sig_type`), spanning `span`.
    pub(super) fn method_sig_type(sig: FnSig, span: Span) -> TypeExpr {
        let ret = sig.ret.unwrap_or(TypeExpr {
            kind: TypeExprKind::Void,
            span: Span::new(span.file, span.hi, span.hi),
        });
        let ty = TypeExpr {
            kind: TypeExprKind::Function {
                rest: sig.params.last().is_some_and(|p| p.rest),
                params: sig.params.into_iter().map(|p| p.ty).collect(),
                ret: Box::new(ret),
                throws: sig.throws,
            },
            span,
        };
        if sig.generics.is_empty() {
            return ty;
        }
        TypeExpr {
            kind: TypeExprKind::GenericFunction {
                type_params: sig.generics,
                ty: Box::new(ty),
            },
            span,
        }
    }

    /// `(a: A) => R` when `=>` follows the matching `)`, else a parenthesized type `(A | B)`.
    /// Deciding by lookahead (not by trying the function type first) keeps nested parentheses
    /// linear: a failed attempt would re-parse everything inside once more per level.
    ///
    /// A `(` right after the `(` starts a parenthesized type even when `=>` follows, as in
    /// TypeScript (no parameter starts with `(`): in an arrow's return type,
    /// `(): (() => void) => body` returns `() => void`. In an arrow's result type the `=>` may be
    /// the arrow's own (`(): (string[]) => body`, `result_types`).
    fn parse_fn_or_paren_type(&mut self) -> PResult<TypeExpr> {
        let lo = self.cur_lo();
        if self.nth(1) != Tok::LParen
            && self.after_matching_paren(0) == Some(Tok::FatArrow)
            && (!self.arrow_result || self.starts_fn_type())
        {
            return self.parse_fn_type(lo);
        }
        self.bump(); // (
        let mut t = self.parse_type()?;
        self.expect(Tok::RParen)?;
        t.span = self.span_from(lo);
        Ok(t)
    }

    /// `(a: A, B, ...xs: T[]) => R [throws E]` (from `lo`) — parameter names (or destructuring
    /// patterns, `[a, b]: [A, B]`) are optional and dropped.
    fn parse_fn_type(&mut self, lo: u32) -> PResult<TypeExpr> {
        let queries = self.queries;
        let mut named = vec![];
        self.expect(Tok::LParen)?;
        let mut params = Vec::new();
        let mut rest = false;
        let mut seen_optional = false;
        // `(this: T, …) => R`: the type of `this`, no parameter (`fn_exprs`).
        self.parse_this_param()?;
        self.this_param = None;
        while !self.at(Tok::RParen) {
            if rest {
                let span = self.cur_span();
                self.error("a rest parameter must be the last parameter", span);
            }
            if self.at_word("mut") && Self::is_ident_like(self.nth(1)) && self.nth(2) == Tok::Colon
            {
                self.reject_mut_modifier();
            }
            rest = self.eat(Tok::DotDotDot);
            let name_span = self.cur_span();
            // `x?: T`: an optional parameter, typed `T | undefined` as in a declaration.
            let mut optional = false;
            let name = (self.at_ident_like() && matches!(self.nth(1), Tok::Colon | Tok::Question))
                .then(|| self.text(name_span.lo, name_span.hi).to_string());
            if self.at_ident_like() && self.nth(1) == Tok::Colon {
                self.bump();
                self.bump();
            } else if self.at_ident_like()
                && self.nth(1) == Tok::Question
                && self.nth(2) == Tok::Colon
            {
                self.bump();
                let question = self.cur_span();
                self.bump();
                self.bump();
                optional = true;
                if rest {
                    self.error("a rest parameter cannot be optional", question);
                }
            } else if matches!(self.peek(), Tok::LBracket | Tok::LBrace) {
                // A destructured parameter (`([a, b]: [A, B]) => R`), named only for the
                // reader, like `a:`; without the `:` the `[`/`{` starts the type.
                self.speculate(|p| {
                    p.parse_binding_pattern()?;
                    match p.eat(Tok::Colon) {
                        true => Ok(()),
                        false => Err(Fail),
                    }
                });
            }
            let ty = self.parse_type()?;
            if seen_optional && !optional && !rest {
                self.error(
                    "a required parameter cannot follow an optional parameter",
                    name_span,
                );
            }
            seen_optional |= optional;
            let ty = if optional { optional_param(ty) } else { ty };
            if let (true, Some(name)) = (self.pack_numbers, name) {
                named.push((name, params.len()));
            }
            params.push(ty);
            if !self.eat(Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RParen)?;
        self.expect(Tok::FatArrow)?;
        let mut ret = self.parse_ret_type_in(self.arrow_result)?;
        let throws = self
            .parse_throws_clause_in(self.arrow_result)?
            .map(Box::new);
        if self.queried_since(queries) {
            let known = named.into_iter().map(|(n, i)| (n, params[i].clone()));
            let mut known: param_queries::Params = known.collect();
            param_queries::answer(params.iter_mut().chain([&mut ret]), &mut known);
        }
        Ok(TypeExpr {
            kind: TypeExprKind::Function {
                params,
                ret: Box::new(ret),
                throws,
                rest,
            },
            span: self.span_from(lo),
        })
    }

    /// `a.b.C<Args>`
    pub(super) fn parse_named_type(&mut self) -> PResult<TypeExpr> {
        self.parse_named_type_with(false)
    }

    /// With `speculative_args`, a `<` that does not parse as type arguments is left alone.
    pub(super) fn parse_named_type_with(&mut self, speculative_args: bool) -> PResult<TypeExpr> {
        let lo = self.cur_lo();
        // `unique symbol` (the type of a `const` holding a symbol) is one name, which sema reads
        // as `symbol`: which symbol a constant holds is known from its initializer.
        if self.at_word("unique") && self.nth_word(1, "symbol") {
            self.bump();
            self.bump();
            let span = self.span_from(lo);
            let name = Ident {
                name: "unique symbol".into(),
                span,
            };
            return Ok(TypeExpr {
                kind: TypeExprKind::Named {
                    path: vec![name],
                    args: vec![],
                },
                span,
            });
        }
        let head = match self.at_import_type() {
            true => self.parse_import_type_head()?,
            false => self.parse_ident()?,
        };
        let mut path = vec![head];
        while self.at(Tok::Dot) && Self::is_name(self.nth(1)) {
            self.bump();
            path.push(self.take_ident());
        }
        if path.len() == 1 && path[0].name.starts_with("import(") {
            let span = self.span_from(lo);
            self.error(
                "a whole module as a type (`import(\"m\")`) is not supported yet (#936): name a member, `import(\"m\").T`",
                span,
            );
        }
        let mut args = vec![];
        // In a type, type arguments start on the line of the name, as in TypeScript: in an
        // interface, `s: string` / `<T>(x: T): T` on the next line is a call signature. After
        // `new` and in `extends` / `implements` (expressions in TypeScript), they need not.
        let any_line = std::mem::take(&mut self.type_args_any_line);
        if self.at(Tok::Lt) && (any_line || !self.line_break_before()) {
            let ts = path.len() == 1 && PROTOCOL_TYPES.contains(&path[0].name.as_str());
            if speculative_args {
                args = self
                    .speculate(|p| p.parse_type_args_with(ts))
                    .unwrap_or_default();
            } else {
                args = self.parse_type_args_with(ts)?;
            }
        }
        Ok(TypeExpr {
            kind: TypeExprKind::Named { path, args },
            span: self.span_from(lo),
        })
    }

    /// `<A, B>`
    pub(super) fn parse_type_args(&mut self) -> PResult<Vec<TypeExpr>> {
        self.parse_type_args_with(false)
    }

    /// `<A, B>`; with `ts_return` (a protocol type's arguments), a later argument may be
    /// `undefined`.
    fn parse_type_args_with(&mut self, ts_return: bool) -> PResult<Vec<TypeExpr>> {
        self.expect(Tok::Lt)?;
        let mut args = Vec::new();
        while !self.at(Tok::Gt) {
            if ts_return && !args.is_empty() && self.at_ts_undefined_arg() {
                let name = self.take_ident();
                args.push(TypeExpr {
                    span: name.span,
                    kind: TypeExprKind::Named {
                        path: vec![name],
                        args: vec![],
                    },
                });
            } else {
                args.push(self.parse_type()?);
            }
            if !self.eat(Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::Gt)?;
        Ok(args)
    }

    /// `undefined` as a whole later type argument of a protocol type: TypeScript's `TReturn` /
    /// `TNext` (`Generator<number, undefined>`), which sema drops (velt_sema `ts_protocol`).
    fn at_ts_undefined_arg(&mut self) -> bool {
        self.at_word("undefined") && matches!(self.nth(1), Tok::Comma | Tok::Gt)
    }
}

/// The prelude's iteration protocol types, whose later type arguments may be TypeScript's
/// `TReturn` / `TNext` (velt_sema `ts_protocol`).
const PROTOCOL_TYPES: [&str; 10] = [
    "Generator",
    "AsyncGenerator",
    "Iterator",
    "AsyncIterator",
    "Iterable",
    "AsyncIterable",
    "IterableIterator",
    "AsyncIterableIterator",
    "IteratorObject",
    "IteratorResult",
];

impl Parser<'_> {
    /// At `new` of a construct signature type, `new (a: A) => R` (`abstract new …` when
    /// `is_abstract`, its `abstract` consumed).
    fn parse_construct_type(&mut self, lo: u32, is_abstract: bool) -> PResult<TypeExpr> {
        self.bump(); // new
                     // The `(` after `new` always starts the parameters.
        let at = self.cur_lo();
        let ty = Box::new(match self.after_matching_paren(0) {
            Some(Tok::FatArrow) => self.parse_fn_type(at)?,
            _ => self.parse_type_prim()?,
        });
        Ok(TypeExpr {
            kind: TypeExprKind::Construct { ty, is_abstract },
            span: self.span_from(lo),
        })
    }
}
