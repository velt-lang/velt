//! Variables that closures written before them use (#1142, https://veltlang.com/docs/reference/functions/ "A
//! closure using the constant it initializes"): `const effectFn = () => { … runJob(); }; const
//! runJob = () => { … };`, `queueMicrotask(() => stop()); … const stop = () => { … };`, and the
//! same with `let`.
//!
//! JavaScript's `const` and `let` are in scope in their whole block; a closure created before
//! the declaration reads the variable when it runs, which is fine once the declaration ran (the
//! temporal dead zone is checked at run time). Such a variable is a late `const` (`late_consts`)
//! whose initializer is "running" from the first statement of its block with a closure using
//! it to its own declaration: it is declared (with its annotated type, or the type a trial
//! check of the statements in between and its initializer gives, once per declaration) and left
//! unassigned at that first statement, and assigned at its declaration. Closures created in
//! between capture the variable (a shared cell). When something in between may run such a
//! closure (it reaches one: `call(f)`, `queueMicrotask(() => stop())`), a ready flag is captured
//! too and a read before the assignment throws JavaScript's `ReferenceError`, as for a closure
//! in the constant's own initializer; when nothing in between reaches one (only values are
//! created, or calls name none of them: `console.log("start")`), no closure can run before the
//! assignment, and there is no flag.
//!
//! A use counts when it is in a closure (an arrow, a function expression, an object-literal
//! method) of the statement and no scope between the use and the block binds the name. A
//! destructuring declaration or a `let` without an initializer used so is an error (not
//! supported yet).

use rustc_hash::FxHashMap;

use velt_common::{Diagnostic, Span};
use velt_syntax::ast::{self, ExprKind as E, ItemKind as I, StmtKind as S};

use super::{FnCx, LocalKind, Want};
use crate::hir::TyId;

/// A variable of a block used by a closure written before its declaration.
pub(super) struct Forward {
    /// The first statement with such a closure.
    pub first: usize,
    /// The declaration's statement.
    pub decl: usize,
    /// The name as declared.
    pub name: String,
    /// The binding's span.
    pub at: Span,
    /// May code run between `first` and the assignment (a ready flag is needed)?
    flag: bool,
}

/// How a block declares a name.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// `const x = e` / `let x = e`.
    Simple,
    /// A name a destructuring pattern binds, or `let x;`.
    Other,
}

/// The variables of block `stmts` that a closure in a statement before their declaration uses
/// (module docs). One walk of the statements, which also puts in `early` each name read outside
/// any closure before its declaration in the block (the name and the read's span: JavaScript
/// throws a `ReferenceError` there, TypeScript reports TS2448; #2333).
pub(super) fn find(stmts: &[ast::Stmt], early: &mut Vec<(String, Span)>) -> Vec<Forward> {
    let mut later: FxHashMap<&str, (usize, Kind, Span)> = FxHashMap::default();
    for (i, s) in stmts.iter().enumerate() {
        let S::Var(v) = &s.kind else { continue };
        if v.pattern.id == ast::NodeId(u32::MAX) {
            continue; // a nested function's closure constant (`nested_closures` hoists it)
        }
        match (&v.pattern.kind, &v.init) {
            (ast::PatternKind::Ident(n), Some(_)) => {
                later.insert(n.name.as_str(), (i, Kind::Simple, n.span));
            }
            _ => {
                let mut names = vec![];
                pattern_names(&v.pattern, &mut names);
                for n in names {
                    later.insert(n.name.as_str(), (i, Kind::Other, n.span));
                }
            }
        }
    }
    let Some(last) = later.values().map(|d| d.0).max() else {
        return vec![];
    };
    let mut w = Walker {
        later: &later,
        cur: 0,
        shadow: FxHashMap::default(),
        closure: 0,
        hits: FxHashMap::default(),
        early: vec![],
    };
    for (j, s) in stmts[..=last].iter().enumerate() {
        w.cur = j;
        w.root(s);
    }
    early.extend(w.early.iter().map(|&(n, at)| (n.to_string(), at)));
    let mut runs = None;
    let mut out: Vec<Forward> = w
        .hits
        .into_iter()
        .map(|(name, first)| {
            let (decl, kind, at) = later[name];
            let flag = kind == Kind::Other || {
                let runs = runs.get_or_insert_with(|| first_runs(stmts, last));
                runs.get(name).is_some_and(|&m| m <= decl)
            };
            Forward {
                first,
                decl,
                name: name.to_string(),
                at,
                flag,
            }
        })
        .collect();
    // A later declaration first: its trial checks the earlier ones it may use (`a` before `b`
    // in `const f = () => a() + b(); const b = () => a() + 1; const a = () => 1;`).
    out.sort_by_key(|f| (f.first, std::cmp::Reverse(f.decl), f.at.lo));
    out
}

