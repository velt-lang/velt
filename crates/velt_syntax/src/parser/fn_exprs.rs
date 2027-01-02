//! Function expressions (`function (x) { ... }`, `async function name() { ... }`) and `this`
//! parameters (`function f(this: T, x: A)`).
//!
//! A function expression that is not a generator is parsed as the arrow function with the same
//! parameters, result and body (`ExprKind::Arrow`): without `this` in its body the two behave
//! the same. Its span starts at `function` (or `async`), which tells `velt fmt` to print it as
//! written. `this` in the body is TypeScript's TS2683 without a `this` parameter, except in one
//! that is an object-literal property's value, where TypeScript types `this` as the literal: it
//! gets the `METHOD_THIS` parameter, as a method does. An expression that names itself (recursion)
//! is an `ExprKind::Function`, which sema's `own_names` rewrites; its parameters must have
//! written types, and it can't use `this` yet. Generators stay `ExprKind::Function` too (sema's
//! `gen_closure`), with the same rules for `this`.
//!
//! A `this: T` parameter declares the type of `this` and is no parameter: callers pass the
//! receiver. A function declaration keeps `T` in `FnSig::this_param` (unless it is `void`); so
//! does a function expression whose body uses `this` or `arguments`, which is then an `ExprKind::Function`
//! (its parameters must have written types). `first_this_param` remembers where the first
//! `this` parameter is, for `velt fmt`.

use super::{PResult, Parser};
use crate::ast::*;
use crate::lexer::{Kw, Tok};
use velt_common::{Diagnostic, Span};

impl Module {
    /// The name of the function literal at `span` (`fn_names`), `None` for an anonymous one.
    pub fn fn_name(&self, span: Span) -> Option<&str> {
        let at = (self.fn_names).partition_point(|(s, _)| (s.lo, s.hi) < (span.lo, span.hi));
        let (s, name) = self.fn_names.get(at)?;
        (*s == span).then_some(name.as_str())
    }
}

impl<'a> Parser<'a> {
    /// `value` stands where JavaScript calls a function literal `name` (`Module::fn_names`):
    /// noted when it is one, as written (a cast is gone at run time) or in parentheses.
    pub(super) fn name_fn(&mut self, name: &str, value: &Expr) {
        match &value.kind {
            ExprKind::Paren(e) | ExprKind::Cast { expr: e, .. } => self.name_fn(name, e),
            ExprKind::Arrow { .. } | ExprKind::Function(_) => {
                self.fn_names.push((value.span, name.to_string()));
            }
            _ => {}
        }
    }

