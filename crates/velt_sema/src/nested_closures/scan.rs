//! What code refers to and binds, for [`super`]: names used as values (`typeof x` in types
//! included) and names bound by variables and parameters, at any depth.

use rustc_hash::FxHashSet;

use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E, ItemKind as I, StmtKind as S};

/// The methods of arrays, typed arrays, iterators, maps, sets and strings that call a function
/// argument and let it go, so its identity can't be seen afterwards: a nested function only
/// passed to these stays one function, called directly (#1582). By name, as the conversion runs
/// before types are known: a program's own method of one of these names that keeps its argument
/// sees one value across calls (#4367).
const DROPS: &[&str] = &[
    "every",
    "filter",
    "find",
    "findIndex",
    "findLast",
    "findLastIndex",
    "flatMap",
    "forEach",
    "map",
    "reduce",
    "reduceRight",
    "replace",
    "replaceAll",
    "some",
    "sort",
    "toSorted",
];

/// What a piece of code refers to and binds, at any depth.
#[derive(Default)]
pub(crate) struct Scan {
    /// Names used as values.
    pub refs: FxHashSet<String>,
    /// Names of `refs` read as a whole value: not only as the object of a member (`C` of
    /// `C.f`), so a class named here is read as a value (`ctor_values`).
    pub values: FxHashSet<String>,
    /// Names of the classes declared.
    pub classes: FxHashSet<String>,
    /// Names of `values` read as a function value where its identity can be seen (`return f`,
    /// `[f]`, `x = f`, `f === g`, `set.add(f)`, `new C(f)`): in JS each evaluation of a
    /// declaration is an object of its own (#1582, #4367). Not when it is only called, or passed
    /// to a method that calls it and lets it go ([`DROPS`]: `xs.map(f)`).
    pub held: FxHashSet<String>,
    /// Find `held` (only the conversion asks: [`held_in`]).
    track_held: bool,
    /// The spans of identifiers read as the object of a member.
    member_roots: FxHashSet<Span>,
    /// The spans of identifiers called or passed to a [`DROPS`] method (`f(…)`, `xs.map(f)`).
    not_held: FxHashSet<Span>,
    /// Count every read that is not the callee of a call as held (only [`body_holds`] asks).
    every_read: bool,
    /// The spans of identifiers called (`f(…)`), for `every_read`.
    callees: FxHashSet<Span>,
    /// Names bound by variables and parameters (not nested function names).
    pub binds: FxHashSet<String>,
    /// `this` appears.
    pub this: bool,
    /// A function declaration appears inside a body.
    pub nested_fn: bool,
}

impl Scan {
    pub(super) fn item_bodies(&mut self, item: &ast::Item) {
        match &item.kind {
            I::Function(f) => self.func(f),
            I::Struct(t) | I::Class(t) => {
                t.fields
                    .iter()
                    .filter_map(|f| f.default.as_ref())
                    .for_each(|e| self.expr(e));
                t.constructor.iter().for_each(|c| self.func(c));
                t.methods.iter().for_each(|m| self.func(&m.decl));
            }
            I::Extend(e) => e.methods.iter().for_each(|m| self.func(&m.decl)),
            I::Interface(i) => i
                .methods
                .iter()
                .filter_map(|m| m.body.as_ref())
                .for_each(|b| self.block(b)),
            I::Var(v) => v.init.iter().for_each(|e| self.expr(e)),
            I::Augment(a) => a.items.iter().for_each(|i| self.item_bodies(i)),
            I::Namespace(n) => n.items.iter().for_each(|i| self.item_bodies(i)),
            I::Import(_) | I::Enum(_) | I::TypeAlias(_) | I::ExternFn(_) => {}
        }
    }

    fn func(&mut self, f: &ast::FnDecl) {
        self.params(&f.sig.params);
        f.sig.ret.iter().for_each(|t| self.ty(t));
        self.block(&f.body);
    }

