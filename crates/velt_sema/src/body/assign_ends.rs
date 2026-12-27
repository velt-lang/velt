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
    /// Is every variable of the name declared with a literal text other than `""`?
    text_init: bool,
}

/// One assignment of a variable.
#[derive(Clone)]
struct Assigned {
    /// Where it ends.
    end: u32,
    /// Where the loops around it start, the outermost first.
    loops: Vec<u32>,
    /// Where what runs only after it ends: the block it is in, or the side of a `&&` or a choice.
    region: u32,
    /// What the value is an element of (as [`Assigns::indexed`]).
    path: Option<String>,
    /// The value is a literal text other than `""`.
    text: bool,
}

impl Assigns {
    /// The source offset where the first assignment of anything but an element of `path` ends, for
    /// the variable declared at `at`: before it the variable holds what it was declared with, or
    /// such an element. In a loop that the declaration is not in, that is where the outermost of
    /// them starts, as its next round runs after the assignment. An assignment to another variable
    /// of the name further down counts too.
    pub fn first_other(&self, at: u32, path: Option<&str>) -> u32 {
        self.first(at, |a| {
            !a.text && (a.path.is_none() || a.path.as_deref() != path)
        })
    }

    /// Does the variable only ever hold an element of `path` or a text that isn't `""`?
    pub fn only_texts_and(&self, path: &str) -> bool {
        self.text_init && self.first_other(0, Some(path)) == u32::MAX
    }

    /// The same of the first assignment of any value.
    pub fn first_any(&self, at: u32) -> u32 {
        self.first(at, |_| true)
    }

    /// Where the code ends that runs only after the assignment that ends at `end`.
    pub fn region(&self, end: u32) -> Option<u32> {
        (self.each.iter().find(|a| a.end == end)).map(|a| a.region)
    }

    fn first(&self, at: u32, which: impl Fn(&Assigned) -> bool) -> u32 {
        let others = self.each.iter().filter(|a| a.end > at && which(a));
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
        region: u32::MAX,
        truth: None,
        texts: vec![],
        value: None,
        text: false,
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
        a.text_init = at(name).len() == w.texts.iter().filter(|n| *n == name).count();
    }
    w.out
}

fn is_text(e: &ast::Expr) -> bool {
    matches!(&e.kind, ast::ExprKind::Lit(ast::Lit::Str(s)) if !s.is_empty())
}

/// Has `body` a `continue`, also one of a loop in it?
fn continues(body: &ast::Block) -> bool {
    struct Found(bool);
    impl velt_syntax::visit::Visit<'_> for Found {
        fn stmt(&mut self, s: &ast::Stmt) {
            self.0 |= matches!(s.kind, ast::StmtKind::Continue(_));
        }
    }
    let mut found = Found(false);
    velt_syntax::visit::walk_block(body, &mut found);
    found.0
}

