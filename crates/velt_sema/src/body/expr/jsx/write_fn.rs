//! Which functions write what they give back to an output (`write.rs`), where the module's JSX
//! runtime asks for it (`collect::jsx_written::asks`):
//! - an arrow function given where a function type `(…, out: Out) => void` is expected. One that
//!   doesn't name the output gives it all that it returns; one that does writes by hand, and only
//!   the JSX it returns is written for it;
//! - the second definition of a function used as a tag (`collect/jsx_written.rs`);
//! - the function of a written list (`write::write_list`).
//!
//! JSX returned from inside a `try` isn't written in place: a throw in the middle of it, caught
//! there, would leave its first half in the output. Such an arrow makes its value first
//! ([`value_first`]), and such a function has no second definition.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;
use velt_syntax::visit::{self, Visit};

use super::component::synthetic;
use super::write::{may_write, Writing};
use crate::body::{FnCx, LocalKind, Want};
use crate::collect::jsx_written;
use crate::defs::FnKind;
use crate::hir::{self, TyId, TyKind};

/// The output's name in every function that writes, which no source can spell. It is bound beside
/// the name a function gives it, which code in it may hide.
pub(crate) const OUT_PARAM: &str = "<JSX out>";

/// Does a function write what it returns (`Frame::jsx_out`)?
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Writes {
    #[default]
    No,
    /// All of it: the function doesn't name its output.
    All,
    /// Its JSX: the function writes by hand as well.
    Jsx,
}

impl FnCx<'_, '_> {
    /// Does arrow `e`, checked as `exp`, write what it returns?
    pub(in crate::body::expr) fn arrow_writes(
        &mut self,
        e: &ast::Expr,
        exp: Option<TyId>,
    ) -> Writes {
        if jsx_written::asks(self.cx, self.module).is_none() {
            return Writes::No;
        }
        let ast::ExprKind::Arrow {
            params,
            ret: None,
            is_async: false,
            ..
        } = &e.kind
        else {
            return Writes::No;
        };
        if self.jsx_row == Some(e.span) {
            return Writes::All;
        }
        let Some(taken) = exp.and_then(|t| self.writing_params(t, e.span)) else {
            return Writes::No;
        };
        match params.len() == taken.len() {
            true => Writes::Jsx,
            false => Writes::All,
        }
    }

    /// The parameters of function type `t` (or an object with that call signature) if it writes:
    /// the last is the output, and it gives nothing.
    fn writing_params(&mut self, t: TyId, at: Span) -> Option<Vec<TyId>> {
        let params = self.void_params(t)?;
        let last = *params.last()?;
        let out = self.jsx_provider(at)?.writer?.out;
        let extends = |fx: &mut Self| fx.is_class(last) && fx.fits(last, out);
        (last == out || extends(self)).then_some(params)
    }

    /// The parameters of function type `t`, or a value with that call signature, if it gives nothing.
    pub(super) fn void_params(&mut self, t: TyId) -> Option<Vec<TyId>> {
        let t = self.cx.ty.opt_payload(t).unwrap_or(t);
        let t = self.cx.call_type(t).unwrap_or(t);
        match self.cx.ty.kind(t) {
            TyKind::FnPtr { params, ret, .. } if *ret == self.cx.ty.unit => Some(params.clone()),
            _ => None,
        }
    }

    /// Is `t` a class?
    pub(super) fn is_class(&self, t: TyId) -> bool {
        self.adt_of(t).is_some_and(|(d, _)| self.is_class_def(d))
    }

    /// `e` as a statement, or what an arrow function gives where nothing is wanted of it, if it is JSX:
    /// written, for one that is made up of a branch (`write::shown`); else an element that would be
    /// made and dropped without a word, which is an error where the runtime writes.
    pub(crate) fn jsx_statement(&mut self, e: &ast::Expr) -> Option<hir::Expr> {
        if !holds_jsx(e) || jsx_written::asks(self.cx, self.module).is_none() {
            return None;
        }
        let made_up = matches!(&e.kind, ast::ExprKind::Jsx(_) if e.id == ast::NodeId(u32::MAX));
        if made_up {
            return self.written_result(e);
        }
        self.dropped_jsx(e);
        Some(self.expr(e, None, Want::Borrow))
    }

