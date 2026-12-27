//! A walk over a program's AST that may change it: every body, initializer and default, also in
//! nested functions and classes. A rewrite implements what it changes and lets the rest walk.

use velt_syntax::ast::{self, ExprKind as E, ItemKind as I, PatternKind as P, StmtKind as S};

use crate::ast_walk::children_mut;

pub(crate) trait MutWalk {
    /// The fields' initializers, the constructor and the methods of a class or `struct`.
    fn class(&mut self, t: &mut ast::TypeDecl) {
        walk_class(self, t);
    }

    fn expr(&mut self, e: &mut ast::Expr) {
        walk_expr(self, e);
    }

    fn item(&mut self, item: &mut ast::Item) {
        match &mut item.kind {
            I::Function(f) => self.func(f),
            I::Struct(t) | I::Class(t) => self.class(t),
            I::Extend(e) => e.methods.iter_mut().for_each(|m| self.func(&mut m.decl)),
            I::Interface(i) => {
                for b in i.methods.iter_mut().filter_map(|m| m.body.as_mut()) {
                    self.block(b);
                }
            }
            I::Var(v) => {
                if let Some(e) = &mut v.init {
                    self.expr(e);
                }
            }
            I::Augment(a) => a.items.iter_mut().for_each(|i| self.item(i)),
            I::Namespace(n) => n.items.iter_mut().for_each(|i| self.item(i)),
            I::Import(_) | I::Enum(_) | I::TypeAlias(_) | I::ExternFn(_) => {}
        }
    }

    fn func(&mut self, f: &mut ast::FnDecl) {
        for p in &mut f.sig.params {
            self.opt_expr(p.default.as_mut());
            self.pattern(p.pattern.as_mut());
        }
        self.block(&mut f.body);
    }

    fn block(&mut self, b: &mut ast::Block) {
        velt_common::work_counts::add(velt_common::work_counts::Work::SourceBlocks, 1);
        for s in &mut b.stmts {
            self.stmt(s);
        }
    }

    fn opt_expr(&mut self, e: Option<&mut ast::Expr>) {
        if let Some(e) = e {
            self.expr(e);
        }
    }

    fn stmt(&mut self, s: &mut ast::Stmt) {
        match &mut s.kind {
            S::Var(v) => {
                self.opt_expr(v.init.as_mut());
                self.pattern(Some(&mut v.pattern));
            }
            S::Expr(e) | S::Throw(e) | S::Return(Some(e)) => self.expr(e),
            S::If { cond, then, els } => {
                self.expr(cond);
                self.block(then);
                if let Some(e) = els {
                    self.stmt(e);
                }
            }
            S::While { cond, body } | S::DoWhile { body, cond } => {
                self.expr(cond);
                self.block(body);
            }
            S::For {
                init,
                cond,
                update,
                body,
            } => {
                if let Some(i) = init {
                    self.stmt(i);
                }
                self.opt_expr(cond.as_mut());
                self.opt_expr(update.as_mut());
                self.block(body);
            }
            S::ForOf { iter, body, .. } => {
                self.expr(iter);
                self.block(body);
            }
            S::Block(b) | S::Unsafe(b) => self.block(b),
            S::Labeled { body, .. } => self.stmt(body),
            S::Switch {
                discriminant,
                cases,
            } => {
                self.expr(discriminant);
                for c in cases {
                    self.opt_expr(c.test.as_mut());
                    for s in &mut c.body {
                        self.stmt(s);
                    }
                }
            }
            S::Try {
                body,
                catch,
                finally,
            } => {
                self.block(body);
                if let Some((_, c)) = catch {
                    self.block(c);
                }
                if let Some(f) = finally {
                    self.block(f);
                }
            }
            S::Item(item) => self.item(item),
            S::Return(None) | S::Break(_) | S::Continue(_) | S::Empty => {}
        }
    }

    /// The defaults in a pattern (`{ a = e }`).
    fn pattern(&mut self, p: Option<&mut ast::Pattern>) {
        match p.map(|p| &mut p.kind) {
            Some(P::Object { fields, .. }) => {
                fields.iter_mut().for_each(|(_, q)| self.pattern(Some(q)));
            }
            Some(P::Array { elems, .. }) => {
                elems.iter_mut().for_each(|q| self.pattern(Some(q)));
            }
            Some(P::Default { pattern, value }) => {
                self.pattern(Some(pattern));
                self.expr(value);
            }
            Some(P::Ident(_) | P::Wildcard) | None => {}
        }
    }

    /// The body and the parameters' defaults of an arrow.
    fn arrow_inside(&mut self, params: &mut [ast::ArrowParam], body: &mut ast::ArrowBody) {
        match body {
            ast::ArrowBody::Block(b) => self.block(b),
            ast::ArrowBody::Expr(x) => self.expr(x),
        }
        for p in params {
            self.opt_expr(p.default.as_mut());
            self.pattern(p.pattern.as_mut());
        }
    }
}

pub(crate) fn walk_class<W: MutWalk + ?Sized>(w: &mut W, t: &mut ast::TypeDecl) {
    for e in t.fields.iter_mut().filter_map(|f| f.default.as_mut()) {
        w.expr(e);
    }
    if let Some(c) = &mut t.constructor {
        w.func(c);
    }
    for m in &mut t.methods {
        w.func(&mut m.decl);
    }
}

pub(crate) fn walk_expr<W: MutWalk + ?Sized>(w: &mut W, e: &mut ast::Expr) {
    match &mut e.kind {
        E::Arrow { params, body, .. } => return w.arrow_inside(params, body),
        E::Function(d) => return w.func(d),
        E::Object(props) => {
            for p in props.iter_mut() {
                if let ast::ObjectProp::Method(d) = p {
                    w.func(d);
                }
            }
        }
        _ => {}
    }
    children_mut(e, &mut |c| w.expr(c));
}