struct Walk<'a> {
    out: FxHashMap<String, Assigns>,
    /// The end of the outermost loop being walked.
    loop_hi: Option<u32>,
    /// Where the loops being walked start, the outermost first: a `for`'s after its declarations.
    loops: Vec<u32>,
    /// Where the block being walked ends ([`Assigned::region`]).
    region: u32,
    /// Where the code ends that runs only when the expression being walked is true.
    truth: Option<u32>,
    /// The names declared with a literal text other than `""`, once for each time.
    texts: Vec<&'a str>,
    /// What the value being assigned is an element of ([`Assigns::indexed`]).
    value: Option<String>,
    /// Is that value a literal text other than `""`?
    text: bool,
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
                if let (ast::PatternKind::Ident(id), Some(init)) = (&v.pattern.kind, &v.init) {
                    if is_text(init) {
                        self.texts.push(&id.name);
                    }
                }
                v.init.iter().for_each(|e| self.expr(e));
            }
            S::Expr(e) | S::Throw(e) | S::Return(Some(e)) => self.expr(e),
            S::If { cond, then, els } => {
                self.condition(cond, then.span.hi);
                self.block(then);
                els.iter().for_each(|e| self.stmt(e));
            }
            S::While { cond, body } => self.in_loop(s, s.span.lo, |w| {
                // Before each round, and before what is behind the loop.
                w.condition(cond, body.span.hi);
                w.block(body);
            }),
            S::DoWhile { body, cond } => self.in_loop(s, s.span.lo, |w| {
                w.expr(cond);
                // The condition runs after the body, but for a `continue`.
                let hi = match continues(body) {
                    true => body.span.hi,
                    false => s.span.hi,
                };
                w.within(hi, |w| body.stmts.iter().for_each(|s| w.stmt(s)));
            }),
            S::For {
                init,
                cond,
                update,
                body,
            } => {
                init.iter().for_each(|i| self.stmt(i));
                let lo = init.as_ref().map_or(s.span.lo, |i| i.span.hi);
                self.in_loop(s, lo, |w| {
                    cond.iter().for_each(|e| w.condition(e, body.span.hi));
                    // It runs after the body, which is written behind it.
                    (update.iter()).for_each(|e| w.within(e.span.hi, |w| w.expr(e)));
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
                    (c.test.iter()).for_each(|e| self.within(e.span.hi, |w| w.expr(e)));
                    self.within(c.span.hi, |w| c.body.iter().for_each(|s| w.stmt(s)));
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
        velt_common::work_counts::add(velt_common::work_counts::Work::SourceBlocks, 1);
        self.within(b.span.hi, |w| b.stmts.iter().for_each(|s| w.stmt(s)));
    }

    /// `cond`, a condition whose true side ends at `hi`.
    fn condition(&mut self, cond: &'a ast::Expr, hi: u32) {
        self.truth = Some(hi);
        self.expr(cond);
    }

    /// `f` where what runs only after an assignment ends at `hi`.
    fn within(&mut self, hi: u32, f: impl FnOnce(&mut Self)) {
        let outer = std::mem::replace(&mut self.region, hi);
        f(self);
        self.region = outer;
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
        let truth = self.truth.take();
        match &e.kind {
            E::Paren(x) => {
                self.truth = truth;
                return self.expr(x);
            }
            // `a && (c = s[i]) !== undefined`: also in what runs only when all of it is true.
            E::Binary {
                op: B::And,
                lhs,
                rhs,
            } => {
                let hi = truth.unwrap_or(rhs.span.hi);
                self.condition(lhs, hi);
                self.truth = Some(hi);
                return self.within(hi, |w| w.expr(rhs));
            }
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
                self.text = op.is_none() && is_text(value);
                self.ends = e.span.hi;
                self.target(target, e.span.lo);
                (self.value, self.text) = (None, false);
            }
            E::Assign { target, .. } | E::Update { target, .. } => {
                self.ends = e.span.hi;
                self.target(target, e.span.lo)
            }
            _ => {}
        }
        match &e.kind {
            // What is behind one of these may not run.
            E::Cond { cond, then, els } => {
                self.condition(cond, then.span.hi);
                self.within(then.span.hi, |w| w.expr(then));
                self.within(els.span.hi, |w| w.expr(els));
            }
            E::Binary {
                op: B::Or | B::Nullish,
                lhs,
                rhs,
            } => {
                self.expr(lhs);
                self.within(rhs.span.hi, |w| w.expr(rhs));
            }
            E::Assign {
                op: Some(B::And | B::Or | B::Nullish),
                target,
                value,
            } => {
                self.expr(target);
                self.within(value.span.hi, |w| w.expr(value));
            }
            _ => crate::ast_walk::children(e, &mut |c| self.expr(c)),
        }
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
            text_init: false,
        });
        a.end = a.end.max(end);
        a.each.push(Assigned {
            end: self.ends,
            loops: self.loops.clone(),
            region: self.region,
            path: indexed.clone(),
            text: self.text,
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