/// For each name of the block up to statement `upto`, the first statement up to which code may
/// run a closure reaching it: a name's constant declared at `decl` needs its ready flag when
/// that statement is at most `decl`.
///
/// A closure reaches a reader when it names it, or a variable whose value reaches one, at any
/// depth, wherever it is declared (`const a = () => b(); const b = () => k;`). Such a closure,
/// or a variable holding one, can be followed only while it is bound to a variable (`const h =
/// () => f();`, an object literal or array of them): any other statement of the block that
/// names one (a call, `call(f)`, `queueMicrotask(() => stop())`, an assignment `h = () =>
/// f()`, a `push`, a field or map store, a nested block) may run it then or keep it where later
/// code runs it. A statement naming none of them (`console.log("start")`) cannot run one. A
/// nested function that uses one is such a variable too: it is a closure constant placed
/// before the first statement calling it (`nested_closures`), and the nested functions that
/// stay functions capture nothing.
///
/// Code up to `decl` may run a closure reaching `x` when a chain of bindings from `x` (`const
/// y = () => x()`, then `const z = [y]`, …) to a statement that may run one has all its
/// statements at or before `decl`: the answer for `x` is the least, over such chains, of their
/// latest statement. One pass over the block's names and bindings (Dijkstra's order, with a
/// chain's cost its latest statement) answers it for every name at once, so a chain of `n`
/// forward closures costs about `n log n`, not `n²` (#4464).
fn first_runs(stmts: &[ast::Stmt], upto: usize) -> FxHashMap<String, usize> {
    use crate::nested_closures::scan::scan_stmt;
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    // `binds[y]`: the names `x` that statement `i` binding `y` names, with `i`.
    let mut binds: FxHashMap<String, Vec<(String, usize)>> = FxHashMap::default();
    let mut best: FxHashMap<String, usize> = FxHashMap::default();
    let mut heap = BinaryHeap::new();
    for (i, s) in stmts[..=upto].iter().enumerate() {
        let bound = match &s.kind {
            S::Var(v) if v.init.as_ref().is_none_or(inert) => match &v.pattern.kind {
                ast::PatternKind::Ident(n) => Some(n.name.as_str()),
                _ => None,
            },
            _ => None,
        };
        for x in scan_stmt(s).refs {
            match bound {
                Some(y) => binds.entry(y.to_string()).or_default().push((x, i)),
                // The first statement that may run what `x` holds: statements come in order.
                None => {
                    if !best.contains_key(&x) {
                        best.insert(x.clone(), i);
                        heap.push(Reverse((i, x)));
                    }
                }
            }
        }
    }
    while let Some(Reverse((m, y))) = heap.pop() {
        if best.get(&y).is_some_and(|&b| b < m) {
            continue; // a stale entry
        }
        let Some(from) = binds.remove(&y) else {
            continue;
        };
        for (x, i) in from {
            let c = m.max(i);
            if best.get(&x).is_none_or(|&b| c < b) {
                best.insert(x.clone(), c);
                heap.push(Reverse((c, x)));
            }
        }
    }
    best
}

/// Does evaluating `e` only create a value (no call, no getter, no iteration)?
pub(super) fn inert(e: &ast::Expr) -> bool {
    match &e.kind {
        E::Arrow { .. } | E::Function(_) | E::Lit(_) | E::Ident(_) => true,
        E::Paren(x) | E::Cast { expr: x, .. } | E::NonNull(x) => inert(x),
        E::Array(xs) => xs
            .iter()
            .all(|x| !matches!(x.kind, E::Spread(_)) && inert(x)),
        // Literals are; a negated one is not (`E::Unary`).
        E::NumArray(n) => n.elems.iter().all(|x| !x.negative()),
        E::Object(props) | E::StructLit { props, .. } => props.iter().all(|p| match p {
            ast::ObjectProp::KeyValue(k, v) => {
                let computed = k.name.starts_with('[');
                (!computed || velt_syntax::computed_key_name(k).is_some()) && inert(v)
            }
            ast::ObjectProp::Shorthand(_) | ast::ObjectProp::Method(_) => true,
            ast::ObjectProp::Spread(_) => false,
        }),
        _ => false,
    }
}

