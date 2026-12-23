//! Where a value of the program may come from, by name ([`super::narrow`]): `d` of `run(d)` in
//! `for (const d of dirs)` from what `dirs` is declared with. Only used once a check has failed.
//! It goes by the names of a module's syntax tree, without scopes, so it finds too much rather
//! than too little; what it misses, the caller takes by type.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;
use velt_syntax::ast;
use velt_syntax::visit::{self, Visit};

use crate::ctx::Ctx;

pub(super) fn inside(s: Span, of: Span) -> bool {
    s.file == of.file && of.lo <= s.lo && s.hi <= of.hi
}

/// Those of `sorted` (by where their spans start) that start in `part`.
fn starting_in<T>(sorted: &[T], span: impl Fn(&T) -> Span, part: Span) -> &[T] {
    let at = |x: &T| (span(x).file.0, span(x).lo);
    let from = sorted.partition_point(|x| at(x) < (part.file.0, part.lo));
    let to = sorted.partition_point(|x| at(x) < (part.file.0, part.hi));
    &sorted[from..to.max(from)]
}

/// The names of the program's modules, and what each is given.
#[derive(Default)]
pub(super) struct Flow<'a> {
    names: Vec<(Span, &'a str)>,
    /// The parameters of the function with this body, which are not a `d` declared elsewhere.
    params: FxHashMap<Span, Vec<&'a str>>,
    /// The spreads (`...xs`).
    spreads: Vec<Span>,
    /// The expressions (a function's or class's: its declaration) a name may be the value of.
    given: FxHashMap<&'a str, Vec<Span>>,
}

impl<'a> Flow<'a> {
    pub(super) fn of(cx: &Ctx<'a>) -> Flow<'a> {
        let mut f = Flow::default();
        for m in cx.modules.iter().filter(|m| !m.is_std) {
            visit::walk_module(&m.ast, &mut f);
        }
        f.names.sort_by_key(|(s, _)| (s.file.0, s.lo));
        f.spreads.sort_by_key(|s| (s.file.0, s.lo));
        f
    }

    /// The parts of the program the value at `at` may come from, itself included, and whether
    /// each is only copied from, by a spread.
    pub(super) fn sources(&self, at: Span) -> Vec<(Span, bool)> {
        let mut out = vec![(at, false)];
        let mut seen: FxHashSet<(&str, bool)> = FxHashSet::default();
        let mut i = 0;
        while i < out.len() {
            let (part, copied) = out[i];
            i += 1;
            let own = self.params.get(&part);
            for (s, n) in starting_in(&self.names, |(s, _)| *s, part) {
                if own.is_some_and(|ps| ps.contains(n)) {
                    continue;
                }
                let copied = copied || self.copied(*s, part);
                if seen.insert((n, copied)) {
                    let given = self.given.get(n).into_iter().flatten();
                    out.extend(given.map(|g| (*g, copied)));
                }
            }
        }
        out
    }

    /// Is `s` in a spread inside `part`?
    pub(super) fn copied(&self, s: Span, part: Span) -> bool {
        starting_in(&self.spreads, |x| *x, part)
            .iter()
            .any(|x| inside(s, *x))
    }

    fn give(&mut self, name: &'a ast::Ident, from: Span) {
        self.given.entry(&name.name).or_default().push(from);
    }

    fn give_pattern(&mut self, p: &'a ast::Pattern, from: Span) {
        match &p.kind {
            ast::PatternKind::Ident(n) => self.give(n, from),
            ast::PatternKind::Wildcard => {}
            ast::PatternKind::Object { fields, rest } => {
                fields.iter().for_each(|(_, p)| self.give_pattern(p, from));
                rest.iter().for_each(|n| self.give(n, from));
            }
            ast::PatternKind::Array { elems, rest } => {
                elems.iter().for_each(|p| self.give_pattern(p, from));
                rest.iter().for_each(|n| self.give(n, from));
            }
            ast::PatternKind::Default { pattern, .. } => self.give_pattern(pattern, from),
        }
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

impl<'a> Visit<'a> for Flow<'a> {
    fn item(&mut self, item: &'a ast::Item) {
        if let ast::ItemKind::Class(c) = &item.kind {
            self.give(&c.name, item.span);
        }
    }

    fn function(&mut self, sig: &'a ast::FnSig, body: &'a ast::Block) {
        self.give(&sig.name, body.span);
        let names = sig.params.iter().map(|p| p.name.name.as_str());
        self.params.insert(body.span, names.collect());
    }

    fn stmt(&mut self, s: &'a ast::Stmt) {
        if let ast::StmtKind::ForOf { pattern, iter, .. } = &s.kind {
            self.give_pattern(pattern, iter.span);
        }
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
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
                    if let ast::ObjectProp::Shorthand(n) = p {
                        self.names.push((n.span, &n.name));
                    }
                }
            }
            ast::ExprKind::Assign { target, value, .. } => {
                if let Some(n) = root(target) {
                    self.give(n, value.span);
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
