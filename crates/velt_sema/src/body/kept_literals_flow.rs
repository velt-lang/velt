//! Where a value of the program may come from, by name ([`super::narrow`]): `d` of `run(d)` in
//! `for (const d of dirs)` from what `dirs` is declared with. Only used once a check has failed.
//! It goes by the names of a module's syntax tree: a name declared in a function or a block is
//! that one's, any other (a module's own, an import) is one name for the whole program. So it
//! finds too much rather than too little; what it misses, the caller takes by type.

use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;
use velt_syntax::ast;
use velt_syntax::visit::{self, Visit};

use crate::ctx::Ctx;

/// Where a span starts, to sort and search by.
fn start(s: Span) -> (u32, u32) {
    (s.file.0, s.lo)
}

fn inside(s: Span, of: Span) -> bool {
    s.file == of.file && of.lo <= s.lo && s.hi <= of.hi
}

/// Those of `sorted` (by where their spans start) that start in `part`.
fn starting_in<T>(sorted: &[T], span: impl Fn(&T) -> Span, part: Span) -> &[T] {
    let from = sorted.partition_point(|x| start(span(x)) < start(part));
    let to = sorted.partition_point(|x| start(span(x)) < (part.file.0, part.hi));
    &sorted[from..to.max(from)]
}

/// A name with the function or block that declares it: a place in [`Scopes::spans`], or
/// [`PROGRAM`].
type Name<'a> = (&'a str, usize);

/// The scope of a name no function or block around it declares.
const PROGRAM: usize = usize::MAX;

/// The functions, loops and blocks of the program, with the names each declares.
#[derive(Default)]
struct Scopes<'a> {
    /// By where they start, an outer one first.
    spans: Vec<Span>,
    /// The scope around each, [`PROGRAM`] for the outermost.
    around: Vec<usize>,
    declared: FxHashSet<Name<'a>>,
}