/// The names pattern `p` binds.
pub(crate) fn pattern_names<'a>(p: &'a ast::Pattern, out: &mut Vec<&'a ast::Ident>) {
    use ast::PatternKind as P;
    match &p.kind {
        P::Ident(id) => out.push(id),
        P::Object { fields, rest } => {
            fields.iter().for_each(|(_, q)| pattern_names(q, out));
            out.extend(rest.iter());
        }
        P::Array { elems, rest } => {
            elems.iter().for_each(|q| pattern_names(q, out));
            out.extend(rest.iter());
        }
        P::Default { pattern, .. } => pattern_names(pattern, out),
        P::Wildcard => {}
    }
}

/// The names the statements of a block declare (variables, nested functions and classes).
pub(super) fn block_names(stmts: &[ast::Stmt]) -> Vec<&ast::Ident> {
    let mut out = vec![];
    for s in stmts {
        match &s.kind {
            S::Var(v) => pattern_names(&v.pattern, &mut out),
            S::Item(item) => match &item.kind {
                I::Function(f) => out.push(&f.sig.name),
                I::Class(t) | I::Struct(t) => out.push(&t.name),
                _ => {}
            },
            _ => {}
        }
    }
    out
}

/// The walk of [`find`]: the names in scope inside the statement (`shadow`, counted), the depth
/// of closures, and the first statement using each later name from a closure.
struct Walker<'a> {
    later: &'a FxHashMap<&'a str, (usize, Kind, Span)>,
    cur: usize,
    shadow: FxHashMap<String, u32>,
    closure: u32,
    hits: FxHashMap<&'a str, usize>,
    /// Names read outside any closure before their declaration, with the read's span.
    early: Vec<(&'a str, Span)>,
}

impl<'a> Walker<'a> {
    fn bind(&mut self, names: &[&ast::Ident]) {
        for n in names {
            *self.shadow.entry(n.name.clone()).or_default() += 1;
        }
    }

    fn unbind(&mut self, names: &[&ast::Ident]) {
        for n in names {
            if let Some(c) = self.shadow.get_mut(&n.name) {
                *c -= 1;
            }
        }
    }

    fn name(&mut self, id: &ast::Ident) {
        let name = id.name.as_str();
        if self.shadow.get(name).is_some_and(|c| *c > 0) {
            return;
        }
        let Some((key, (decl, _, _))) = self.later.get_key_value(name) else {
            return;
        };
        // A read in the declaration's own initializer runs before it too (`let n = n(x)`); a
        // closure there runs later.
        if *decl < self.cur || (*decl == self.cur && self.closure > 0) {
            return;
        }
        match self.closure {
            0 => self.early.push((key, id.span)),
            _ => {
                self.hits.entry(key).or_insert(self.cur);
            }
        }
    }

    /// A statement of the block itself: its own declarations are the block's.
    fn root(&mut self, s: &ast::Stmt) {
        match &s.kind {
            S::Var(v) => self.var(v),
            // A class's methods cannot use the enclosing function's variables; a nested
            // function is `nested_closures`'.
            S::Item(_) => {}
            _ => self.stmt(s),
        }
    }

    fn var(&mut self, v: &ast::VarDecl) {
        self.pattern_defaults(&v.pattern);
        if let Some(e) = &v.init {
            self.expr(e);
        }
    }

    fn block(&mut self, stmts: &[ast::Stmt]) {
        velt_common::work_counts::add(velt_common::work_counts::Work::SourceBlocks, 1);
        let names = block_names(stmts);
        self.bind(&names);
        for s in stmts {
            self.stmt(s);
        }
        self.unbind(&names);
    }

