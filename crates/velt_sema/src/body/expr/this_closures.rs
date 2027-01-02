//! Arrows that return `this` (#3805): `const f = () => r;` with `r` a `const` holding `this`, or
//! `const f = () => { const r = this; return r; };`, in a method declared `: this`. TypeScript
//! types such an arrow's result as `this`, so the method may return its call (`return f();`).
//! An arrow's `this` is the method's own, so the call gives the receiver itself.
//!
//! Decided from the arrow's source where the `const` is declared: every `return` of the arrow
//! (not of the closures inside it) gives `this`, an alias of it (a `const` of the method's,
//! [`FnCx::note_this_alias`], or one the arrow declares as `const r = this`), a call of another
//! such arrow, or a conditional of these, and the body ends in a `return`. A name the arrow
//! declares in any other way hides the method's alias of that name.

use rustc_hash::FxHashSet;
use velt_syntax::ast::{self, ExprKind as E, PatternKind as P, StmtKind as S};

use crate::body::FnCx;
use crate::hir::{self, DefId};

/// The names an arrow declares, by what they hold.
#[derive(Default)]
struct Names<'a> {
    /// `const r = <this>` at most once, and no other declaration of the name.
    aliases: FxHashSet<&'a str>,
    /// Declared some other way (parameters included).
    other: FxHashSet<&'a str>,
}

impl FnCx<'_, '_> {
    /// `const local = init` of closure `def` (`init` its source): `local` holds the closure
    /// (`Frame::closure_consts`), whose calls are `this` when it is an arrow returning `this`.
    pub(crate) fn note_closure_const(
        &mut self,
        local: hir::LocalId,
        def: DefId,
        init: Option<&ast::Expr>,
    ) {
        self.f.closure_consts.insert(local, def);
        self.note_this_closure(def, init);
    }

    /// `const local = init` of closure `def` (`init` its source): an arrow returning `this`
    /// (module docs) in a method declared `: this`, whose calls are `this` (`is_this_value`).
    fn note_this_closure(&mut self, def: DefId, init: Option<&ast::Expr>) {
        if !self.outer.is_empty() || self.f.assigned_but_this.is_none() {
            return;
        }
        let Some(ast::Expr {
            kind:
                E::Arrow {
                    params,
                    body,
                    is_async: false,
                    ..
                },
            ..
        }) = init
        else {
            return;
        };
        let mut names = Names::default();
        for p in params {
            names.other.insert(p.name.name.as_str());
            if let Some(pat) = &p.pattern {
                bound(pat, &mut names.other);
            }
        }
        let ok = match body {
            ast::ArrowBody::Expr(x) => self.this_like(x, &names),
            ast::ArrowBody::Block(b) => {
                b.stmts.iter().for_each(|s| declared(s, true, &mut names));
                let rets = matches!(b.stmts.last(), Some(s) if matches!(s.kind, S::Return(_)));
                rets && b.stmts.iter().all(|s| self.returns_this_in(s, &names))
            }
        };
        if ok {
            self.this_closures.insert(def);
        }
    }

    /// Does every `return` in `s` (outside closures) give `this`?
    fn returns_this_in(&self, s: &ast::Stmt, names: &Names) -> bool {
        let all = |b: &ast::Block| b.stmts.iter().all(|s| self.returns_this_in(s, names));
        match &s.kind {
            S::Return(Some(x)) => self.this_like(x, names),
            S::Return(None) => false,
            S::If { then, els, .. } => {
                all(then)
                    && els
                        .as_deref()
                        .is_none_or(|e| self.returns_this_in(e, names))
            }
            S::While { body, .. } | S::DoWhile { body, .. } | S::For { body, .. } => all(body),
            S::ForOf { body, .. } | S::Block(body) | S::Unsafe(body) => all(body),
            S::Labeled { body, .. } => self.returns_this_in(body, names),
            S::Switch { cases, .. } => cases
                .iter()
                .all(|c| c.body.iter().all(|s| self.returns_this_in(s, names))),
            S::Try {
                body,
                catch,
                finally,
            } => {
                all(body)
                    && catch.as_ref().is_none_or(|(_, b)| all(b))
                    && finally.as_deref().is_none_or(all)
            }
            S::Var(_)
            | S::Expr(_)
            | S::Throw(_)
            | S::Break(_)
            | S::Continue(_)
            | S::Item(_)
            | S::Empty => true,
        }
    }

