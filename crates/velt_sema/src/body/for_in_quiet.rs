//! May the body of `for (k in r)` delete a key of `r` and add it again (or run code that could)?
//! JavaScript visits the keys `r` had when the loop started that are still there when reached; a
//! key deleted and added again before it is reached is visited where it was. The live walk of
//! std/prelude/record_walk.velt cannot see that (the key moves to the end, past the walk's end),
//! so only a loop whose body runs no code of its own and deletes nothing is walked live: its
//! statements are the plain ones (declarations, assignments, `if`, loops of its own, `switch`,
//! `break`, `continue`, `return`), its expressions compute strings, numbers and booleans, call
//! only methods of strings, and read and write keys of no record but `r` itself, when the loop
//! names it by a variable the body does not assign (a property may be a getter): any other
//! record, and any array, may be a view of an object reached through `any`, whose keyed reads
//! and writes run its getters, setters or proxy traps (velt_vir `lower/record_view.rs`,
//! `lower/array_view.rs`). It uses no operator or conversion a type may define. Any other loop
//! is the loop over `Object.keys` of the record held at the start, each key tested for presence
//! when reached (`for_in_record`).

use rustc_hash::FxHashMap;
use velt_syntax::ast::{self, BinaryOp as B, ExprKind as E, StmtKind as S, UnaryOp as U};
use velt_syntax::visit::{walk_expr, Visit};

use super::FnCx;
use crate::hir::{TyId, TyKind};

/// The names a body check knows apart: the loop's key, the names the body declares (unknown to a
/// trial check from outside the loop), and the variable holding the record walked, when the body
/// may read and write the record through it.
struct Names<'a> {
    key: &'a str,
    inner: FxHashMap<&'a str, Option<&'a ast::Expr>>,
    rec: Option<&'a str>,
}

impl FnCx<'_, '_> {
    /// Is `body` of `for (key in rec)` quiet (see the header)?
    pub(super) fn for_in_body_quiet(
        &mut self,
        key: &str,
        rec: &ast::Expr,
        body: &ast::Block,
    ) -> bool {
        let Some(inner) = declared(body) else {
            return false;
        };
        let rec = name_of(rec).filter(|r| *r != key && !assigns(body, r, &inner));
        let n = Names { key, inner, rec };
        body.stmts.iter().all(|s| self.quiet_stmt(&n, s))
    }

    fn quiet_stmt(&mut self, n: &Names, s: &ast::Stmt) -> bool {
        match &s.kind {
            S::Var(d) => {
                matches!(d.kind, ast::VarKind::Let | ast::VarKind::Const)
                    && matches!(d.pattern.kind, ast::PatternKind::Ident(_))
                    && d.init.as_ref().is_none_or(|e| self.quiet_expr(n, e))
            }
            S::Expr(e) | S::Throw(e) | S::Return(Some(e)) => self.quiet_expr(n, e),
            S::Return(None) | S::Break(_) | S::Continue(_) | S::Empty => true,
            S::If { cond, then, els } => {
                self.quiet_expr(n, cond)
                    && self.quiet_block(n, then)
                    && els.as_ref().is_none_or(|s| self.quiet_stmt(n, s))
            }
            S::While { cond, body } | S::DoWhile { body, cond } => {
                self.quiet_expr(n, cond) && self.quiet_block(n, body)
            }
            S::For {
                init,
                cond,
                update,
                body,
            } => {
                init.as_ref().is_none_or(|s| self.quiet_stmt(n, s))
                    && cond.as_ref().is_none_or(|e| self.quiet_expr(n, e))
                    && update.as_ref().is_none_or(|e| self.quiet_expr(n, e))
                    && self.quiet_block(n, body)
            }
            S::Block(b) => self.quiet_block(n, b),
            S::Labeled { body, .. } => self.quiet_stmt(n, body),
            S::Switch {
                discriminant,
                cases,
            } => {
                self.quiet_expr(n, discriminant)
                    && cases.iter().all(|c| {
                        c.test.as_ref().is_none_or(|e| self.quiet_expr(n, e))
                            && c.body.iter().all(|s| self.quiet_stmt(n, s))
                    })
            }
            _ => false,
        }
    }