    /// The values a type names (`typeof x`).
    fn ty(&mut self, t: &ast::TypeExpr) {
        velt_syntax::visit::type_queries(t, &mut |path| {
            if let Some(first) = path.first() {
                self.refs.insert(first.name.clone());
            }
        });
    }

    /// The names that `params`, each a name and its pattern, bind.
    pub(super) fn bound<'a>(
        params: impl Iterator<Item = (&'a ast::Ident, &'a Option<Box<ast::Pattern>>)>,
    ) -> Scan {
        let mut s = Scan::default();
        for (name, pattern) in params {
            match pattern {
                Some(q) => s.pattern(q),
                None => {
                    s.binds.insert(name.name.clone());
                }
            }
        }
        s
    }

    /// The names of the variables that `stmts` declare themselves, not in blocks inside them.
    pub(super) fn declared<'a>(stmts: impl Iterator<Item = &'a ast::Stmt>) -> Scan {
        let mut s = Scan::default();
        for v in stmts {
            if let S::Var(v) = &v.kind {
                s.pattern(&v.pattern);
            }
        }
        s
    }

    pub(super) fn params(&mut self, ps: &[ast::Param]) {
        for p in ps {
            match &p.pattern {
                Some(q) => self.pattern(q),
                None => {
                    self.binds.insert(p.name.name.clone());
                }
            }
            p.default.iter().for_each(|e| self.expr(e));
            self.ty(&p.ty);
        }
    }

    pub(super) fn block(&mut self, b: &ast::Block) {
        b.stmts.iter().for_each(|s| self.stmt(s));
    }

    fn stmt(&mut self, s: &ast::Stmt) {
        match &s.kind {
            S::Var(v) => {
                self.pattern(&v.pattern);
                v.ty.iter().for_each(|t| self.ty(t));
                v.init.iter().for_each(|e| self.expr(e));
            }
            S::Expr(e) | S::Throw(e) | S::Return(Some(e)) => self.expr(e),
            S::If { cond, then, els } => {
                self.expr(cond);
                self.block(then);
                els.iter().for_each(|e| self.stmt(e));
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
                init.iter().for_each(|i| self.stmt(i));
                cond.iter().chain(update).for_each(|e| self.expr(e));
                self.block(body);
            }
            S::ForOf {
                pattern,
                iter,
                body,
                ..
            } => {
                self.pattern(pattern);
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
                    c.test.iter().for_each(|e| self.expr(e));
                    c.body.iter().for_each(|s| self.stmt(s));
                }
            }
            S::Try {
                body,
                catch,
                finally,
            } => {
                self.block(body);
                if let Some((p, b)) = catch {
                    p.iter().for_each(|p| self.pattern(p));
                    self.block(b);
                }
                finally.iter().for_each(|b| self.block(b));
            }
            S::Item(item) => {
                match &item.kind {
                    I::Function(_) => self.nested_fn = true,
                    I::Class(t) => {
                        self.classes.insert(t.name.name.clone());
                    }
                    _ => {}
                }
                self.item_bodies(item);
            }
            S::Return(None) | S::Break(_) | S::Continue(_) | S::Empty => {}
        }
    }

    pub(crate) fn pattern(&mut self, p: &ast::Pattern) {
        use ast::PatternKind as P;
        match &p.kind {
            P::Ident(id) => {
                self.binds.insert(id.name.clone());
            }
            P::Object { fields, rest } => {
                for (key, sub) in fields {
                    // `{ [k]: v }` reads `k`.
                    if let Some(k) = velt_syntax::computed_key_name(key) {
                        self.refs.insert(k.to_string());
                    }
                    self.pattern(sub);
                }
                rest.iter().for_each(|r| {
                    self.binds.insert(r.name.clone());
                });
            }
            P::Array { elems, rest } => {
                elems.iter().for_each(|sub| self.pattern(sub));
                rest.iter().for_each(|r| {
                    self.binds.insert(r.name.clone());
                });
            }
            P::Default { pattern, value } => {
                self.pattern(pattern);
                self.expr(value);
            }
            P::Wildcard => {}
        }
    }

    fn expr(&mut self, e: &ast::Expr) {
        match &e.kind {
            E::Jsx(el) => crate::ast_walk::jsx_tag_roots(el, &mut |id| {
                self.refs.insert(id.name.clone());
                self.values.insert(id.name.clone());
            }),
            E::Ident(id) => {
                self.refs.insert(id.name.clone());
                if self.every_read && !self.callees.contains(&e.span) {
                    self.held.insert(id.name.clone());
                }
                if !self.member_roots.contains(&e.span) {
                    self.values.insert(id.name.clone());
                    if self.track_held && !self.not_held.contains(&e.span) {
                        self.held.insert(id.name.clone());
                    }
                }
            }
            E::Member { object, .. } if matches!(object.kind, E::Ident(_)) => {
                self.member_roots.insert(object.span);
            }
            E::Call { callee, .. } if self.every_read => {
                if matches!(callee.kind, E::Ident(_)) {
                    self.callees.insert(callee.span);
                }
            }
            E::Call { callee, args, .. } if self.track_held => {
                let drops = matches!(&callee.kind, E::Member { prop, .. } if DROPS.contains(&prop.name.as_str()));
                let args = args.iter().filter(|_| drops);
                let idents = std::iter::once(&**callee).chain(args);
                let idents = idents.filter(|a| matches!(a.kind, E::Ident(_)));
                self.not_held.extend(idents.map(|a| a.span));
            }
            // `new v()` of a variable (an `any` or a class value) reads it (`ctor_any.rs`).
            E::New { class, .. } => {
                if let ast::TypeExprKind::Named { path, .. } = &class.kind {
                    if let Some(root) = path.first() {
                        self.refs.insert(root.name.clone());
                    }
                }
            }
            E::This => self.this = true,
            E::Cast { ty, .. } => self.ty(ty),
            E::Arrow {
                params, body, ret, ..
            } => {
                ret.iter().for_each(|t| self.ty(t));
                for p in params {
                    p.ty.iter().for_each(|t| self.ty(t));
                    match &p.pattern {
                        Some(q) => self.pattern(q),
                        None => {
                            self.binds.insert(p.name.name.clone());
                        }
                    }
                    p.default.iter().for_each(|e| self.expr(e));
                }
                if let ast::ArrowBody::Block(b) = body {
                    self.block(b);
                }
            }
            E::Function(d) => self.func(d),
            E::Object(props) | E::StructLit { props, .. } => {
                for p in props {
                    match p {
                        ast::ObjectProp::Shorthand(id) => {
                            self.refs.insert(id.name.clone());
                            self.values.insert(id.name.clone());
                            if self.track_held || self.every_read {
                                self.held.insert(id.name.clone());
                            }
                        }
                        ast::ObjectProp::Method(d) => self.func(d),
                        // `{ [k]: v }` reads `k`, also as an assignment target.
                        ast::ObjectProp::KeyValue(key, _) => {
                            if let Some(k) = velt_syntax::computed_key_name(key) {
                                self.refs.insert(k.to_string());
                            }
                        }
                        ast::ObjectProp::Spread(_) => {}
                    }
                }
            }
            _ => {}
        }
        crate::ast_walk::children(e, &mut |c| self.expr(c));
    }
}