impl<'a> Scopes<'a> {
    fn of(mut spans: Vec<Span>, declared: &[(&'a str, Span)]) -> Scopes<'a> {
        spans.sort_by_key(|s| (start(*s), std::cmp::Reverse(s.hi)));
        spans.dedup();
        let mut around = Vec::with_capacity(spans.len());
        let mut open: Vec<usize> = vec![];
        for (i, s) in spans.iter().enumerate() {
            while open.last().is_some_and(|&o| !inside(*s, spans[o])) {
                open.pop();
            }
            around.push(open.last().copied().unwrap_or(PROGRAM));
            open.push(i);
        }
        let mut scopes = Scopes {
            spans,
            around,
            declared: FxHashSet::default(),
        };
        for &(name, at) in declared {
            let scope = scopes.innermost(at);
            scopes.declared.insert((name, scope));
        }
        scopes
    }

    /// The innermost scope `at` is in.
    fn innermost(&self, at: Span) -> usize {
        let before = self.spans.partition_point(|s| start(*s) <= start(at));
        let mut scope = before.checked_sub(1).unwrap_or(PROGRAM);
        while scope != PROGRAM && !inside(at, self.spans[scope]) {
            scope = self.around[scope];
        }
        scope
    }

    /// What `name`, written at `at`, names.
    fn name(&self, name: &'a str, at: Span) -> Name<'a> {
        let mut scope = self.innermost(at);
        while scope != PROGRAM && !self.declared.contains(&(name, scope)) {
            scope = self.around[scope];
        }
        (name, scope)
    }
}

/// What the walk of the program's modules finds.
#[derive(Default)]
struct Found<'a> {
    scopes: Vec<Span>,
    /// The names declared, each with a place in the scope it is declared in.
    declared: Vec<(&'a str, Span)>,
    /// The names used, and where.
    names: Vec<(Span, &'a str)>,
    /// The spreads (`...xs`).
    spreads: Vec<Span>,
    /// The expressions (a function's or class's: its declaration) a name may be the value of,
    /// with where the name is written.
    given: Vec<(&'a str, Span, Span)>,
    /// The literals under an `as const` that are members of object literals, with their names.
    members: Vec<(Span, &'a str)>,
}

/// The array literals values may come from (a place in the list [`Flow::of`] is given), and
/// whether each is only copied from, by a spread.
pub(super) type From = Vec<(usize, bool)>;

/// The names of the program's modules, and what each is given.
pub(super) struct Flow<'a> {
    names: Vec<(Span, Name<'a>)>,
    spreads: Vec<Span>,
    given: FxHashMap<Name<'a>, Vec<Span>>,
    /// The array literals asked for, by where they start.
    arrays: Vec<(Span, usize)>,
    /// The members literals are written for ([`Found::members`]).
    members: FxHashMap<Span, &'a str>,
    /// What a name's value may come from, once asked for: many mismatches are of one name.
    known: FxHashMap<Name<'a>, Rc<From>>,
}

impl<'a> Flow<'a> {
    pub(super) fn of(cx: &Ctx<'a>, arrays: impl Iterator<Item = Span>) -> Flow<'a> {
        let mut f = Found::default();
        for m in cx.modules.iter().filter(|m| !m.is_std) {
            visit::walk_module(&m.ast, &mut f);
        }
        let scopes = Scopes::of(f.scopes, &f.declared);
        let mut names: Vec<(Span, Name)> = (f.names.into_iter())
            .map(|(at, n)| (at, scopes.name(n, at)))
            .collect();
        names.sort_by_key(|(s, _)| start(*s));
        f.spreads.sort_by_key(|s| start(*s));
        let mut given: FxHashMap<Name, Vec<Span>> = FxHashMap::default();
        for (n, at, from) in f.given {
            given.entry(scopes.name(n, at)).or_default().push(from);
        }
        let mut arrays: Vec<(Span, usize)> = arrays.enumerate().map(|(i, s)| (s, i)).collect();
        arrays.sort_by_key(|(s, _)| start(*s));
        Flow {
            names,
            spreads: f.spreads,
            given,
            arrays,
            members: f.members.into_iter().collect(),
            known: FxHashMap::default(),
        }
    }

    /// Is the literal at `at` written for a member `name` of an object literal?
    pub(super) fn is_member(&self, at: Span, name: &str) -> bool {
        self.members.get(&at).is_some_and(|m| *m == name)
    }

    /// The array literals the value at `at` may come from, in the order of the list.
    pub(super) fn arrays(&mut self, at: Span) -> From {
        let mut out = FxHashMap::default();
        self.add_in(at, false, &mut out);
        for (name, copied) in self.names_in(at) {
            for &(i, c) in self.of_name(name).iter() {
                add(&mut out, i, c || copied);
            }
        }
        let mut out: From = out.into_iter().collect();
        out.sort_unstable();
        out
    }

    /// The array literals the value of `name` may come from.
    fn of_name(&mut self, name: Name<'a>) -> Rc<From> {
        if let Some(known) = self.known.get(&name) {
            return known.clone();
        }
        let mut out = FxHashMap::default();
        let mut seen: FxHashSet<(Name, bool)> = [(name, false)].into_iter().collect();
        let mut todo = vec![(name, false)];
        while let Some((name, copied)) = todo.pop() {
            for &part in self.given.get(&name).into_iter().flatten() {
                self.add_in(part, copied, &mut out);
                for (n, c) in self.names_in(part) {
                    let next = (n, copied || c);
                    if seen.insert(next) {
                        todo.push(next);
                    }
                }
            }
        }
        let out: Rc<From> = Rc::new(out.into_iter().collect());
        self.known.insert(name, out.clone());
        out
    }

    /// Adds the array literals in `part`.
    fn add_in(&self, part: Span, copied: bool, out: &mut FxHashMap<usize, bool>) {
        for &(s, i) in starting_in(&self.arrays, |(s, _)| *s, part) {
            if inside(s, part) {
                add(out, i, copied || self.copied(s, part));
            }
        }
    }

    /// The names used in `part`, each once as a value and once as one only copied from.
    fn names_in(&self, part: Span) -> Vec<(Name<'a>, bool)> {
        let mut seen = FxHashSet::default();
        (starting_in(&self.names, |(s, _)| *s, part).iter())
            .map(|(s, n)| (*n, self.copied(*s, part)))
            .filter(|n| seen.insert(*n))
            .collect()
    }

    /// Is `s` in a spread inside `part`?
    fn copied(&self, s: Span, part: Span) -> bool {
        starting_in(&self.spreads, |x| *x, part)
            .iter()
            .any(|x| inside(s, *x))
    }
}

/// Adds array literal `i`; found both ways, it is no mere copy.
fn add(out: &mut FxHashMap<usize, bool>, i: usize, copied: bool) {
    *out.entry(i).or_insert(true) &= copied;
}

impl<'a> Found<'a> {
    fn give(&mut self, name: &'a ast::Ident, from: Span) {
        self.given.push((&name.name, name.span, from));
    }

    fn give_pattern(&mut self, p: &'a ast::Pattern, from: Span) {
        bound(p, &mut |n| self.give(n, from));
    }

    /// The literals `v` may be, written for member `name`.
    fn member(&mut self, name: &'a str, v: &'a ast::Expr) {
        match &v.kind {
            ast::ExprKind::Paren(x) | ast::ExprKind::Cast { expr: x, .. } => self.member(name, x),
            ast::ExprKind::Cond { then, els, .. } => {
                self.member(name, then);
                self.member(name, els);
            }
            _ => self.members.push((v.span, name)),
        }
    }

    fn declare(&mut self, name: &'a ast::Ident) {
        self.declared.push((&name.name, name.span));
    }

    fn declare_pattern(&mut self, p: &'a ast::Pattern) {
        bound(p, &mut |n| self.declare(n));
    }
}

/// The names pattern `p` binds.
fn bound<'a>(p: &'a ast::Pattern, f: &mut dyn FnMut(&'a ast::Ident)) {
    match &p.kind {
        ast::PatternKind::Ident(n) => f(n),
        ast::PatternKind::Wildcard => {}
        ast::PatternKind::Object { fields, rest } => {
            fields.iter().for_each(|(_, p)| bound(p, f));
            rest.iter().for_each(f);
        }
        ast::PatternKind::Array { elems, rest } => {
            elems.iter().for_each(|p| bound(p, f));
            rest.iter().for_each(f);
        }
        ast::PatternKind::Default { pattern, .. } => bound(pattern, f),
    }
}

/// The variable `o.a[0]` is a part of.
fn root(e: &ast::Expr) -> Option<&ast::Ident> {
    match &e.kind {
        ast::ExprKind::Ident(n) => Some(n),
        ast::ExprKind::Member { object, .. } | ast::ExprKind::Index { object, .. } => root(object),
        ast::ExprKind::Paren(x) | ast::ExprKind::NonNull(x) => root(x),
        _ => None,
    }
}

impl<'a> Visit<'a> for Found<'a> {
    fn item(&mut self, item: &'a ast::Item) {
        match &item.kind {
            ast::ItemKind::Class(c) => {
                self.give(&c.name, item.span);
                self.declare(&c.name);
            }
            ast::ItemKind::Function(f) => self.declare(&f.sig.name),
            _ => {}
        }
    }

    fn function(&mut self, sig: &'a ast::FnSig, body: &'a ast::Block) {
        self.give(&sig.name, body.span);
        self.scopes.push(body.span);
        // As if declared in the body: a parameter's own place is outside it.
        let params = sig.params.iter().map(|p| (p.name.name.as_str(), body.span));
        self.declared.extend(params);
    }

    fn stmt(&mut self, s: &'a ast::Stmt) {
        use ast::StmtKind as S;
        match &s.kind {
            S::ForOf { pattern, iter, .. } => {
                self.scopes.push(s.span);
                self.declare_pattern(pattern);
                self.give_pattern(pattern, iter.span);
            }
            S::For { .. } | S::Switch { .. } => self.scopes.push(s.span),
            S::If { then: b, .. } | S::While { body: b, .. } | S::DoWhile { body: b, .. } => {
                self.scopes.push(b.span);
            }
            S::Block(b) | S::Unsafe(b) => self.scopes.push(b.span),
            S::Try {
                body,
                catch,
                finally,
            } => {
                self.scopes.push(body.span);
                self.scopes.extend(finally.iter().map(|b| b.span));
                if let Some((p, b)) = catch {
                    self.scopes.push(b.span);
                    // As a function's parameter.
                    let declared = &mut self.declared;
                    let mut name = |n: &'a ast::Ident| declared.push((&n.name, b.span));
                    p.iter().for_each(|p| bound(p, &mut name));
                }
            }
            _ => {}
        }
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        self.declare_pattern(&v.pattern);
        if let Some(init) = &v.init {
            self.give_pattern(&v.pattern, init.span);
        }
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            ast::ExprKind::Ident(n) => self.names.push((e.span, &n.name)),
            ast::ExprKind::Spread(_) => self.spreads.push(e.span),
            ast::ExprKind::Object(ps) => {
                for p in ps {
                    match p {
                        ast::ObjectProp::Shorthand(n) => self.names.push((n.span, &n.name)),
                        ast::ObjectProp::KeyValue(k, v) => self.member(&k.name, v),
                        _ => {}
                    }
                }
            }
            ast::ExprKind::Assign { target, value, .. } => {
                if let Some(n) = root(target) {
                    self.give(n, value.span);
                }
            }
            ast::ExprKind::Arrow { params, .. } => {
                self.scopes.push(e.span);
                for p in params {
                    match &p.pattern {
                        Some(pat) => self.declare_pattern(pat),
                        None => self.declare(&p.name),
                    }
                }
            }
            // `dirs.map((d) => …)`: a callback's parameter from what it is called on or beside.
            ast::ExprKind::Call { callee, args, .. } => {
                for a in args {
                    let ast::ExprKind::Arrow { params, .. } = &a.kind else {
                        continue;
                    };
                    let beside = args.iter().filter(|x| x.span != a.span).map(|x| x.span);
                    let from: Vec<Span> = beside.chain([callee.span]).collect();
                    for p in params {
                        for &f in &from {
                            match &p.pattern {
                                Some(pat) => self.give_pattern(pat, f),
                                None => self.give(&p.name, f),
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
}