    fn stmt(&mut self, s: &ast::Stmt) {
        match &s.kind {
            S::Var(v) => self.var(v),
            S::Expr(e) | S::Throw(e) | S::Return(Some(e)) => self.expr(e),
            S::If { cond, then, els } => {
                self.expr(cond);
                self.block(&then.stmts);
                if let Some(e) = els {
                    self.stmt(e);
                }
            }
            S::While { cond, body } | S::DoWhile { body, cond } => {
                self.expr(cond);
                self.block(&body.stmts);
            }
            S::For {
                init,
                cond,
                update,
                body,
            } => {
                let mut names = vec![];
                if let Some(S::Var(v)) = init.as_ref().map(|i| &i.kind) {
                    pattern_names(&v.pattern, &mut names);
                }
                self.bind(&names);
                if let Some(i) = init {
                    self.stmt(i);
                }
                cond.iter().chain(update).for_each(|e| self.expr(e));
                self.block(&body.stmts);
                self.unbind(&names);
            }
            S::ForOf {
                pattern,
                iter,
                body,
                ..
            } => {
                self.expr(iter);
                let mut names = vec![];
                pattern_names(pattern, &mut names);
                self.bind(&names);
                self.pattern_defaults(pattern);
                self.block(&body.stmts);
                self.unbind(&names);
            }
            S::Block(b) | S::Unsafe(b) => self.block(&b.stmts),
            S::Labeled { body, .. } => self.stmt(body),
            S::Switch {
                discriminant,
                cases,
            } => {
                self.expr(discriminant);
                let all: Vec<&ast::Stmt> = cases.iter().flat_map(|c| &c.body).collect();
                let mut names = vec![];
                for s in &all {
                    names.extend(block_names(std::slice::from_ref(*s)));
                }
                self.bind(&names);
                for c in cases {
                    c.test.iter().for_each(|e| self.expr(e));
                    c.body.iter().for_each(|s| self.stmt(s));
                }
                self.unbind(&names);
            }
            S::Try {
                body,
                catch,
                finally,
            } => {
                self.block(&body.stmts);
                if let Some((p, b)) = catch {
                    let mut names = vec![];
                    if let Some(p) = p {
                        pattern_names(p, &mut names);
                    }
                    self.bind(&names);
                    self.block(&b.stmts);
                    self.unbind(&names);
                }
                if let Some(b) = finally {
                    self.block(&b.stmts);
                }
            }
            S::Item(_) | S::Return(None) | S::Break(_) | S::Continue(_) | S::Empty => {}
        }
    }

    /// The defaults of pattern `p`, in the order JavaScript evaluates them: a default sees the
    /// names the pattern bound before it (`[a, b = a]`), not the ones after it (`[x = y, y]`
    /// reads `y` before its declaration, TS2448).
    fn pattern_defaults(&mut self, p: &ast::Pattern) {
        let mut bound = vec![];
        self.defaults_in_order(p, &mut bound);
        self.unbind(&bound);
    }