pub(crate) fn scan_fn(f: &ast::FnDecl) -> Scan {
    let mut s = Scan::default();
    s.func(f);
    s
}

/// Does the function `f` use the `name` around it? [`Scan`] tells no scopes apart: what one block
/// binds another may take from outside (`{ const v = 5; } return v;`).
pub(crate) fn fn_takes(f: &ast::FnDecl, name: &str) -> bool {
    let s = scan_fn(f);
    let by_scope = || velt_syntax::scope::names_used_by(f).contains(name);
    s.refs.contains(name) && (!s.binds.contains(name) || by_scope())
}

/// [`fn_takes`] for an arrow or a function expression.
pub(crate) fn expr_takes(e: &ast::Expr, name: &str) -> bool {
    let s = scan_expr(e);
    let by_scope = || velt_syntax::scope::expr_uses(e, name);
    s.refs.contains(name) && (!s.binds.contains(name) || by_scope())
}

pub(crate) fn scan_expr(e: &ast::Expr) -> Scan {
    let mut s = Scan::default();
    s.expr(e);
    s
}

/// What `e` reads, where [`Scan::held`] are the names it reads other than to call them.
pub(super) fn reads_of(e: &ast::Expr) -> Scan {
    let mut s = Scan {
        every_read: true,
        ..Scan::default()
    };
    s.expr(e);
    s
}