    /// Is `x`, returned by the arrow, `this` (module docs)?
    fn this_like(&self, x: &ast::Expr, names: &Names) -> bool {
        match &x.kind {
            E::Paren(x) => self.this_like(x, names),
            E::This => true,
            E::Ident(id) if names.aliases.contains(id.name.as_str()) => true,
            E::Ident(id) => {
                !names.other.contains(id.name.as_str())
                    && self
                        .method_local(&id.name)
                        .is_some_and(|l| self.this_aliases.contains(&l))
            }
            E::Call { callee, args, .. } if args.is_empty() => match &callee.kind {
                E::Ident(id) if !names.aliases.contains(id.name.as_str()) => {
                    !names.other.contains(id.name.as_str())
                        && self.method_local(&id.name).is_some_and(|l| {
                            self.f
                                .closure_consts
                                .get(&l)
                                .is_some_and(|d| self.this_closures.contains(d))
                        })
                }
                _ => false,
            },
            E::Cond { then, els, .. } => self.this_like(then, names) && self.this_like(els, names),
            _ => false,
        }
    }

    /// The method's local `name` names here, without capturing anything.
    fn method_local(&self, name: &str) -> Option<hir::LocalId> {
        (self.f.scopes.iter().rev()).find_map(|s| s.names.get(name).copied())
    }

    /// Is the call `callee` a call of an arrow returning `this` (`note_this_closure`)?
    pub(super) fn is_this_closure_call(&self, callee: &hir::Callee) -> bool {
        match callee {
            hir::Callee::Def(d, _) => self.this_closures.contains(d),
            hir::Callee::Indirect(f) => match &f.kind {
                hir::ExprKind::Local(l, _) => {
                    (self.f.closure_consts.get(l)).is_some_and(|d| self.this_closures.contains(d))
                }
                _ => false,
            },
            _ => false,
        }
    }
}

/// Into `names`, the names `s` declares outside closures.
fn declared<'a>(s: &'a ast::Stmt, top: bool, names: &mut Names<'a>) {
    let block = |b: &'a ast::Block, names: &mut Names<'a>| {
        b.stmts.iter().for_each(|s| declared(s, false, names));
    };
    match &s.kind {
        S::Var(v) => match (&v.pattern.kind, v.kind, &v.init) {
            (P::Ident(id), ast::VarKind::Const, Some(init))
                if top
                    && v.ty.is_none()
                    && is_this(init)
                    && !names.other.contains(id.name.as_str()) =>
            {
                if !names.aliases.insert(id.name.as_str()) {
                    names.aliases.remove(id.name.as_str());
                    names.other.insert(id.name.as_str());
                }
            }
            _ => {
                let mut other = FxHashSet::default();
                bound(&v.pattern, &mut other);
                for n in other {
                    names.aliases.remove(n);
                    names.other.insert(n);
                }
            }
        },
        S::If { then, els, .. } => {
            block(then, names);
            if let Some(e) = els {
                declared(e, false, names);
            }
        }
        S::While { body, .. } | S::DoWhile { body, .. } => block(body, names),
        S::For { init, body, .. } => {
            if let Some(i) = init {
                declared(i, false, names);
            }
            block(body, names);
        }
        S::ForOf { pattern, body, .. } => {
            let mut other = FxHashSet::default();
            bound(pattern, &mut other);
            for n in other {
                names.aliases.remove(n);
                names.other.insert(n);
            }
            block(body, names);
        }
        S::Block(b) | S::Unsafe(b) => block(b, names),
        S::Labeled { body, .. } => declared(body, false, names),
        S::Switch { cases, .. } => cases
            .iter()
            .for_each(|c| c.body.iter().for_each(|s| declared(s, false, names))),
        S::Try {
            body,
            catch,
            finally,
        } => {
            block(body, names);
            if let Some((p, b)) = catch {
                if let Some(p) = p {
                    let mut other = FxHashSet::default();
                    bound(p, &mut other);
                    for n in other {
                        names.aliases.remove(n);
                        names.other.insert(n);
                    }
                }
                block(b, names);
            }
            if let Some(f) = finally {
                block(f, names);
            }
        }
        // A declared function or class holds no instance, so returning it is a type error.
        S::Item(_) => {}
        S::Expr(_) | S::Return(_) | S::Throw(_) | S::Break(_) | S::Continue(_) | S::Empty => {}
    }
}

/// Into `out`, the names pattern `p` binds.
fn bound<'a>(p: &'a ast::Pattern, out: &mut FxHashSet<&'a str>) {
    match &p.kind {
        P::Ident(id) => _ = out.insert(id.name.as_str()),
        P::Wildcard => {}
        P::Object { fields, rest } => {
            fields.iter().for_each(|(_, p)| bound(p, out));
            if let Some(r) = rest {
                out.insert(r.name.as_str());
            }
        }
        P::Array { elems, rest } => {
            elems.iter().for_each(|p| bound(p, out));
            if let Some(r) = rest {
                out.insert(r.name.as_str());
            }
        }
        P::Default { pattern, .. } => bound(pattern, out),
    }
}

fn is_this(x: &ast::Expr) -> bool {
    match &x.kind {
        E::Paren(x) => is_this(x),
        E::This => true,
        _ => false,
    }
}
