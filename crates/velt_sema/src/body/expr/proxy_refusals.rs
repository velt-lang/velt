//! The `TypeError` of a write or a `delete` that a proxy's trap refuses by answering `false`
//! (modules are strict code), as an error the function throws (#5474): a caller's `catch` takes it,
//! as in JavaScript. Counted like a trap's own errors (`proxy_field_src`, `any_op`,
//! `record_trap_src`), where the write is.
//!
//! Only in a program with a handler whose `set` or `deleteProperty` trap may answer something else
//! than `true`: every write that may reach a proxy takes the throwing path then, which costs time
//! (#4651). One whose traps all `return true;` compiles as before. Where it isn't counted, the
//! `TypeError` is a runtime fault: a `catch` of the function making the write takes it, and elsewhere
//! the program stops (velt_common `std_hooks::fault_variants`).

use velt_common::{std_key, Span};
use velt_syntax::ast;

use crate::body::FnCx;
use crate::defs::ThrowSrc;
use crate::hir::{TyId, TyKind};

/// The traps whose answer `false` refuses the operation.
pub(super) const REFUSING: [&str; 2] = ["set", "deleteProperty"];

impl FnCx<'_, '_> {
    /// What a refusal of trap `trap` throws (module docs); `None` in a program with none.
    pub(super) fn refusal_error(&mut self, trap: &str) -> Option<TyId> {
        if self.cx.fn_sites.seeds.proxy_fields_off || !self.program_refuses(trap) {
            return None;
        }
        let d = self.cx.prelude_adt("TypeError")?;
        Some(self.cx.ty.intern(TyKind::Adt(d, vec![])))
    }

    /// The operation at `span`, which runs trap `trap` on a proxy, throws its refusal, unless the
    /// list it goes to has a `TypeError` already.
    pub(super) fn refusal_src(&mut self, trap: &str, span: Span) {
        if self.cx.scopes[self.module].is_std || self.cx.is_generated_module(self.module) {
            return;
        }
        let leaves = self.f.catch_depth == 0;
        if leaves && (self.f.proxy_kept || self.f.refusals_kept || self.proxy_fields_off_here()) {
            return;
        }
        let Some(te) = self.refusal_error(trap) else {
            return;
        };
        // A `throws` clause that names other errors: the refusal stays a fault there.
        let clause = (self.body_def.filter(|_| leaves && self.outer.is_empty()))
            .and_then(|d| self.cx.fn_info(d).declared_throws)
            .filter(|t| !t.from_body);
        if clause.is_some_and(|c| self.cx.error_outside(c.ty, Some(te)).is_some()) {
            return;
        }
        let list = self.f.tries.last().unwrap_or(&self.f.uncaught);
        if (list.iter()).any(|s| matches!(s, ThrowSrc::Direct(t, _) if *t == te)) {
            return;
        }
        self.cx.fn_sites.proxy_fields = true;
        self.proxy_field_spans.insert(span);
        self.throw_src(ThrowSrc::Direct(te, span));
    }

    /// Does `err`, the `throws` clause of a closure, leave out what a refused write throws?
    pub(super) fn clause_keeps_refusals(&mut self, err: Option<TyId>) -> bool {
        let te = REFUSING.iter().find_map(|t| self.refusal_error(t));
        te.is_some() && self.cx.error_outside(err, te).is_some()
    }

    /// The trap whose refusal the `Proxy` method `name` gives back as `false`.
    pub(super) fn refused_by(name: &str) -> Option<&'static str> {
        match name {
            std_key!(proxy_set) => Some("set"),
            std_key!(proxy_delete_property) => Some("deleteProperty"),
            _ => None,
        }
    }
}

/// May the trap `trap` of handler `e`, one that `may_trap` finds, answer something else than `true`?
/// Not when it is a function written in the literal and each `return` of its body is `true`.
pub(super) fn may_refuse(
    e: &ast::Expr,
    trap: &str,
    inits: &rustc_hash::FxHashMap<&str, Vec<&ast::Expr>>,
) -> bool {
    if !super::proxy_field_errors::may_trap(e, trap, inits) {
        return false;
    }
    match &e.kind {
        ast::ExprKind::Paren(x) => may_refuse(x, trap, inits),
        ast::ExprKind::Object(props) => props.iter().any(|p| match p {
            ast::ObjectProp::KeyValue(k, f) if k.name == trap => !accepts(f),
            ast::ObjectProp::Method(f) if f.sig.name.name == trap => !returns_true(&f.body),
            ast::ObjectProp::KeyValue(k, _) | ast::ObjectProp::Shorthand(k) => {
                k.name == trap || crate::symbols::is_computed_key(k)
            }
            ast::ObjectProp::Method(f) => crate::symbols::is_computed_key(&f.sig.name),
            ast::ObjectProp::Spread(_) => true,
        }),
        ast::ExprKind::Ident(n) => inits.get(n.name.as_str()).is_none_or(|es| {
            es.iter().any(|x| match &x.kind {
                ast::ExprKind::Object(_) => may_refuse(x, trap, inits),
                _ => true,
            })
        }),
        _ => true,
    }
}

/// Is `f` a function that answers nothing but `true`?
fn accepts(f: &ast::Expr) -> bool {
    match &f.kind {
        ast::ExprKind::Paren(x) => accepts(x),
        ast::ExprKind::Arrow { body, .. } => match body {
            ast::ArrowBody::Expr(e) => is_true(e),
            ast::ArrowBody::Block(b) => returns_true(b),
        },
        ast::ExprKind::Function(f) => returns_true(&f.body),
        _ => false,
    }
}

fn is_true(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Paren(x) => is_true(x),
        ast::ExprKind::Lit(ast::Lit::Bool(b)) => *b,
        _ => false,
    }
}

/// Is every `return` of `b`, those of functions in it aside, `return true;`?
fn returns_true(b: &ast::Block) -> bool {
    b.stmts.iter().all(only_true)
}

fn only_true(s: &ast::Stmt) -> bool {
    use ast::StmtKind as S;
    match &s.kind {
        S::Return(e) => e.as_ref().is_some_and(is_true),
        S::If { then, els, .. } => returns_true(then) && els.iter().all(|e| only_true(e)),
        S::While { body, .. } | S::DoWhile { body, .. } => returns_true(body),
        S::For { body, .. } | S::ForOf { body, .. } => returns_true(body),
        S::Block(b) | S::Unsafe(b) => returns_true(b),
        S::Switch { cases, .. } => cases.iter().all(|c| c.body.iter().all(only_true)),
        S::Labeled { body, .. } => only_true(body),
        S::Try {
            body,
            catch,
            finally,
        } => {
            let catch = catch.as_ref().is_none_or(|(_, b)| returns_true(b));
            returns_true(body) && catch && finally.as_ref().is_none_or(returns_true)
        }
        S::Var(_) | S::Expr(_) | S::Throw(_) => true,
        S::Break(_) | S::Continue(_) | S::Item(_) | S::Empty => true,
    }
}
