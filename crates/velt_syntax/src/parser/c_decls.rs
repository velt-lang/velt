//! C declarations (docs/internals/design/c-ffi.md): `declare c("<library>") function name(…): R;`,
//! a function of a native library, called through the C ABI from `unsafe` code; `declare c type`,
//! `declare c struct`, `declare c const` and C variables, `declare c("<library>") let name: T;`.
//! `c` is a word only there.

use super::{Fail, PResult, Parser};
use crate::ast::*;
use crate::lexer::{Kw, Tok};

impl<'a> Parser<'a> {
    /// At `declare c(`.
    pub(super) fn at_c_decl(&mut self) -> bool {
        self.at_kw(Kw::Declare) && self.nth_word(1, "c") && self.nth(2) == Tok::LParen
    }

    /// At `declare c type`.
    pub(super) fn at_c_type(&mut self) -> bool {
        self.at_kw(Kw::Declare) && self.nth_word(1, "c") && self.nth(2) == Tok::Kw(Kw::Type)
    }

    /// At `declare c struct`.
    pub(super) fn at_c_struct(&mut self) -> bool {
        self.at_kw(Kw::Declare) && self.nth_word(1, "c") && self.nth(2) == Tok::Kw(Kw::Struct)
    }

    /// `declare c struct S { fields }` (the caller checked [`Self::at_c_struct`]): a struct with
    /// C's layout. It parses as any struct does; sema says what a C struct can't have.
    pub(super) fn parse_c_struct(&mut self) -> PResult<TypeDecl> {
        self.bump(); // declare
        self.bump(); // c
        let mut decl = self.parse_type_decl(false)?;
        decl.c_struct = true;
        Ok(decl)
    }

    /// At `declare c const`.
    pub(super) fn at_c_const(&mut self) -> bool {
        self.at_kw(Kw::Declare) && self.nth_word(1, "c") && self.nth(2) == Tok::Kw(Kw::Const)
    }

    /// `declare c const NAME: T;` (the caller checked [`Self::at_c_const`]): a constant whose
    /// value the package's C headers give, so it has a type and never an initializer.
    pub(super) fn parse_c_const(&mut self, lo: u32) -> PResult<VarDecl> {
        self.bump(); // declare
        self.bump(); // c
        self.bump(); // const
        let name = self.parse_binding_ident()?;
        let span = name.span;
        let pattern = self.mk_pat(PatternKind::Ident(name), span);
        if !self.at(Tok::Colon) {
            self.error(
                "a C constant says its type: `declare c const NAME: T;`",
                span,
            );
            return Err(Fail);
        }
        self.bump();
        let ty = self.parse_type()?;
        if self.at(Tok::Eq) {
            let at = self.cur_span();
            self.error(
                "a C constant's value comes from its package's C headers, per target: it has no initializer",
                at,
            );
            return Err(Fail);
        }
        if !self.eat_signature_end() {
            self.expect_semi()?;
        }
        Ok(VarDecl {
            kind: VarKind::Const,
            pattern,
            ty: Some(Box::new(ty)),
            init: None,
            span: self.span_from(lo),
            c_const: true,
            c_global: None,
        })
    }

    /// `declare c type name;` (the caller checked [`Self::at_c_type`]): an opaque C type, a
    /// class without members whose constructor is private, so nothing makes one.
    pub(super) fn parse_c_type(&mut self) -> PResult<TypeDecl> {
        self.bump(); // declare
        self.bump(); // c
        self.bump(); // type
        let name = self.parse_binding_ident()?;
        if !self.eat_signature_end() {
            self.expect_semi()?;
        }
        Ok(TypeDecl {
            name,
            generics: vec![],
            extends: None,
            implements: vec![],
            fields: vec![],
            constructor: None,
            ctor_visibility: CtorVisibility::Private,
            methods: vec![],
            is_abstract: false,
            c_type: true,
            c_struct: false,
            decorators: vec![],
        })
    }

    /// A C function's options: `{ errno: true }`, the only one, which is off when left out.
    fn parse_c_options(&mut self) -> PResult<bool> {
        self.expect(Tok::LBrace)?;
        if !self.at_word("errno") {
            self.error_expected("`errno`, the only option of a C function");
            return Err(Fail);
        }
        self.bump();
        self.expect(Tok::Colon)?;
        if !self.at(Tok::Kw(Kw::True)) {
            self.error_expected("`true`: a C function that doesn't ask for `errno` leaves it out");
            return Err(Fail);
        }
        self.bump();
        self.eat(Tok::Comma);
        self.expect(Tok::RBrace)?;
        self.eat(Tok::Comma);
        Ok(true)
    }

