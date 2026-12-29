//! `var` declarations. Directly in a function body or at the top level, `var x = e` declares
//! what `let x = e` does there: the variable belongs to the function (or module) either way, and
//! only reads before the declaration differ (`undefined` for `var`, which Velt reports as a read
//! before assignment). In a nested block, a loop or a `switch`, a `var` still belongs to the
//! whole function, which `let` does not express: that is reported (not supported yet).
//!
//! `using` declarations, and the type and initializer of a variable of any kind.

use super::{PResult, Parser};
use crate::ast::*;
use crate::lexer::{Kw, Tok};

impl<'a> Parser<'a> {
    /// At `var name`, `var [a, b]` or `var { a }` (`var` is a reserved word, so never a name).
    pub(super) fn at_var_decl(&mut self) -> bool {
        self.at_word("var")
            && (Self::is_ident_like(self.nth(1))
                || matches!(self.nth(1), Tok::LBracket | Tok::LBrace))
    }

    /// A `var` statement; `var_ok` when it is directly in a function body.
    pub(super) fn var_stmt(&mut self, var_ok: bool) -> PResult<StmtKind> {
        // Reported, then read as `let` so that the rest of the function is still checked.
        if !var_ok {
            self.reject_nested_var("in a nested block, a loop or a `switch`");
        }
        let var = self.parse_var_decl()?;
        self.expect_semi()?;
        Ok(StmtKind::Var(Box::new(var)))
    }

    /// Reports the `var` at the cursor, which is `place`.
    pub(super) fn reject_nested_var(&mut self, place: &str) {
        let span = self.cur_span();
        self.diags.push(
            velt_common::Diagnostic::error(
                format!("`var` {place} is not supported yet"),
                span,
            )
            .with_note("a `var` belongs to the whole function, not to the block it is written in; declare it with `let` (or `const`), or move it to the top of the function body"),
        );
    }

    /// Is the cursor at `using x` or `await using x` (a declaration, not an expression that
    /// mentions a variable named `using`)?
    pub(super) fn at_using_decl(&mut self) -> bool {
        let at =
            |p: &mut Self, n: usize| p.nth_word(n, "using") && Self::is_ident_like(p.nth(n + 1));
        at(self, 0) || (self.at_kw(Kw::Await) && at(self, 1))
    }

    /// `[await] using name [: T] = init` (without the trailing `;`; the caller checked
    /// [`Self::at_using_decl`]). Like TS, the binding is a plain name and the initializer is
    /// required.
    pub(super) fn parse_using_decl(&mut self) -> PResult<VarDecl> {
        let lo = self.cur_lo();
        let kind = if self.eat_kw(Kw::Await) {
            VarKind::AwaitUsing
        } else {
            VarKind::Using
        };
        self.bump(); // using
        let name = self.parse_binding_ident()?;
        let span = name.span;
        let pattern = self.mk_pat(PatternKind::Ident(name), span);
        let decl = self.finish_var_decl(lo, kind, pattern)?;
        if decl.init.is_none() {
            self.error("a `using` declaration must be initialized", decl.span);
        }
        if self.speculating == 0 {
            self.using_decl = true;
        }
        Ok(decl)
    }

    /// Type annotation and initializer after the pattern of a variable declaration.
    pub(super) fn finish_var_decl(
        &mut self,
        lo: u32,
        kind: VarKind,
        pattern: Pattern,
    ) -> PResult<VarDecl> {
        // `let x!: T`: TypeScript's definite assignment assertion (`x` is assigned before it
        // is read, in a way its checks cannot see); Velt checks the reads where it can.
        if self.at(Tok::Bang) && self.nth(1) == Tok::Colon {
            self.bump();
        }
        let ty = if self.eat(Tok::Colon) {
            Some(self.parse_type()?)
        } else {
            None
        };
        let init = if self.eat(Tok::Eq) {
            Some(self.parse_assign()?)
        } else {
            None
        };
        if let (PatternKind::Ident(name), Some(init)) = (&pattern.kind, &init) {
            self.name_fn(&name.name, init);
        }
        Ok(VarDecl {
            kind,
            pattern,
            ty: ty.map(Box::new),
            init,
            span: self.span_from(lo),
            c_const: false,
            c_global: None,
        })
    }
}
