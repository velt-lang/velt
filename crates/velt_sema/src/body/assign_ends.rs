//! Where a function's own code last assigns each variable (`Frame::assign_ends`). A closure
//! created after that point sees the narrowing its variables have where it is created, as in
//! TypeScript; one created earlier may run after a later assignment, so it does not
//! (`FnCx::lookup_local`). An assignment inside a loop counts at the end of the outermost loop
//! around it: the next iteration runs it after a closure created further down the body.
//! Closures' own assignments are not counted: such variables are never narrowed in closures
//! (`closure_assigned`).

use rustc_hash::FxHashMap;

use velt_syntax::ast;

/// What the function's own code assigns a variable.
#[derive(Clone)]
pub(crate) struct Assigns {
    /// The source offset after which it no longer assigns it.
    pub end: u32,
    /// What every value assigned is an element of, by name (`s` when all are `c = s[k]`,
    /// `expr/str_index.rs`); `None` when one is anything else, or where the function declares
    /// that name after the variable, so that an assignment may mean another `s`.
    pub indexed: Option<String>,
    /// Every assignment.
    each: Vec<Assigned>,
}

/// One assignment of a variable.
#[derive(Clone)]
struct Assigned {
    /// Where it ends.
    end: u32,
    /// Where the loops around it start, the outermost first.
    loops: Vec<u32>,
    /// What the value is an element of (as [`Assigns::indexed`]).
    path: Option<String>,
}

impl Assigns {
    /// The source offset where the first assignment of anything but an element of `path` ends, for
    /// the variable declared at `at`: before it the variable holds what it was declared with, or
    /// such an element. In a loop that the declaration is not in, that is where the outermost of
    /// them starts, as its next round runs after the assignment. An assignment to another variable
    /// of the name further down counts too.
    pub fn first_other(&self, at: u32, path: Option<&str>) -> u32 {
        let others = (self.each.iter())
            .filter(|a| a.end > at && (a.path.is_none() || a.path.as_deref() != path));
        let ends = others.map(|a| *a.loops.iter().find(|lo| **lo > at).unwrap_or(&a.end));
        ends.min().unwrap_or(u32::MAX)
    }
}

/// The assignments of each variable, by name.
pub(crate) fn assignment_ends<'a>(
    stmts: &'a [ast::Stmt],
    exprs: impl IntoIterator<Item = &'a ast::Expr>,
) -> FxHashMap<String, Assigns> {
    let mut w = Walk {
        out: FxHashMap::default(),
        loop_hi: None,
        loops: vec![],
        value: None,
        declared: vec![],
        ends: 0,
    };
    exprs.into_iter().for_each(|e| w.expr(e));
    stmts.iter().for_each(|s| w.stmt(s));
    for (name, a) in &mut w.out {
        let at = |n: &str| -> Vec<u32> {
            let named = w.declared.iter().filter(|(d, _)| *d == n);
            named.map(|(_, at)| *at).collect()
        };
        // One declared after the variable may be another `s`.
        let first = at(name).into_iter().min().unwrap_or(0);
        let unclear = |path: &Option<String>| {
            let root = path.as_ref().and_then(|p| p.split('.').next());
            root.is_some_and(|root| at(root).into_iter().any(|at| at > first))
        };
        if unclear(&a.indexed) {
            a.indexed = None;
        }
        for one in &mut a.each {
            if unclear(&one.path) {
                one.path = None;
            }
        }
    }
    w.out
}

struct Walk<'a> {
    out: FxHashMap<String, Assigns>,
    /// The end of the outermost loop being walked.
    loop_hi: Option<u32>,
    /// Where the loops being walked start, the outermost first: a `for`'s after its declarations.
    loops: Vec<u32>,
    /// What the value being assigned is an element of ([`Assigns::indexed`]).
    value: Option<String>,
    /// The names declared, and where.
    declared: Vec<(&'a str, u32)>,
    /// Where the assignment being walked ends.
    ends: u32,
}

impl<'a> Walk<'a> {
    fn stmt(&mut self, s: &'a ast::Stmt) {
        use ast::StmtKind as S;
        match &s.kind {
            S::Var(v) => {
                self.pattern(&v.pattern);
                v.init.iter().for_each(|e| self.expr(e));
            }
            S::Expr(e) | S::Throw(e) | S::Return(Some(e)) => self.expr(e),
            S::If { cond, then, els } => {
                self.expr(cond);
                self.block(then);
                els.iter().for_each(|e| self.stmt(e));
            }
            S::While { cond, body } | S::DoWhile { body, cond } => {
                self.in_loop(s, s.span.lo, |w| {
                    w.expr(cond);
                    w.block(body);
                })
            }
            S::For {
                init,
                cond,
                update,
                body,
            } => {
                init.iter().for_each(|i| self.stmt(i));
                let lo = init.as_ref().map_or(s.span.lo, |i| i.span.hi);
                self.in_loop(s, lo, |w| {
                    cond.iter().chain(update).for_each(|e| w.expr(e));
                    w.block(body);
                });
            }
            S::ForOf {
                pattern,
                iter,
                body,
                ..
            } => {
                self.expr(iter);
                self.in_loop(s, s.span.lo, |w| {
                    w.pattern(pattern);
                    w.block(body);
                });
            }
            S::Block(b) | S::Unsafe(b) => self.block(b),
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
            S::Labeled { body, .. } => self.stmt(body),
            S::Try {
                body,
                catch,
                finally,
            } => {
                self.block(body);
                if let Some((pattern, b)) = catch {
                    pattern.iter().for_each(|p| self.pattern(p));
                    self.block(b);
                }
                finally.iter().for_each(|b| self.block(b));
            }
            S::Item(i) => {
                let name = match &i.kind {
                    ast::ItemKind::Function(f) => &f.sig.name.name,
                    ast::ItemKind::Class(t) | ast::ItemKind::Struct(t) => &t.name.name,
                    ast::ItemKind::Enum(e) => &e.name.name,
                    _ => return,
                };
                self.declared.push((name, s.span.lo));
            }
            S::Return(None) | S::Break(_) | S::Continue(_) | S::Empty => {}
        }
    }