    fn dropped_jsx(&mut self, e: &ast::Expr) {
        let Some(p) = self.jsx_provider(e.span) else {
            return;
        };
        let Some(w) = p.writer else { return };
        let wanted = (self.f.kinds.iter().zip(&self.f.locals).rev())
            .find(|(k, _)| **k == LocalKind::Param)
            .map(|(_, l)| l.ty)
            .filter(|t| self.f.discards_value && self.is_class(*t));
        let out = self.cx.display(w.out);
        let Some(wanted) = wanted.map(|t| self.cx.display(t)) else {
            let msg =
                format!("this JSX is dropped: it writes to `{out}`, and nothing is wanted here");
            return self.cx.err(msg, e.span);
        };
        let another = match wanted == out {
            true => "another ",
            false => "",
        };
        self.cx.error(
            Diagnostic::error(
                format!("this JSX is dropped: it writes to `{out}`, and what is wanted here writes to {another}`{wanted}`"),
                e.span,
            )
            .with_note(format!(
                "the file's JSX comes from \"{}\"; import the tags (`jsxImportSource`) and what takes them from one package",
                p.source
            )),
        );
    }

    /// Binds [`OUT_PARAM`] to parameter `l` of the arrow being checked.
    pub(in crate::body::expr) fn bind_output(&mut self, l: hir::LocalId) {
        self.f.scopes[0].names.insert(OUT_PARAM.to_string(), l);
    }

    /// What the function being checked returns, written: `e` as one expression without a value.
    /// `None` when the function doesn't write (`e` is not checked).
    pub(crate) fn written_result(&mut self, e: &ast::Expr) -> Option<hir::Expr> {
        let writes = match self.f.jsx_out {
            Writes::No if self.is_second_definition() => Writes::All,
            writes => writes,
        };
        if writes == Writes::No {
            return None;
        }
        let p = self.jsx_provider(e.span)?;
        let mut t = Writing::new(&p, p.writer?);
        if let Some(parts) = self.jsx_later.take() {
            return Some(self.write_parts(t, parts, e.span));
        }
        if writes == Writes::Jsx && !may_write(e) {
            // `return out.add(1);` drops the value; that of `return el;` is an element.
            let h = self.expr_stmt(e);
            if !self.gives_element(h.ty, p.element) {
                self.note_dropped(h.ty);
                return Some(h);
            }
            self.write_made(&mut t, h);
        } else if self.cx.recording() {
            // For an editor: what each name is, by the way every element is checked.
            let h = self.expr(e, Some(p.child), Want::Move);
            self.write_made(&mut t, h);
        } else {
            self.write_value(&mut t, e);
        }
        self.end_markup(&mut t, e.span);
        let unit = self.unit_expr(e.span);
        Some(self.with_lets(t.stmts, unit))
    }

    /// Is the body being checked (not a closure in it) a second definition's? Its output is its last
    /// parameter.
    fn is_second_definition(&self) -> bool {
        self.f.kind == FnKind::Free && jsx_written::is_second(&self.fn_name)
    }

    /// Is a value of type `t` an element or a list of them, or may it be one?
    fn gives_element(&mut self, t: TyId, element: TyId) -> bool {
        if t == self.cx.ty.unit || self.cx.ty.is_bottom(t) {
            return false;
        }
        let t = self.cx.ty.core(t).unwrap_or(t);
        if let Some(one) = self.cx.ty.array_elem(t) {
            return self.gives_element(one, element);
        }
        let members = self.cx.union_members(t).unwrap_or_else(|| vec![t]);
        (members.into_iter()).any(|m| self.cx.dynamic(m).is_none() && self.fits(m, element))
    }
}

/// Does `e` give JSX itself (not only in a function inside it)?
pub(crate) fn holds_jsx(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Jsx(_) => true,
        ast::ExprKind::Paren(x) => holds_jsx(x),
        ast::ExprKind::Cond { then, els, .. } => holds_jsx(then) || holds_jsx(els),
        ast::ExprKind::Binary {
            op: ast::BinaryOp::And,
            rhs,
            ..
        } => holds_jsx(rhs),
        _ => false,
    }
}