    fn defaults_in_order<'p>(&mut self, p: &'p ast::Pattern, bound: &mut Vec<&'p ast::Ident>) {
        use ast::PatternKind as P;
        match &p.kind {
            P::Object { fields, .. } => {
                for (_, q) in fields {
                    self.defaults_in_order(q, bound);
                }
            }
            P::Array { elems, .. } => {
                for q in elems {
                    self.defaults_in_order(q, bound);
                }
            }
            // The default runs before its element is destructured.
            P::Default { pattern, value } => {
                self.expr(value);
                self.defaults_in_order(pattern, bound);
            }
            P::Ident(n) => {
                self.bind(&[n]);
                bound.push(n);
            }
            P::Wildcard => {}
        }
    }

    fn func(&mut self, d: &ast::FnDecl) {
        let mut names: Vec<&ast::Ident> = vec![];
        if !d.sig.name.name.is_empty() {
            names.push(&d.sig.name);
        }
        for p in &d.sig.params {
            match &p.pattern {
                Some(q) => pattern_names(q, &mut names),
                None => names.push(&p.name),
            }
        }
        self.closure += 1;
        self.bind(&names);
        for p in &d.sig.params {
            if let Some(q) = &p.pattern {
                self.pattern_defaults(q);
            }
            if let Some(e) = &p.default {
                self.expr(e);
            }
        }
        self.block(&d.body.stmts);
        self.unbind(&names);
        self.closure -= 1;
    }

    fn expr(&mut self, e: &ast::Expr) {
        match &e.kind {
            E::Ident(id) => self.name(id),
            E::Jsx(el) => {
                let mut roots = vec![];
                crate::ast_walk::jsx_tag_roots(el, &mut |id| roots.push(id));
                for id in roots {
                    self.name(id);
                }
                crate::ast_walk::children(e, &mut |c| self.expr(c));
            }
            E::Arrow { params, body, .. } => {
                let mut names: Vec<&ast::Ident> = vec![];
                for p in params {
                    match &p.pattern {
                        Some(q) => pattern_names(q, &mut names),
                        None => names.push(&p.name),
                    }
                }
                self.closure += 1;
                self.bind(&names);
                for p in params {
                    if let Some(q) = &p.pattern {
                        self.pattern_defaults(q);
                    }
                    if let Some(d) = &p.default {
                        self.expr(d);
                    }
                }
                match body {
                    ast::ArrowBody::Block(b) => self.block(&b.stmts),
                    ast::ArrowBody::Expr(x) => self.expr(x),
                }
                self.unbind(&names);
                self.closure -= 1;
            }
            // `for (const k in o)` loops over the built-in `Object.keys(o)`, whose callee the
            // parser writes with an empty span: it names no variable of the block, even one
            // called `Object` declared later (`object_keys.rs`).
            E::Call { callee, args, .. } if velt_syntax::is_for_in_keys(callee) => {
                for a in args {
                    self.expr(a);
                }
            }
            E::Function(d) => self.func(d),
            E::Object(props) | E::StructLit { props, .. } => {
                for p in props {
                    match p {
                        ast::ObjectProp::Shorthand(id) => self.name(id),
                        ast::ObjectProp::Method(d) => self.func(d),
                        ast::ObjectProp::KeyValue(_, v) | ast::ObjectProp::Spread(v) => {
                            self.expr(v)
                        }
                    }
                }
            }
            _ => crate::ast_walk::children(e, &mut |c| self.expr(c)),
        }
    }
}

impl FnCx<'_, '_> {
    /// Reports the reads `find` put in `early` (a name read before its declaration in the
    /// block): `console.log(started()); const started = 2;` (#2333), once per name. The read
    /// would otherwise find an outer name, or none (a root script's variable that moved into its
    /// generated `main` is no outer name of a function): such a read is not reported again as
    /// not found (`early_reads`).
    pub(super) fn report_early_reads(&mut self, early: &[(String, Span)]) {
        let mut seen: Vec<&str> = vec![];
        for (name, at) in early {
            self.early_reads.push(*at);
            if seen.contains(&name.as_str()) {
                continue;
            }
            seen.push(name);
            let outside = self.is_local_name(name)
                || self.cx.lookup_item_at(self.module, name, *at).is_some();
            let hides = match outside {
                true => format!("hides the outer `{name}` from the block's start"),
                false => format!("is the only `{name}` this read can see"),
            };
            self.cx.error(
                Diagnostic::error(format!("`{name}` is used before its declaration"), *at)
                    .with_note(format!(
                        "the later declaration of `{name}` in this block {hides}: for a `let` or \
                         `const`, TypeScript reports this too (TS2448) and JavaScript throws a \
                         `ReferenceError`; a `var`, which JavaScript reads as `undefined` here, is \
                         not hoisted by Velt"
                    ))
                    .with_note(format!(
                        "declare `{name}` before its first use, or rename one of them"
                    )),
            );
        }
    }

    /// Before statement `i` of `stmts`: declare the variables `forward` (from [`find`]) says
    /// statement `i` is the first to use (module docs).
    pub(super) fn forward_declare(
        &mut self,
        stmts: &[ast::Stmt],
        forward: &[Forward],
        i: usize,
        out: &mut Vec<crate::hir::Stmt>,
    ) {
        if !forward.iter().any(|f| f.first == i) {
            return;
        }
        self.forward_prewarm(stmts, forward, i);
        for f in forward.iter().filter(|f| f.first == i) {
            let S::Var(v) = &stmts[f.decl].kind else {
                continue;
            };
            let (ast::PatternKind::Ident(name), Some(init)) = (&v.pattern.kind, &v.init) else {
                self.forward_unsupported(f, v);
                continue;
            };
            let ty = match &v.ty {
                Some(t) => self.resolve(t),
                None => self.forward_trial_ty((stmts, forward), (i, f.decl), name, init),
            };
            let kind = match v.kind {
                ast::VarKind::Let => LocalKind::Let,
                _ => LocalKind::Const,
            };
            let span = stmts[i].span;
            let (local, flag) = self.declare_late(name, ty, (span, kind), f.flag, out);
            self.f.late.forward.insert(name.span, (local, flag));
        }
    }