    /// `f` in the loop `s`, whose rounds start at `lo`.
    fn in_loop(&mut self, s: &'a ast::Stmt, lo: u32, f: impl FnOnce(&mut Self)) {
        let outer = self.loop_hi;
        self.loop_hi = Some(outer.unwrap_or(s.span.hi));
        self.loops.push(lo);
        f(self);
        self.loops.pop();
        self.loop_hi = outer;
    }

    fn block(&mut self, b: &'a ast::Block) {
        b.stmts.iter().for_each(|s| self.stmt(s));
    }

    fn pattern(&mut self, p: &'a ast::Pattern) {
        use ast::PatternKind as P;
        match &p.kind {
            P::Ident(id) => self.declared.push((&id.name, p.span.lo)),
            P::Wildcard => {}
            P::Object { fields, .. } => fields.iter().for_each(|(_, p)| self.pattern(p)),
            P::Array { elems, .. } => elems.iter().for_each(|p| self.pattern(p)),
            P::Default { pattern, value } => {
                self.pattern(pattern);
                self.expr(value);
            }
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        use ast::{BinaryOp as B, ExprKind as E};
        match &e.kind {
            // A closure's own assignments are `closure_assigned`'s.
            E::Arrow { .. } | E::Function(_) => return,
            E::Object(props) => {
                for p in props {
                    if let ast::ObjectProp::KeyValue(_, x) | ast::ObjectProp::Spread(x) = p {
                        self.expr(x);
                    }
                }
                return;
            }
            E::Assign { op, target, value }
                if matches!(target.kind, E::Ident(_))
                    && matches!(op, None | Some(B::And | B::Or | B::Nullish)) =>
            {
                self.value = super::expr::str_index::indexed_path(value);
                self.ends = e.span.hi;
                self.target(target, e.span.lo);
                self.value = None;
            }
            E::Assign { target, .. } | E::Update { target, .. } => {
                self.ends = e.span.hi;
                self.target(target, e.span.lo)
            }
            _ => {}
        }
        crate::ast_walk::children(e, &mut |c| self.expr(c));
    }

    /// The variables an assignment target names (also in a destructuring target).
    fn target(&mut self, t: &ast::Expr, at: u32) {
        use ast::ExprKind as E;
        match &t.kind {
            E::Ident(id) => self.assigned(&id.name, at),
            E::Paren(x) => self.target(x, at),
            E::Array(items) => items.iter().for_each(|x| self.target(x, at)),
            E::Spread(x) => self.target(x, at),
            E::Assign { target, .. } => self.target(target, at),
            E::Object(props) => {
                for p in props {
                    match p {
                        ast::ObjectProp::KeyValue(_, x) | ast::ObjectProp::Spread(x) => {
                            self.target(x, at)
                        }
                        ast::ObjectProp::Shorthand(id) => self.assigned(&id.name, at),
                        ast::ObjectProp::Method(_) => {}
                    }
                }
            }
            _ => {}
        }
    }

    fn assigned(&mut self, name: &str, at: u32) {
        let end = self.loop_hi.unwrap_or(at);
        let indexed = self.value.clone();
        let a = (self.out.entry(name.to_string())).or_insert_with(|| Assigns {
            end,
            indexed: indexed.clone(),
            each: vec![],
        });
        a.end = a.end.max(end);
        a.each.push(Assigned {
            end: self.ends,
            loops: self.loops.clone(),
            path: indexed.clone(),
        });
        if a.indexed != indexed {
            a.indexed = None;
        }
    }
}

impl super::FnCx<'_, '_> {
    /// Does a closure assign local `l` of enclosing frame `outer[j]` (or the variable it
    /// captures)?
    pub(super) fn assigned_by_closure_in(&self, j: usize, l: crate::hir::LocalId) -> bool {
        let mut l = l;
        for f in self.outer[..=j].iter().rev() {
            match f.captures.iter().find(|c| c.inner == l) {
                Some(c) => l = c.outer,
                None => {
                    let name = &f.locals[l.0 as usize].name;
                    return f.closure_assigned.contains_key(name);
                }
            }
        }
        false
    }

    /// Does the function declaring local `l` of enclosing frame `outer[j]` (or the variable it
    /// captures) assign it after source offset `at` (`Frame::assign_ends`)? A closure created
    /// at `at` may run after that assignment, so the narrowing where it is created may not
    /// hold when it runs (TS keeps it only when nothing assigns the variable later).
    pub(super) fn assigned_after(&self, j: usize, l: crate::hir::LocalId, at: u32) -> bool {
        let mut l = l;
        for f in self.outer[..=j].iter().rev() {
            match f.captures.iter().find(|c| c.inner == l) {
                Some(c) => l = c.outer,
                None => {
                    let name = &f.locals[l.0 as usize].name;
                    return f.assign_ends.get(name).is_some_and(|a| a.end > at);
                }
            }
        }
        false
    }
}