/// The names `stmts` hold as function values where their identity can be seen
/// ([`Scan::held`]).
pub(super) fn held_in(stmts: &[ast::Stmt]) -> FxHashSet<String> {
    let mut s = Scan {
        track_held: true,
        ..Scan::default()
    };
    stmts.iter().for_each(|st| s.stmt(st));
    s.held
}

/// Does declaration statement `decl` read one of `names` in its body other than as the callee
/// of a call (`return inner`, `[ev, od]`, `id(r)`, `xs.push(r)`, `new Box(r)`, `[...r]`, `r.x`)?
/// A recursive group made only for identity captures nothing, so a member has no env of its
/// own: a member it reads is a new value at each read, never the one called, so a held
/// declaration reading itself or its group in any way but a call stays a declaration, one value
/// as before.
pub(super) fn body_holds(decl: &ast::Stmt, names: &[&str]) -> bool {
    let S::Item(item) = &decl.kind else {
        return false;
    };
    let I::Function(f) = &item.kind else {
        return false;
    };
    let mut s = Scan {
        every_read: true,
        ..Scan::default()
    };
    s.block(&f.body);
    names.iter().any(|n| s.held.contains(*n))
}

/// Does a parameter in `ps` have an initializer: a default, `?` (a `null` default), or a
/// default inside a destructured parameter (`{ a = 1 }`, `[x = 0]`)?
pub(super) fn param_inits(ps: &[ast::Param]) -> bool {
    fn pat(p: &ast::Pattern) -> bool {
        use ast::PatternKind as P;
        match &p.kind {
            P::Ident(_) | P::Wildcard => false,
            P::Object { fields, .. } => fields.iter().any(|(_, sub)| pat(sub)),
            P::Array { elems, .. } => elems.iter().any(pat),
            P::Default { .. } => true,
        }
    }
    ps.iter()
        .any(|p| p.default.is_some() || p.optional || p.pattern.as_deref().is_some_and(pat))
}

pub(crate) fn scan_stmt(st: &ast::Stmt) -> Scan {
    let mut s = Scan::default();
    s.stmt(st);
    s
}

/// Does the function body `b` return a value (`return e;` outside nested functions)?
pub(super) fn returns_value(b: &ast::Block) -> bool {
    b.stmts.iter().any(stmt_returns_value)
}

fn stmt_returns_value(s: &ast::Stmt) -> bool {
    match &s.kind {
        S::Return(Some(_)) => true,
        S::If { then, els, .. } => {
            returns_value(then) || els.as_deref().is_some_and(stmt_returns_value)
        }
        S::While { body, .. } | S::DoWhile { body, .. } | S::For { body, .. } => {
            returns_value(body)
        }
        S::ForOf { body, .. } => returns_value(body),
        S::Block(b) | S::Unsafe(b) => returns_value(b),
        S::Labeled { body, .. } => stmt_returns_value(body),
        S::Switch { cases, .. } => cases.iter().any(|c| c.body.iter().any(stmt_returns_value)),
        S::Try {
            body,
            catch,
            finally,
        } => {
            returns_value(body)
                || catch.as_ref().is_some_and(|(_, c)| returns_value(c))
                || finally.as_deref().is_some_and(returns_value)
        }
        _ => false,
    }
}
