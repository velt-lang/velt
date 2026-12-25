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
//!
//! The write of a value an object can't hold, through a record that views the object (#379), counts
<<<<<<< 39c9040a3a
//! the same way ([`FnCx::view_refusal_src`]), in a program that may have such a view
//! (`throws::record_views`).
=======
//! the same way ([`FnCx::view_refusal_src`]), in a program that may make such a view: the `catch`es
//! of one without any take what the program throws alone. A record of `any` or `unknown` values may
//! be one, and any in a program that names the type `any`. A program that makes one otherwise (of
//! what `JSON.parse` gives, of an object literal type) is known to once its bodies are checked, and
//! is checked again ([`Ctx::note_record_views`]).
>>>>>>> 3605e65dbd

use velt_common::{std_key, Span};
use velt_syntax::ast;

use crate::body::FnCx;
use crate::ctx::Ctx;
use crate::defs::ThrowSrc;
use crate::hir::{TyId, TyKind};

/// The traps whose answer `false` refuses the operation.
pub(super) const REFUSING: [&str; 2] = ["set", "deleteProperty"];

impl FnCx<'_, '_> {
    /// What a refusal of trap `trap` throws (module docs); `None` in a program with none.
    pub(super) fn refusal_error(&mut self, trap: &str) -> Option<TyId> {
        if !self.program_refuses(trap) {
            return None;
        }
        self.counted_type_error()
    }