    fn quiet_block(&mut self, n: &Names, b: &ast::Block) -> bool {
        b.stmts.iter().all(|s| self.quiet_stmt(n, s))
    }

    fn quiet_expr(&mut self, n: &Names, e: &ast::Expr) -> bool {
        match &e.kind {
            E::Lit(_) | E::Ident(_) | E::This => true,
            E::Paren(x) | E::NonNull(x) => self.quiet_expr(n, x),
            E::Template { exprs, .. } => exprs
                .iter()
                .all(|x| self.quiet_expr(n, x) && self.plain(n, x)),
            E::Unary { op, expr } => match op {
                U::Delete => false,
                U::Not | U::TypeOf | U::Void => self.quiet_expr(n, expr),
                U::Neg | U::Plus | U::BitNot => self.quiet_expr(n, expr) && self.plain(n, expr),
            },
            E::Binary { op, lhs, rhs } => {
                self.quiet_expr(n, lhs)
                    && self.quiet_expr(n, rhs)
                    && match op {
                        B::And | B::Or | B::Nullish | B::StrictEq | B::StrictNotEq => true,
                        // Not on an `any`, which may be a proxy whose `has` trap runs code.
                        B::In => self.holder(n, rhs),
                        B::Eq | B::NotEq if is_nothing(lhs) || is_nothing(rhs) => true,
                        _ => self.plain(n, lhs) && self.plain(n, rhs),
                    }
            }
            E::Assign { op, target, value } => {
                self.quiet_expr(n, value)
                    && self.quiet_target(n, target)
                    && match op {
                        None | Some(B::And | B::Or | B::Nullish) => true,
                        Some(_) => self.plain(n, target) && self.plain(n, value),
                    }
            }
            E::Update { target, .. } => self.quiet_target(n, target) && self.plain(n, target),
            E::Cond { cond, then, els } => {
                self.quiet_expr(n, cond) && self.quiet_expr(n, then) && self.quiet_expr(n, els)
            }
            E::Member {
                object,
                optional: false,
                ..
            } => self.quiet_expr(n, object) && self.holder(n, object),
            E::Index {
                object,
                index,
                more,
                optional: false,
            } => {
                more.is_empty()
                    && self.quiet_expr(n, object)
                    && self.quiet_expr(n, index)
                    && self.plain(n, index)
                    && self.holder(n, object)
            }
            E::Call {
                callee,
                args,
                optional: false,
                ..
            } => self.quiet_call(n, callee, args),
            E::Array(items) => items.iter().all(|x| self.quiet_expr(n, x)),
            E::NumArray(_) => true,
            E::Object(props) => props.iter().all(|p| match p {
                ast::ObjectProp::KeyValue(_, x) => self.quiet_expr(n, x),
                ast::ObjectProp::Shorthand(_) => true,
                _ => false,
            }),
            _ => false,
        }
    }

    /// `object.name(args)`: a method of a string, with plain arguments.
    fn quiet_call(&mut self, n: &Names, callee: &ast::Expr, args: &[ast::Expr]) -> bool {
        let E::Member {
            object,
            prop: _,
            optional: false,
        } = &callee.kind
        else {
            return false;
        };
        if !self.quiet_expr(n, object) || !args.iter().all(|a| self.quiet_expr(n, a)) {
            return false;
        }
        self.type_of(n, object)
            .is_some_and(|t| self.cx.string_like(t))
            && args.iter().all(|a| self.plain(n, a))
    }

