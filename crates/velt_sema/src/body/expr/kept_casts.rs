//! A type assertion of an option that keeps the option (#4596): `x as T` of a `T | undefined`
//! (or `| null`) `x` reads the value as `x!` reads it and stops the program on a nothing
//! (#1710, `cast_errors::present_cast`), except where the program tests the result for a
//! nothing, as TypeScript code that asserts and then tests does:
//!
//! - the cast is the tested operand of `??`, `||`, `&&`, `!`, `? :`, a comparison with `null` or
//!   `undefined`, or the object of `?.` (`(m.get(k) as number) ?? 0`);
//! - the cast initializes a `const` or `let` without a written type whose every use is such a
//!   test, the condition of an `if` or `while`, or a use a test narrows to the present value
//!   (`const d = xs.find(p) as T; if (!d) return; d.a`; `Guards`).
//!
//! There the cast asserts the payload and the value stays an option, `undefined` included, as
//! TypeScript's run-time value does; the test narrows it as it narrows any option. A variable
//! read where no test narrows it (`if (!d) log(); d.a`) keeps #1710's check: TypeScript types it
//! `T`, and the program stops at the cast where Node's would fail at the read. So does a strict
//! comparison with the nothing the option does not hold (`=== null` of a `T | undefined`, which
//! never holds and narrows nothing), and a `let` written after its declaration (a write may put
//! back a nothing no test removes again).

use velt_common::Span;
use velt_syntax::ast;
use velt_syntax::visit::{walk_stmt, Visit};

use crate::body::FnCx;
use crate::hir::{self, Nothing};

/// A cast that keeps its option, with the nothings it is compared with strictly (`===`, `!==`):
/// the option is kept only when it holds just that nothing.
pub(crate) type KeptCast = (Span, Vec<Nothing>);

impl FnCx<'_, '_> {
    /// Records the casts that `e` tests for a nothing (`kept_option_casts`).
    pub(super) fn keep_tested_casts(&mut self, e: &ast::Expr) {
        if let Some(c) = tested_operand(e).and_then(as_cast) {
            let strict = strict_nothing(e).into_iter().collect();
            self.kept_option_casts.push((c.span, strict));
        }
    }

    /// `h as target` of an option `h` whose cast keeps the option: `h` asserted to
    /// `target | <its nothings>`, or `None` when the cast is not kept or that does not assert.
    pub(super) fn kept_option_cast(
        &mut self,
        h: &hir::Expr,
        target: hir::TyId,
        span: Span,
    ) -> Option<hir::Expr> {
        let payload = self.cx.ty.opt_payload(h.ty)?;
        let n = self.cx.ty.nothing_of(h.ty)?;
        let kept = self.kept_option_casts.iter().filter(|(at, _)| *at == span);
        let mut kept = kept
            .map(|(_, strict)| strict.iter().all(|&s| s == n))
            .peekable();
        if kept.peek().is_none() || !kept.all(|ok| ok) || self.cx.ty.nothing_of(target).is_some() {
            return None;
        }
        if payload == target {
            return Some(h.clone());
        }
        let to = self.cx.ty.option_of(target, n);
        let mark = self.cx.diags.len();
        match self.assert_value(h.clone(), to, span) {
            Ok(v) => Some(v),
            Err(_) => {
                self.cx.diags.truncate(mark);
                None
            }
        }
    }
}

/// The operand `e` tests for a nothing, if any.
pub(super) fn tested_operand(e: &ast::Expr) -> Option<&ast::Expr> {
    use ast::{BinaryOp as B, ExprKind as A};
    match &e.kind {
        A::Binary { op, lhs, rhs } => match op {
            B::Nullish | B::Or | B::And => Some(lhs),
            B::Eq | B::NotEq | B::StrictEq | B::StrictNotEq => {
                match (is_nothing(lhs), is_nothing(rhs)) {
                    (false, true) => Some(lhs),
                    (true, false) => Some(rhs),
                    _ => None,
                }
            }
            _ => None,
        },
        A::Unary {
            op: ast::UnaryOp::Not,
            expr,
        } => Some(expr),
        A::Cond { cond, .. } => Some(cond),
        _ => chain_link_object(e),
    }
}

/// The root of the chain `e` when its first link is a `?.` (`x` of `x?.a.b()`).
fn chain_link_object(mut e: &ast::Expr) -> Option<&ast::Expr> {
    use ast::ExprKind as A;
    let mut first_optional: Option<bool> = None;
    loop {
        let (inner, optional) = match &e.kind {
            A::Member {
                object, optional, ..
            }
            | A::Index {
                object, optional, ..
            } => (object, *optional),
            A::Call {
                callee, optional, ..
            } => (callee, *optional),
            _ => return first_optional.and_then(|o| o.then_some(e)),
        };
        first_optional = Some(optional);
        e = inner;
    }
}