    /// `TypeError`, unless a check without these errors is under way.
    fn counted_type_error(&mut self) -> Option<TyId> {
        if self.cx.fn_sites.seeds.proxy_fields_off {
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
        if let Some(te) = self.refusal_error(trap) {
            if self.count_refusal(te, leaves, span) {
                self.cx.fn_sites.proxy_fields = true;
            }
        }
    }

    /// The write or `delete` at `span`, by `Record`'s method `method` on a record of type `t` that
    /// may be a view of an object (#379), throws the `TypeError` of a value the object can't hold,
    /// as [`Self::refusal_src`] counts a trap's.
    pub(super) fn view_refusal_src(&mut self, t: TyId, method: &str, span: Span) {
        let writes = [
            std_key!(record_set),
            std_key!(record_delete),
            std_key!(record_extend),
        ];
        if !writes.contains(&method) || !self.record_of_strings(t) {
            return;
        }
        if self.cx.scopes[self.module].is_std || self.cx.is_generated_module(self.module) {
            return;
        }
        let leaves = self.f.catch_depth == 0;
        if leaves && (self.f.proxy_kept || self.f.refusals_kept || self.proxy_fields_off_here()) {
            return;
        }
<<<<<<< 39c9040a3a
        if !self.cx.record_views_refuse() {
            self.cx.fn_sites.record_views.uncounted();
=======
        if !self.may_view_record(t) {
            self.cx.fn_sites.uncounted_views = true;
>>>>>>> 3605e65dbd
            return;
        }
        if let Some(te) = self.counted_type_error() {
            if self.count_refusal(te, leaves, span) {
                self.cx.fn_sites.view_refusals = true;
            }
        }
    }

    /// May the program make a view of an object as the record type `t`, as far as this check can
    /// tell while bodies are checked (module docs)?
    fn may_view_record(&mut self, t: TyId) -> bool {
        let sites = &self.cx.fn_sites;
        sites.seeds.record_views || sites.is_last() || self.record_of_dynamic(t) || self.names_any()
    }

    /// Does the program's own code name the type `any`?
    fn names_any(&mut self) -> bool {
        struct Find(bool);
        impl<'a> velt_syntax::visit::Visit<'a> for Find {
            fn ty(&mut self, t: &'a ast::TypeExpr) {
                if let ast::TypeExprKind::Named { path, .. } = &t.kind {
                    self.0 |= path.len() == 1 && path[0].name == "any";
                }
            }
        }
        if let Some(b) = self.cx.object_copies.names_any {
            return b;
        }
        let mut f = Find(false);
        for m in self.cx.modules.iter().filter(|m| !m.is_std) {
            velt_syntax::visit::walk_module(&m.ast, &mut f);
        }
        self.cx.object_copies.names_any = Some(f.0);
        f.0
    }

    /// The error `te` of the operation at `span`, counted (`leaves`: outside a `try` with a
    /// `catch` in its function); whether it was.
    fn count_refusal(&mut self, te: TyId, leaves: bool, span: Span) -> bool {
        // A `throws` clause that names other errors: the refusal stays a fault there.
        let clause = (self.body_def.filter(|_| leaves && self.outer.is_empty()))
            .and_then(|d| self.cx.fn_info(d).declared_throws)
            .filter(|t| !t.from_body);
        if clause.is_some_and(|c| self.cx.error_outside(c.ty, Some(te)).is_some()) {
            return false;
        }
        let list = self.f.tries.last().unwrap_or(&self.f.uncaught);
        if (list.iter()).any(|s| matches!(s, ThrowSrc::Direct(t, _) if *t == te)) {
            return false;
        }
        self.proxy_field_spans.insert(span);
        self.throw_src(ThrowSrc::Direct(te, span));
        true
    }

    /// Does `err`, the `throws` clause of a closure, leave out what a refused write throws?
    pub(super) fn clause_keeps_refusals(&mut self, err: Option<TyId>) -> bool {
        let te = self.counted_type_error();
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

impl Ctx<'_> {
    /// After the bodies: a check that left the writes of records uncounted, of a program found to
    /// convert to such a record, is made again with them.
    pub(crate) fn note_record_views(&mut self) {
        let sites = &self.fn_sites;
        if sites.uncounted_views
            && !sites.seeds.record_views
            && !sites.seeds.proxy_fields_off
            && crate::body::lazy_std::makes_record_views(self)
        {
            self.fn_sites.find_record_views();
        }
    }
}

/// The traps that answer whether the operation was done, or whether the key is there.
const ANSWERING: [&str; 4] = ["set", "has", "deleteProperty", "defineProperty"];

impl FnCx<'_, '_> {
    /// The value `e` a trap answers, of type `ret` (`boolean`).
    pub(in crate::body) fn trap_answer(&mut self, e: &ast::Expr, ret: TyId) -> crate::hir::Expr {
        let h = self.expr(e, Some(ret), crate::body::Want::Move);
        match self.cx.dynamic(h.ty).is_some() {
            true => self.truthy(h),
            false => self.coerce(h, ret),
        }
    }

    /// `value` (or the variable `name`) is property `name` of a literal, of type `exp`: a trap of a
    /// `ProxyHandler` whose answer JavaScript tests for truthiness. One typed `any` converts so
    /// (`returned`), an `undefined` of a trap that reaches its end refusing the write.
    pub(super) fn note_answer(
        &mut self,
        name: &ast::Ident,
        value: Option<&ast::Expr>,
        exp: Option<TyId>,
    ) {
        if !ANSWERING.contains(&name.name.as_str()) {
            return;
        }
        let Some(exp) = exp.map(|t| self.cx.ty.core(t).unwrap_or(t)) else {
            return;
        };
        // Of the handler's own type: `(target: any, p: string | symbol, …) => boolean`.
        let trap = match self.cx.ty.kind(exp) {
            TyKind::FnPtr { params, ret, .. } => {
                *ret == self.cx.ty.bool_
                    && params
                        .first()
                        .is_some_and(|p| self.cx.dynamic(*p).is_some())
                    && (params.get(1)).is_some_and(|p| self.cx.dynamic(*p).is_none())
            }
            _ => false,
        };
        if trap {
            let span = value.map_or(name.span, |v| v.span);
            self.f.trap_answers.insert(span);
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

/// Does function body `b` answer nothing but `true`: each `return` in it, those of functions in it
/// aside, is `return true;`, and it doesn't reach its end, which answers `undefined`?
fn returns_true(b: &ast::Block) -> bool {
    b.stmts.iter().all(only_true) && ends(b)
}

fn all_true(b: &ast::Block) -> bool {
    b.stmts.iter().all(only_true)
}

/// Does `b` surely return or throw, as far as its statements' shapes tell?
fn ends(b: &ast::Block) -> bool {
    b.stmts.iter().any(stmt_ends)
}

fn stmt_ends(s: &ast::Stmt) -> bool {
    use ast::StmtKind as S;
    match &s.kind {
        S::Return(_) | S::Throw(_) => true,
        S::If { then, els, .. } => ends(then) && els.as_ref().is_some_and(|e| stmt_ends(e)),
        S::Block(b) | S::Unsafe(b) => ends(b),
        S::Try {
            body,
            catch,
            finally,
        } => {
            finally.as_ref().is_some_and(ends)
                || (ends(body) && catch.as_ref().is_none_or(|(_, b)| ends(b)))
        }
        _ => false,
    }
}

fn only_true(s: &ast::Stmt) -> bool {
    use ast::StmtKind as S;
    match &s.kind {
        S::Return(e) => e.as_ref().is_some_and(is_true),
        S::If { then, els, .. } => all_true(then) && els.iter().all(|e| only_true(e)),
        S::While { body, .. } | S::DoWhile { body, .. } => all_true(body),
        S::For { body, .. } | S::ForOf { body, .. } => all_true(body),
        S::Block(b) | S::Unsafe(b) => all_true(b),
        S::Switch { cases, .. } => cases.iter().all(|c| c.body.iter().all(only_true)),
        S::Labeled { body, .. } => only_true(body),
        S::Try {
            body,
            catch,
            finally,
        } => {
            let catch = catch.as_ref().is_none_or(|(_, b)| all_true(b));
            all_true(body) && catch && finally.as_ref().is_none_or(all_true)
        }
        S::Var(_) | S::Expr(_) | S::Throw(_) => true,
        S::Break(_) | S::Continue(_) | S::Item(_) | S::Empty => true,
    }
}
