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
        walk_item(self, item);
    }

    fn func(&mut self, f: &mut ast::FnDecl) {
        for p in &mut f.sig.params {
            self.opt_expr(p.default.as_deref_mut());
            self.pattern(p.pattern.as_deref_mut());
        }
        self.block(&mut f.body);
    }

    fn block(&mut self, b: &mut ast::Block) {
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
        walk_stmt(self, s);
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
            self.opt_expr(p.default.as_deref_mut());
            self.pattern(p.pattern.as_deref_mut());
        }
    }
}

pub(crate) fn walk_item<W: MutWalk + ?Sized>(w: &mut W, item: &mut ast::Item) {
    match &mut item.kind {
        I::Function(f) => w.func(f),
        I::Struct(t) | I::Class(t) => w.class(t),
        I::Extend(e) => e.methods.iter_mut().for_each(|m| w.func(&mut m.decl)),
        I::Interface(i) => {
            for b in i.methods.iter_mut().filter_map(|m| m.body.as_mut()) {
                w.block(b);
            }
        }
        I::Var(v) => {
            if let Some(e) = &mut v.init {
                w.expr(e);
            }
        }
        I::Augment(a) => a.items.iter_mut().for_each(|i| w.item(i)),
        I::Namespace(n) => n.items.iter_mut().for_each(|i| w.item(i)),
        I::Import(_) | I::Enum(_) | I::TypeAlias(_) | I::ExternFn(_) => {}
    }
}

pub(crate) fn walk_stmt<W: MutWalk + ?Sized>(w: &mut W, s: &mut ast::Stmt) {
    match &mut s.kind {
        S::Var(v) => {
            w.opt_expr(v.init.as_mut());
            w.pattern(Some(&mut v.pattern));
        }
        S::Expr(e) | S::Throw(e) | S::Return(Some(e)) => w.expr(e),
        S::If { cond, then, els } => {
            w.expr(cond);
            w.block(then);
            if let Some(e) = els {
                w.stmt(e);
            }
        }
        S::While { cond, body } | S::DoWhile { body, cond } => {
            w.expr(cond);
            w.block(body);
        }
        S::For {
            init,
            cond,
            update,
            body,
        } => {
            if let Some(i) = init {
                w.stmt(i);
            }
            w.opt_expr(cond.as_deref_mut());
            w.opt_expr(update.as_deref_mut());
            w.block(body);
        }
        S::ForOf { iter, body, .. } => {
            w.expr(iter);
            w.block(body);
        }
        S::Block(b) | S::Unsafe(b) => w.block(b),
        S::Labeled { body, .. } => w.stmt(body),
        S::Switch {
            discriminant,
            cases,
        } => {
            w.expr(discriminant);
            for c in cases {
                w.opt_expr(c.test.as_mut());
                for s in &mut c.body {
                    w.stmt(s);
                }
            }
        }
        S::Try {
            body,
            catch,
            finally,
        } => {
            w.block(body);
            if let Some((_, c)) = catch {
                w.block(c);
            }
            if let Some(f) = finally {
                w.block(f);
            }
        }
        S::Item(item) => w.item(item),
        S::Return(None) | S::Break(_) | S::Continue(_) | S::Empty => {}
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