pub(super) fn unparen(mut e: &ast::Expr) -> &ast::Expr {
    while let ast::ExprKind::Paren(inner) = &e.kind {
        e = inner;
    }
    e
}

fn as_cast(e: &ast::Expr) -> Option<&ast::Expr> {
    let e = unparen(e);
    matches!(e.kind, ast::ExprKind::Cast { .. }).then_some(e)
}

/// The nothing `e` compares with strictly (`x === null`, `undefined !== x`), if it does.
fn strict_nothing(e: &ast::Expr) -> Option<Nothing> {
    use ast::{BinaryOp as B, ExprKind as A};
    let A::Binary {
        op: B::StrictEq | B::StrictNotEq,
        lhs,
        rhs,
    } = &e.kind
    else {
        return None;
    };
    [lhs, rhs].iter().find_map(|x| match unparen(x).kind {
        A::Lit(ast::Lit::Null) => Some(Nothing::Null),
        A::Lit(ast::Lit::Undefined) => Some(Nothing::Undefined),
        _ => None,
    })
}

fn is_nothing(e: &ast::Expr) -> bool {
    matches!(
        unparen(e).kind,
        ast::ExprKind::Lit(ast::Lit::Null | ast::Lit::Undefined)
    )
}

pub(super) fn is_name(e: &ast::Expr, name: &str) -> bool {
    matches!(&unparen(e).kind, ast::ExprKind::Ident(i) if i.name == name)
}

/// The span of the cast that `v` initializes its name with, when every use of the name in
/// `rest` is guarded (the second case of the module comment; [`Guards`]).
pub(crate) fn tested_init_cast(v: &ast::VarDecl, rest: &[ast::Stmt]) -> Option<KeptCast> {
    let ast::PatternKind::Ident(name) = &v.pattern.kind else {
        return None;
    };
    if v.ty.is_some() || !matches!(v.kind, ast::VarKind::Const | ast::VarKind::Let) {
        return None;
    }
    let cast = as_cast(v.init.as_ref()?)?;
    let g = guards(v, &name.name, rest, false);
    g.holds().then_some((cast.span, g.strict))
}

/// The uses in `rest` of the `name` that `v` declares ([`Guards`]; `key` as there).
pub(super) fn guards<'n>(
    v: &ast::VarDecl,
    name: &'n str,
    rest: &[ast::Stmt],
    key: bool,
) -> Guards<'n> {
    let mut g = Guards {
        name,
        uses: vec![],
        guarded: vec![],
        given_up: false,
        is_let: matches!(v.kind, ast::VarKind::Let),
        strict: vec![],
        key,
    };
    for (i, s) in rest.iter().enumerate() {
        walk_stmt(s, &mut g);
        if g.exits_when_nothing(s) {
            // `if (!x) return;`: the uses after it read the present value.
            let after: Vec<Span> = rest[i + 1..].iter().flat_map(|s| g.uses_in(s)).collect();
            g.guarded.extend(after);
            rest[i + 1..].iter().for_each(|s| walk_stmt(s, &mut g));
            break;
        }
    }
    g
}

/// The uses of `name` (each `Ident`'s span) and those of them that are guarded: a test for a
/// nothing (`tested_operand`, an `if` or `while` condition), a use where a test narrows the name
/// to its present value (`x && x.a`, `x ? x.a : d`, `if (x) { x.a }`, `x === undefined || x.a`),
/// or a use after an `if` that leaves when the name holds a nothing (`if (!x) return;`). A
/// declaration of the same name in `rest`, or a function there that uses the name of a `let`
/// (which a test does not narrow there), gives up.
pub(super) struct Guards<'n> {
    name: &'n str,
    uses: Vec<Span>,
    guarded: Vec<Span>,
    given_up: bool,
    is_let: bool,
    /// The nothings the name is compared with strictly (`KeptCast`).
    strict: Vec<Nothing>,
    /// The name holds a read by an asserted key (`key_tests`): `typeof x`, an operand of any
    /// comparison and the other uses that take the read with its `undefined` count as guarded too.
    key: bool,
}