/// Is `row` an arrow function that gives JSX and can write it?
pub(super) fn gives_jsx(row: &ast::Expr) -> bool {
    let ast::ExprKind::Arrow {
        type_params,
        ret: None,
        is_async: false,
        body,
        ..
    } = &row.kind
    else {
        return false;
    };
    type_params.is_empty()
        && match body {
            ast::ArrowBody::Expr(e) => holds_jsx(e),
            ast::ArrowBody::Block(b) => {
                let found = Returned::of(b);
                found.jsx && !found.in_try
            }
        }
}

/// What the `return`s of a body give, those of functions inside it left out.
#[derive(Default)]
pub(crate) struct Returned {
    /// One gives JSX.
    pub jsx: bool,
    /// One inside a `try` does.
    pub in_try: bool,
}

impl Returned {
    pub(crate) fn of(b: &ast::Block) -> Returned {
        let mut found = Returned::default();
        found.block(b, false);
        found
    }

    fn block(&mut self, b: &ast::Block, tried: bool) {
        b.stmts.iter().for_each(|s| self.stmt(s, tried));
    }

    fn stmt(&mut self, s: &ast::Stmt, tried: bool) {
        use ast::StmtKind as S;
        match &s.kind {
            S::Return(Some(e)) if holds_jsx(e) => {
                self.jsx = true;
                self.in_try |= tried;
            }
            S::Block(b) | S::Unsafe(b) => self.block(b, tried),
            S::If { then, els, .. } => {
                self.block(then, tried);
                els.iter().for_each(|e| self.stmt(e, tried));
            }
            S::While { body, .. }
            | S::DoWhile { body, .. }
            | S::For { body, .. }
            | S::ForOf { body, .. } => self.block(body, tried),
            S::Labeled { body, .. } => self.stmt(body, tried),
            S::Switch { cases, .. } => {
                let bodies = cases.iter().flat_map(|c| &c.body);
                bodies.for_each(|s| self.stmt(s, tried));
            }
            S::Try {
                body,
                catch,
                finally,
            } => {
                self.block(body, true);
                // (A `finally` that returns takes the place of what a `catch` gave.)
                let around = tried || finally.is_some();
                catch.iter().for_each(|(_, b)| self.block(b, around));
                finally.iter().for_each(|b| self.block(b, tried));
            }
            _ => {}
        }
    }
}

/// `(…) => { … }` that returns JSX from inside a `try`, as `(…) => (() => { … })()`: its element is
/// made first, and then written.
pub(in crate::body::expr) fn value_first(e: &ast::Expr) -> Option<ast::Expr> {
    let ast::ExprKind::Arrow {
        body: ast::ArrowBody::Block(b),
        throws,
        ..
    } = &e.kind
    else {
        return None;
    };
    if !Returned::of(b).in_try {
        return None;
    }
    let made = ast::ExprKind::Arrow {
        type_params: vec![].into(),
        params: vec![].into(),
        ret: None,
        throws: throws.clone(),
        body: ast::ArrowBody::Block(b.clone()),
        is_async: false,
    };
    let call = ast::ExprKind::Call {
        callee: Box::new(synthetic(made, b.span)),
        type_args: vec![],
        args: vec![],
        optional: false,
    };
    let mut outer = e.clone();
    if let ast::ExprKind::Arrow { body, .. } = &mut outer.kind {
        *body = ast::ArrowBody::Expr(Box::new(synthetic(call, b.span)));
    }
    Some(outer)
}

/// Does the body `b` declare functions, classes or types, at any depth?
pub(crate) fn declares_items(b: &ast::Block) -> bool {
    struct Items(bool);
    impl<'a> Visit<'a> for Items {
        fn item(&mut self, _: &'a ast::Item) {
            self.0 = true;
        }
    }
    let mut found = Items(false);
    b.stmts.iter().for_each(|s| visit::walk_stmt(s, &mut found));
    found.0
}