    /// A function expression at `function` (after `async`, with `is_async`): `function[*]
    /// [name]<T>(params)[: R] { ... }`; the name may be left out (empty).
    pub(super) fn parse_fn_expr(&mut self, lo: u32, is_async: bool) -> PResult<ExprKind> {
        let in_object = std::mem::take(&mut self.fn_in_object);
        self.expect_kw(Kw::Function, "function")?;
        let is_generator = self.eat(Tok::Star);
        let name = match Self::is_ident_like(self.peek()) {
            true => self.parse_binding_ident()?,
            false => Ident {
                name: String::new(),
                span: self.span_from(lo),
            },
        };
        if is_generator {
            let mut sig = self.parse_sig_rest(lo, name, is_async, true)?;
            sig.this_param = None;
            let this_param = self.this_param.take();
            let body = self.parse_body_of(false)?;
            if in_object && this_param.is_none() {
                self.method_this_param(lo, &mut sig.params, &body);
            }
            self.check_fn_this(this_param, &body, in_object);
            let uses_this = own_this(&body).is_some();
            let f = FnDecl {
                sig,
                body: body.into(),
                overloads: vec![],
            };
            if let Some(own) = crate::scope::own_name_of(&f) {
                if uses_this {
                    self.diags.push(own_name_and_this(own));
                }
                self.check_own_name(&f);
            }
            return Ok(ExprKind::Function(Box::new(f)));
        }
        let type_params = self.parse_generic_params()?;
        let queries = self.queries;
        let mut params = self.parse_arrow_params()?;
        let this_param = self.this_param.take();
        let (mut ret, throws) = if self.eat(Tok::Colon) {
            (Some(self.parse_ret_type()?), self.parse_throws_clause()?)
        } else {
            (None, None)
        };
        self.answer_arrow(queries, &mut params, &mut ret);
        let body = self.parse_body_of(false)?;
        if !name.name.is_empty() {
            let span = self.span_from(lo);
            self.fn_names.push((span, name.name.clone()));
        }
        let uses_this = own_this(&body).is_some();
        // With a `this` parameter and a body that uses `this` or `arguments`, the function keeps
        // its `this` type, so its parameters must be written (sema checks it).
        let this_type = (this_param.as_ref()).and_then(|(_, ty)| (!is_void(ty)).then_some(ty));
        let keeps_this = this_type.is_some() && (uses_this || own_arguments(&body));
        let body = ArrowBody::Block(Box::new(body));
        let own = match name.name.is_empty() {
            true => None,
            false => crate::scope::own_name_in(&name.name, &params, ret.as_ref(), &body).cloned(),
        };
        let ArrowBody::Block(body) = body else {
            unreachable!("ICE: a function expression's body is a block")
        };
        let whole = self.span_from(lo);
        let typed: Option<Vec<Param>> = match keeps_this || own.is_some() {
            true => params.iter().map(|a| typed_param(a, &whole)).collect(),
            false => None,
        };
        match (&own, &typed) {
            (Some(own), _) if uses_this || keeps_this => self.diags.push(own_name_and_this(own)),
            (Some(own), None) => self.diags.push(own_name_untyped(own)),
            _ => {}
        }
        if let Some(typed) = typed {
            let sig = FnSig {
                name,
                generics: type_params,
                params: typed,
                ret,
                throws: throws.map(Box::new),
                is_async,
                is_unsafe: false,
                is_decorator: false,
                decorators: vec![],
                generator: None,
                host: None,
                c: None,
                is_generator: false,
                this_param: this_type.filter(|_| keeps_this).cloned().map(Box::new),
                span: whole,
            };
            if !keeps_this {
                self.check_fn_this(this_param, &body, in_object);
            }
            let f = FnDecl {
                sig,
                body: (*body).into(),
                overloads: vec![],
            };
            if own.is_some() {
                self.check_own_name(&f);
            }
            return Ok(ExprKind::Function(Box::new(f)));
        }
        if in_object && this_param.is_none() {
            self.method_this_arrow_param(lo, &mut params, &body);
        }
        self.check_fn_this(this_param, &body, in_object);
        Ok(ExprKind::Arrow {
            type_params: type_params.into(),
            params: params.into(),
            ret: ret.map(Box::new),
            throws: throws.map(Box::new),
            body: ArrowBody::Block(body),
            is_async,
        })
    }

    /// The function expression `f` can't be given another value under its own name.
    fn check_own_name(&mut self, f: &FnDecl) {
        for own in crate::scope::own_name_assigned(f) {
            let d = Diagnostic::error(
                format!(
                    "cannot assign to `{}`: it is the name of the function expression it is in",
                    own.name
                ),
                own.span,
            )
            .with_note("TypeScript refuses this too (TS2630), and Node throws a `TypeError`; use a variable of another name");
            self.diags.push(d);
        }
    }

    /// The type of `this` declared by the `this` parameter of the parameter list parsed last,
    /// unless it is `void` (`None` without one).
    pub(super) fn this_type(&self) -> Option<Box<TypeExpr>> {
        let (_, ty) = self.this_param.as_ref()?;
        (!is_void(ty)).then(|| Box::new(ty.clone()))
    }

    /// `this: T` as the first parameter (the cursor after `(`): parsed with its `,` and
    /// remembered in `this_param` (cleared otherwise).
    pub(super) fn parse_this_param(&mut self) -> PResult<()> {
        self.this_param = None;
        if !(self.at(Tok::Kw(Kw::This)) && self.nth(1) == Tok::Colon) {
            return Ok(());
        }
        let lo = self.cur_lo();
        self.bump(); // this
        self.bump(); // :
        let ty = self.parse_type()?;
        if self.first_this_param.is_none() {
            let at = self.span_from(lo);
            self.first_this_param = Some(at.lo..at.hi);
        }
        self.this_param = Some((self.span_from(lo), ty));
        if !self.at(Tok::RParen) {
            self.expect(Tok::Comma)?;
        }
        Ok(())
    }

    /// `this` in the body of a function expression (or, with a `this: void` parameter, a
    /// function declaration); `in_object`: the expression is the value of an object-literal
    /// property (TypeScript types `this` as the literal there). The type checker handles a
    /// `this` of another type.
    pub(super) fn check_fn_this(
        &mut self,
        this_param: Option<(Span, TypeExpr)>,
        body: &Block,
        in_object: bool,
    ) {
        let Some(at) = own_this(body) else {
            return;
        };
        let d = match this_param {
            // The object the function is called on: a `METHOD_THIS` parameter.
            None if in_object => return,
            None => Diagnostic::error(
                "'this' implicitly has type 'any' because it does not have a type annotation (TypeScript's TS2683)",
                at,
            )
            .with_note("a function's `this` is the object it is called on; use a parameter for that object, an arrow function inside a method (whose `this` is the method's), or a class method"),
            Some((_, ty)) if is_void(&ty) => Diagnostic::error(
                "`this` is `void` here: the function declares `this: void`",
                at,
            ),
            // A generator, a function with overloads or a function expression whose parameters
            // are not all written.
            Some((p, _)) => Diagnostic::error(
                "`this` in a generator, or in a function with overloads or parameters without a written type, that has a `this` parameter is not supported yet",
                at,
            )
            .with_note(format!(
                "TypeScript allows this (`this` is typed by `{}`); take the object as an ordinary parameter, or write a single signature and the type of each parameter",
                self.text(p.lo, p.hi)
            )),
        };
        self.diags.push(d);
    }
}