    /// A destructuring declaration or a `let` without an initializer used by a closure written
    /// before it: not supported yet.
    fn forward_unsupported(&mut self, f: &Forward, v: &ast::VarDecl) {
        let what = match v.pattern.kind {
            ast::PatternKind::Ident(_) => "a `let` without an initializer",
            _ => "a destructuring declaration",
        };
        let name = &f.name;
        self.cx.error(
            Diagnostic::error(
                format!("`{name}` is used by a closure written before its declaration, which is not supported yet for {what}"),
                f.at,
            )
            .with_note("TypeScript allows this (the variable is in scope in its whole block); Velt supports it for a declaration of a single name with a value")
            .with_note(format!("declare it as `const {name} = …` (or `let {name} = …`), or move the closure after the declaration")),
        );
    }

    /// The type of the initializer `init` of `name`, checked as a trial (rolled back) after the
    /// statements from its first use (`first`) to its declaration (`decl`) of the block `stmts`,
    /// with `name` of the error type; computed once per declaration (a trial inside another
    /// trial reuses it). The block's other variables used before their declaration (`forward`)
    /// are declared in the trial where the block declares them, so a closure reading one with a
    /// ready flag throws its `ReferenceError` here too, and the type says so: a closure calling
    /// it then throws it as well (`const a = () => b(); const b = () => k; … const k = 1;`).
    /// A type that read the stand-in of an enclosing trial is not kept (`forward_trials`).
    pub(super) fn forward_trial_ty(
        &mut self,
        (stmts, forward): (&[ast::Stmt], &[Forward]),
        (first, decl): (usize, usize),
        name: &ast::Ident,
        init: &ast::Expr,
    ) -> TyId {
        if let Some(&t) = self.forward.tys.get(&name.span) {
            return t;
        }
        let mark = super::recheck::Mark::here(self.cx);
        let frames = self.trial_frames();
        let err = self.cx.ty.error;
        self.push_scope();
        let trial = self.forward.push(name.span);
        self.declare_local(name, err, LocalKind::Const);
        let mut scratch = vec![];
        for j in first..decl {
            if j > first {
                self.forward_declare(stmts, forward, j, &mut scratch);
            }
            self.forward.start();
            self.stmt(&stmts[j], &mut scratch);
        }
        if decl > first {
            self.forward_declare(stmts, forward, decl, &mut scratch);
        }
        self.forward.start();
        let h = self.expr(init, None, Want::Move);
        let incomplete = self.incomplete_ty(h.ty, 0);
        let outer = self.forward.pop(trial);
        mark.rollback(self.cx);
        self.restore_trial_frames(frames);
        if incomplete {
            self.cx.error(
                Diagnostic::error(
                    format!(
                        "type annotation needed for `{}`: a closure written before it uses it",
                        name.name
                    ),
                    name.span,
                )
                .with_note(format!("write its type, e.g. `const {}: T = …`", name.name)),
            );
        } else if !outer {
            self.forward.tys.insert(name.span, h.ty);
        }
        h.ty
    }

    /// `const name = init;` (or `let`) declared at its first use (`forward_declare`): its
    /// initializer, then the assignments. False when it is no such variable.
    pub(super) fn forward_const_decl(
        &mut self,
        v: &ast::VarDecl,
        name: &ast::Ident,
        span: Span,
        out: &mut Vec<crate::hir::Stmt>,
    ) -> bool {
        let Some((local, flag)) = self.f.late.forward.remove(&name.span) else {
            return false;
        };
        let Some(e) = v.init.as_ref() else {
            return false;
        };
        let ty = self.local_ty(local);
        let h = self.expr_coerce(e, ty, Want::Move);
        self.f.late.pending.remove(&local);
        self.assign_late(local, flag, ty, h, name.span, span, out);
        true
    }
}

#[cfg(test)]
mod tests;