    /// An assignment target: a name, or a key of the record walked.
    fn quiet_target(&mut self, n: &Names, target: &ast::Expr) -> bool {
        match &target.kind {
            E::Paren(x) => self.quiet_target(n, x),
            E::Ident(_) => true,
            E::Member { .. } | E::Index { .. } => self.quiet_expr(n, target),
            _ => false,
        }
    }

    /// Does reading a key or element of `e` run no code: a string, or the record walked by the
    /// path the loop names it with (a view of it is walked by its list of keys)?
    fn holder(&mut self, n: &Names, e: &ast::Expr) -> bool {
        if n.rec.is_some_and(|r| name_of(e) == Some(r)) {
            return true;
        }
        self.type_of(n, e).is_some_and(|t| self.cx.string_like(t))
    }

    /// Is `e` a string, number or boolean (or a nothing of one), which no operator, conversion or
    /// comparison of the program's types touches?
    fn plain(&mut self, n: &Names, e: &ast::Expr) -> bool {
        if let E::Lit(_) | E::Template { .. } = &e.kind {
            return true;
        }
        let Some(mut t) = self.type_of(n, e) else {
            return false;
        };
        while let TyKind::Option(inner, _) = self.cx.ty.kind(t) {
            t = *inner;
        }
        self.cx.string_like(t)
            || matches!(
                self.cx.ty.kind(t),
                TyKind::Int(_) | TyKind::Float(_) | TyKind::Bool | TyKind::Literal(_)
            )
    }

    /// The type of `e`: a string for the loop's key, a value of a record or array the key or a
    /// local of the body indexes, a length, a local the body declares with a literal, else a trial
    /// check from outside the loop (`None` when that cannot see a name `e` uses).
    fn type_of(&mut self, n: &Names, e: &ast::Expr) -> Option<TyId> {
        match &e.kind {
            E::Paren(x) => return self.type_of(n, x),
            E::Ident(id) if n.inner.contains_key(id.name.as_str()) => {
                let lit = n.inner[id.name.as_str()]?;
                return self.trial_type(lit);
            }
            E::Ident(id) if id.name == n.key => return Some(self.cx.ty.str_),
            E::Template { .. } => return Some(self.cx.ty.str_),
            E::Binary { op, lhs, rhs } if mentions(n, e) => {
                let (l, r) = (self.type_of(n, lhs)?, self.type_of(n, rhs)?);
                let string = |cx: &crate::ctx::Ctx, t| cx.string_like(t);
                let number = |cx: &crate::ctx::Ctx, t| {
                    matches!(cx.ty.kind(t), TyKind::Int(_) | TyKind::Float(_))
                };
                return match op {
                    B::Add if string(self.cx, l) || string(self.cx, r) => Some(self.cx.ty.str_),
                    B::Add | B::Sub | B::Mul | B::Div | B::Rem
                        if number(self.cx, l) && number(self.cx, r) =>
                    {
                        Some(self.cx.ty.f64)
                    }
                    _ => None,
                };
            }
            E::Index {
                object,
                index,
                more,
                optional: false,
            } if more.is_empty() && (mentions(n, object) || mentions(n, index)) => {
                let t = self.type_of(n, object)?;
                if let Some((_, v)) = self.record_args(t) {
                    return Some(v);
                }
                if self.cx.string_like(t) {
                    return Some(self.cx.ty.str_);
                }
                return self.cx.ty.array_elem(t);
            }
            E::Member {
                object,
                prop,
                optional: false,
            } if prop.name == "length" && mentions(n, object) => {
                let t = self.type_of(n, object)?;
                let sized = self.cx.string_like(t) || self.cx.ty.array_elem(t).is_some();
                return sized.then_some(self.cx.ty.f64);
            }
            _ => {}
        }
        if mentions(n, e) {
            return None;
        }
        self.trial_type(e)
    }
}