    /// At `declare c("<library>") let` or `const`: the closing parenthesis follows the
    /// library's name (a C variable takes no options).
    pub(super) fn at_c_global(&mut self) -> bool {
        self.at_c_decl()
            && matches!(self.nth(3), Tok::Str(_))
            && self.nth(4) == Tok::RParen
            && matches!(self.nth(5), Tok::Kw(Kw::Let | Kw::Const))
    }

    /// `declare c("<library>") let name: T;` or `const` (the caller checked
    /// [`Self::at_c_global`]): a variable of a C library, which `unsafe` code reads (and, for
    /// `let`, writes) in place. It has a type and never an initializer: C defines it.
    pub(super) fn parse_c_global(&mut self, lo: u32) -> PResult<VarDecl> {
        self.bump(); // declare
        self.bump(); // c
        self.bump(); // (
        let Tok::Str(idx) = self.peek() else {
            self.error_expected("the C library's name as a string");
            return Err(Fail);
        };
        let c = CLibrary {
            library: self.payload_text(idx),
            errno: false,
            span: self.cur_span(),
        };
        self.bump();
        self.expect(Tok::RParen)?;
        let kind = match self.eat_kw(Kw::Let) {
            true => VarKind::Let,
            false => {
                self.expect(Tok::Kw(Kw::Const))?;
                VarKind::Const
            }
        };
        let name = self.parse_binding_ident()?;
        let span = name.span;
        let pattern = self.mk_pat(PatternKind::Ident(name), span);
        if !self.at(Tok::Colon) {
            self.error(
                "a C variable says its type: `declare c(\"<library>\") let name: T;`",
                span,
            );
            return Err(Fail);
        }
        self.bump();
        let ty = self.parse_type()?;
        if self.at(Tok::Eq) {
            let at = self.cur_span();
            self.error(
                "a C variable is defined by its C library: it has no initializer",
                at,
            );
            return Err(Fail);
        }
        if !self.eat_signature_end() {
            self.expect_semi()?;
        }
        Ok(VarDecl {
            kind,
            pattern,
            ty: Some(Box::new(ty)),
            init: None,
            span: self.span_from(lo),
            c_const: false,
            c_global: Some(Box::new(c)),
        })
    }

    /// `declare c("<library>"[, { errno: true }]) [async] function name(…): R;` (the caller
    /// checked [`Self::at_c_decl`]). An `async` one makes the module import the function its
    /// calls go through ([`Self::native_call_imports`]), and one whose last parameter is a
    /// `Completion<R>` also those of [`Self::native_complete_imports`].
    pub(super) fn parse_c_decl(&mut self, lo: u32) -> PResult<FnSig> {
        self.bump(); // declare
        self.bump(); // c
        self.expect(Tok::LParen)?;
        let Tok::Str(idx) = self.peek() else {
            self.error_expected("the C library's name as a string");
            return Err(Fail);
        };
        let mut c = CLibrary {
            library: self.payload_text(idx),
            errno: false,
            span: self.cur_span(),
        };
        self.bump();
        if self.eat(Tok::Comma) && !self.at(Tok::RParen) {
            c.errno = self.parse_c_options()?;
        }
        self.expect(Tok::RParen)?;
        let is_async = self.eat_kw(Kw::Async);
        self.c_async |= is_async;
        let mut sig = self.parse_fn_sig(lo, is_async)?;
        self.c_complete |= is_async && sig.params.last().is_some_and(|p| is_completion(&p.ty));
        if is_async {
            for p in &sig.params {
                if let Some(k) = crate::CALL_HOLDS
                    .iter()
                    .position(|h| crate::call_hold(&p.ty).is_some_and(|c| c.ty == h.ty))
                {
                    self.c_async_holds |= 1 << k;
                }
                self.c_async_ptrs |= crate::held_ptr_param(&p.ty).is_some();
            }
        }
        sig.c = Some(Box::new(c));
        if sig.is_generator {
            self.error("a C function cannot be a generator", sig.name.span);
        }
        if !self.eat_signature_end() {
            self.expect_semi()?;
        }
        Ok(sig)
    }
}

/// Is `t` written `Completion<R>` (velt/ffi's, or a namespace's `ffi.Completion<R>`): an async C
/// function's completion, which sema gives a call of its own (velt_sema `collect/c_async.rs`)?
pub(crate) fn is_completion(t: &TypeExpr) -> bool {
    matches!(&t.kind, TypeExprKind::Named { path, args }
        if args.len() == 1 && path.last().is_some_and(|n| n.name == "Completion"))
}