/// A function expression that names itself, at `own`, and uses `this`.
fn own_name_and_this(own: &Ident) -> Diagnostic {
    Diagnostic::error(
        format!(
            "a function expression that uses `this` and its own name (`{}`) is not supported yet",
            own.name
        ),
        own.span,
    )
    .with_note("TypeScript allows this (the name refers to the function itself); take the object as an ordinary parameter, or call the function by the constant or property that holds it")
}

/// A function expression that names itself, at `own`, with a parameter whose type is not written.
fn own_name_untyped(own: &Ident) -> Diagnostic {
    Diagnostic::error(
        format!(
            "a function expression that uses its own name (`{}`) needs a written type on each of its parameters",
            own.name
        ),
        own.span,
    )
    .with_note("TypeScript takes the types from where the function stands; that is not supported yet for one that refers to itself, so write them: `function name(x: T) { ... }`")
}

/// Is `ty` `void`?
fn is_void(ty: &TypeExpr) -> bool {
    matches!(ty.kind, TypeExprKind::Void)
}

/// `a` as the parameter of a declaration, if its type is written (`whole`: the function's span,
/// for its file).
fn typed_param(a: &ArrowParam, whole: &Span) -> Option<Param> {
    let ty = a.ty.clone()?;
    let span = Span::new(whole.file, a.name.span.lo, ty.span.hi.max(a.name.span.hi));
    Some(Param {
        name: a.name.clone(),
        pattern: a.pattern.clone(),
        ty: *ty,
        default: a.default.clone(),
        decorators: vec![],
        optional: a.optional,
        rest: a.rest,
        span,
    })
}

/// The first `this` of `body` outside the classes and functions declared in it (object-literal
/// methods included).
pub(super) fn own_this(body: &Block) -> Option<Span> {
    #[derive(Default)]
    struct Find {
        this: Vec<Span>,
        items: Vec<Span>,
    }
    impl<'a> crate::visit::Visit<'a> for Find {
        fn stmt(&mut self, s: &'a Stmt) {
            if let StmtKind::Item(_) = s.kind {
                self.items.push(s.span);
            }
        }
        fn expr(&mut self, e: &'a Expr) {
            match &e.kind {
                ExprKind::This => self.this.push(e.span),
                ExprKind::Function(_) => self.items.push(e.span),
                // A nested object-literal method: its `this` is its own object.
                ExprKind::Arrow { params, .. }
                    if params.first().is_some_and(|p| is_method_this(&p.name)) =>
                {
                    self.items.push(e.span)
                }
                _ => {}
            }
        }
    }
    let mut f = Find::default();
    for s in &body.stmts {
        crate::visit::walk_stmt(s, &mut f);
    }
    let inside = |at: &Span| f.items.iter().any(|i| i.lo <= at.lo && at.hi <= i.hi);
    f.this.iter().copied().find(|at| !inside(at))
}

/// Does `body` read `arguments` outside the classes and functions declared in it?
pub(super) fn own_arguments(body: &Block) -> bool {
    #[derive(Default)]
    struct Find {
        uses: Vec<Span>,
        items: Vec<Span>,
    }
    impl<'a> crate::visit::Visit<'a> for Find {
        fn stmt(&mut self, s: &'a Stmt) {
            if let StmtKind::Item(_) = s.kind {
                self.items.push(s.span);
            }
        }
        fn expr(&mut self, e: &'a Expr) {
            match &e.kind {
                ExprKind::Ident(i) if i.name == "arguments" => self.uses.push(e.span),
                ExprKind::Function(_) => self.items.push(e.span),
                _ => {}
            }
        }
    }
    let mut f = Find::default();
    for s in &body.stmts {
        crate::visit::walk_stmt(s, &mut f);
    }
    let inside = |at: &Span| f.items.iter().any(|i| i.lo <= at.lo && at.hi <= i.hi);
    f.uses.iter().any(|at| !inside(at))
}