/// The names `body` declares, each with its initializer when that is its only declaration, with
/// no type written and a literal of a value (`None`: the body declares a function or class, so it
/// is not quiet).
fn declared(body: &ast::Block) -> Option<FxHashMap<&str, Option<&ast::Expr>>> {
    struct Decls<'a> {
        out: FxHashMap<&'a str, Option<&'a ast::Expr>>,
        items: bool,
    }
    impl<'a> Visit<'a> for Decls<'a> {
        fn var_decl(&mut self, v: &'a ast::VarDecl) {
            if let ast::PatternKind::Ident(id) = &v.pattern.kind {
                let lit = v.init.as_ref().filter(|e| {
                    v.ty.is_none()
                        && matches!(&e.kind, E::Lit(l) if !matches!(l, ast::Lit::Null | ast::Lit::Undefined))
                });
                let again = self.out.contains_key(id.name.as_str());
                self.out
                    .insert(id.name.as_str(), if again { None } else { lit });
            }
        }
        fn item(&mut self, _item: &'a ast::Item) {
            self.items = true;
        }
    }
    let mut d = Decls {
        out: FxHashMap::default(),
        items: false,
    };
    velt_syntax::visit::walk_block(body, &mut d);
    (!d.items).then_some(d.out)
}

/// Does `e` name the loop's key or a name the body declares (which a trial check from outside
/// the loop cannot see)?
fn mentions(n: &Names, e: &ast::Expr) -> bool {
    struct Mentions<'n, 'a> {
        n: &'n Names<'a>,
        hit: bool,
    }
    impl<'e> Visit<'e> for Mentions<'_, '_> {
        fn expr(&mut self, e: &'e ast::Expr) {
            if let E::Ident(id) = &e.kind {
                self.hit |= id.name == self.n.key || self.n.inner.contains_key(id.name.as_str());
            }
        }
    }
    let mut seen = Mentions { n, hit: false };
    walk_expr(e, &mut seen);
    seen.hit
}

fn is_nothing(e: &ast::Expr) -> bool {
    matches!(e.kind, E::Lit(ast::Lit::Null | ast::Lit::Undefined))
}

/// Does `body` assign the variable `name` (or declare one that hides it), so that in the body it
/// may hold another record than the one walked?
fn assigns(body: &ast::Block, name: &str, inner: &FxHashMap<&str, Option<&ast::Expr>>) -> bool {
    struct Writes<'r> {
        name: &'r str,
        hit: bool,
    }
    impl<'e> Visit<'e> for Writes<'_> {
        fn expr(&mut self, e: &'e ast::Expr) {
            if let E::Assign { target, .. } | E::Update { target, .. } = &e.kind {
                self.hit |= name_of(target) == Some(self.name);
            }
        }
    }
    if inner.contains_key(name) {
        return true;
    }
    let mut w = Writes { name, hit: false };
    velt_syntax::visit::walk_block(body, &mut w);
    w.hit
}

/// The variable `e` is (`a` of `a` or `(a)`).
fn name_of(e: &ast::Expr) -> Option<&str> {
    match &e.kind {
        E::Ident(id) => Some(id.name.as_str()),
        E::Paren(x) => name_of(x),
        _ => None,
    }
}

/// May `body` bind the variable path `rec` starts at (`r` of `r` or `r.a`) to another value, by
/// assigning it or declaring a name that hides it? Then `for_in_record` holds the record the loop
/// started on instead of reading the path again.
pub(super) fn may_rebind(body: &ast::Block, rec: &ast::Expr) -> bool {
    let Some(name) = root(rec) else {
        return false;
    };
    declared(body).is_none_or(|inner| assigns(body, name, &inner))
}

/// The variable a path (`a`, `a.b`, `(a).b`) starts at (`None` for one that starts at `this`).
fn root(e: &ast::Expr) -> Option<&str> {
    match &e.kind {
        E::Ident(id) => Some(id.name.as_str()),
        E::Paren(x) | E::Member { object: x, .. } => root(x),
        _ => None,
    }
}