impl Guards<'_> {
    /// Is every use of the name guarded?
    pub(super) fn holds(&self) -> bool {
        !self.uses.is_empty()
            && !self.given_up
            && self.uses.iter().all(|u| self.guarded.contains(u))
    }

    /// The uses of the name in statement `s`.
    fn uses_in(&self, s: &ast::Stmt) -> Vec<Span> {
        let mut u = Uses(self.name, vec![]);
        walk_stmt(s, &mut u);
        u.1
    }

    fn uses_in_expr(&self, e: &ast::Expr) -> Vec<Span> {
        let mut u = Uses(self.name, vec![]);
        velt_syntax::visit::walk_expr(e, &mut u);
        u.1
    }

    fn uses_in_block(&self, b: &ast::Block) -> Vec<Span> {
        b.stmts.iter().flat_map(|s| self.uses_in(s)).collect()
    }

    /// `e`, when it is the name itself, as a guarded use.
    fn test_use(&mut self, e: &ast::Expr) {
        if let ast::ExprKind::Ident(i) = &unparen(e).kind {
            if i.name == self.name {
                self.guarded.push(unparen(e).span);
            }
        }
    }

    /// `if (<nothing test>) { …; return; }` without an `else`: past it, the name is present.
    fn exits_when_nothing(&self, s: &ast::Stmt) -> bool {
        let ast::StmtKind::If {
            cond,
            then,
            els: None,
        } = &s.kind
        else {
            return false;
        };
        let exits = then.stmts.last().is_some_and(|s| {
            matches!(
                s.kind,
                ast::StmtKind::Return(_)
                    | ast::StmtKind::Throw(_)
                    | ast::StmtKind::Break(_)
                    | ast::StmtKind::Continue(_)
            )
        });
        exits && self.tests(cond) == Some(false)
    }

    /// `Some(true)` when `e` holds only if the name is present (`x`, `x !== undefined`),
    /// `Some(false)` when only if it is a nothing (`!x`, `x === null`).
    fn tests(&self, e: &ast::Expr) -> Option<bool> {
        use ast::{BinaryOp as B, ExprKind as A};
        let e = unparen(e);
        if is_name(e, self.name) {
            return Some(true);
        }
        match &e.kind {
            A::Unary {
                op: ast::UnaryOp::Not,
                expr,
            } => self.tests(expr).map(|p| !p),
            _ if self.key && super::key_tests::finds_value(e, |x| is_name(x, self.name)) => {
                Some(true)
            }
            // `if (x !== undefined && c)`, `if (!x || c) return;`.
            A::Binary {
                op: op @ (B::And | B::Or),
                lhs,
                rhs,
            } if self.key => {
                let present = *op == B::And;
                [lhs, rhs]
                    .iter()
                    .any(|e| self.tests(e) == Some(present))
                    .then_some(present)
            }
            A::Binary { op, .. } => {
                let present = match op {
                    B::NotEq | B::StrictNotEq => true,
                    B::Eq | B::StrictEq => false,
                    _ => return None,
                };
                let operand = tested_operand(e)?;
                is_name(operand, self.name).then_some(present)
            }
            _ => None,
        }
    }
}

impl<'a> Visit<'a> for Guards<'_> {
    fn stmt(&mut self, s: &'a ast::Stmt) {
        match &s.kind {
            ast::StmtKind::If { cond, then, els } => {
                self.test_use(cond);
                match self.tests(cond) {
                    Some(true) => self.guarded.extend(self.uses_in_block(then)),
                    Some(false) => {
                        let els = els.as_deref().map(|s| self.uses_in(s));
                        self.guarded.extend(els.unwrap_or_default());
                    }
                    None => {}
                }
            }
            ast::StmtKind::While { cond, body } => {
                self.test_use(cond);
                if self.tests(cond) == Some(true) {
                    self.guarded.extend(self.uses_in_block(body));
                }
            }
            _ => {}
        }
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        if matches!(&v.pattern.kind, ast::PatternKind::Ident(i) if i.name == self.name) {
            self.given_up = true;
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        use ast::{BinaryOp as B, ExprKind as A};
        let function = matches!(e.kind, A::Arrow { .. } | A::Function(_));
        if self.is_let && function && !self.uses_in_expr(e).is_empty() {
            self.given_up = true;
        }
        if let ast::ExprKind::Ident(i) = &e.kind {
            if i.name == self.name {
                self.uses.push(e.span);
            }
        }
        if let Some(t) = tested_operand(e) {
            self.test_use(t);
            if is_name(t, self.name) {
                self.strict.extend(strict_nothing(e));
            }
        }
        if self.key {
            for t in super::key_tests::takes_undefined(e) {
                self.test_use(t);
            }
        }
        // A write of a `let` may store a nothing again (module docs).
        if let A::Assign { target, .. } | A::Update { target, .. } = &e.kind {
            if self.is_let && !self.uses_in_expr(target).is_empty() {
                self.given_up = true;
            }
        }
        match &e.kind {
            A::Binary {
                op: op @ (B::And | B::Or),
                lhs,
                rhs,
            } if self.tests(lhs) == Some(*op == B::And) => {
                self.guarded.extend(self.uses_in_expr(rhs));
            }
            A::Cond { cond, then, els } => match self.tests(cond) {
                Some(true) => self.guarded.extend(self.uses_in_expr(then)),
                Some(false) => self.guarded.extend(self.uses_in_expr(els)),
                None => {}
            },
            _ => {}
        }
    }
}

/// The spans of the `Ident`s named `.0`.
pub(super) struct Uses<'n>(pub &'n str, pub Vec<Span>);

impl<'a> Visit<'a> for Uses<'_> {
    fn expr(&mut self, e: &'a ast::Expr) {
        if matches!(&e.kind, ast::ExprKind::Ident(i) if i.name == self.0) {
            self.1.push(e.span);
        }
    }
}
