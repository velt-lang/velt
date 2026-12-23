//! Where a value of the program comes from, by name, for the calls of type guards an error asks
//! for ([`super::chosen`]): `fs` of `fs[0].size` from what the `fs` in scope is declared with or
//! assigned, a callback's parameter from what the callback is called on or beside, `r.files` from
//! every member `files` of the program, and a call from the function's body. Only used once a
//! check has failed. Blocks are not told apart, so it finds too much rather than too little.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;
use velt_syntax::ast;
use velt_syntax::visit::{self, Visit};

use crate::ctx::Ctx;

pub(super) fn inside(s: Span, of: Span) -> bool {
    s.file == of.file && of.lo <= s.lo && s.hi <= of.hi
}

/// Something a name is given.
struct Given {
    /// Where: the name in its declaration, or the assignment's target.
    at: Span,
    /// The value (a function's body); none for a parameter, which hides the names outside.
    from: Option<Span>,
    declared: bool,
}

#[derive(Default)]
pub(super) struct Flow<'a> {
    /// The names of variables and of members, as used, sorted by where they are.
    names: Vec<(Span, &'a str, bool)>,
    exprs: Vec<Span>,
    /// The functions (their parameters and bodies).
    functions: Vec<Span>,
    variables: FxHashMap<&'a str, Vec<Given>>,
    /// What the fields and methods of a name hold, whatever type has them.
    members: FxHashMap<&'a str, Vec<Span>>,
}

impl<'a> Flow<'a> {
    pub(super) fn of(cx: &Ctx<'a>) -> Flow<'a> {
        let mut f = Flow::default();
        for m in cx.modules.iter().filter(|m| !m.is_std) {
            visit::walk_module(&m.ast, &mut f);
        }
        f.names.sort_by_key(|(s, ..)| (s.file.0, s.lo));
        f
    }

    fn names_of(&self, part: Span) -> &[(Span, &'a str, bool)] {
        let at = |s: Span| (s.file.0, s.lo);
        let from = (self.names).partition_point(|x| at(x.0) < (part.file.0, part.lo));
        let to = (self.names).partition_point(|x| at(x.0) < (part.file.0, part.hi));
        &self.names[from..to.max(from)]
    }

    /// The expressions around `at` that name something, the innermost first (`at` itself when
    /// there are none).
    pub(super) fn around(&self, at: Span) -> Vec<Span> {
        let mut out: Vec<Span> = (self.exprs.iter().copied())
            .filter(|e| inside(at, *e) && !self.names_of(*e).is_empty())
            .collect();
        out.sort_by_key(|e| e.hi - e.lo);
        if out.is_empty() {
            out.push(at);
        }
        out
    }

    /// Is variable `name` used in `part`?
    pub(super) fn uses(&self, part: Span, name: &str) -> bool {
        (self.names_of(part).iter()).any(|(_, n, member)| *n == name && !member)
    }

    /// The parts of the program the value at `at` may come from, itself included.
    pub(super) fn sources(&self, at: Span) -> Vec<Span> {
        let mut out = vec![at];
        let mut seen: FxHashSet<Span> = FxHashSet::default();
        seen.insert(at);
        let mut i = 0;
        while i < out.len() {
            for (s, n, member) in self.names_of(out[i]) {
                let from: Vec<Span> = match member {
                    true => self.members.get(n).cloned().unwrap_or_default(),
                    false => self.given(n, *s),
                };
                out.extend(from.into_iter().filter(|f| seen.insert(*f)));
            }
            i += 1;
        }
        out
    }

    /// The innermost function around `s`.
    fn function_of(&self, s: Span) -> Option<Span> {
        let around = self.functions.iter().filter(|f| inside(s, **f));
        around.min_by_key(|f| f.hi - f.lo).copied()
    }

    /// What variable `name`, used at `at`, is given.
    fn given(&self, name: &str, at: Span) -> Vec<Span> {
        let Some(all) = self.variables.get(name) else {
            return vec![];
        };
        // The function whose variable it is: the innermost around the use that declares one.
        let home = (all.iter().filter(|g| g.declared && g.at.file == at.file))
            .map(|g| self.function_of(g.at))
            .filter(|f| f.is_none_or(|f| inside(at, f)))
            .min_by_key(|f| f.map_or(u32::MAX, |f| f.hi - f.lo));
        let is_its = |g: &&Given| match home {
            Some(Some(f)) if g.declared => self.function_of(g.at) == Some(f),
            Some(Some(f)) => inside(g.at, f),
            Some(None) if g.declared => self.function_of(g.at).is_none(),
            // Imported, or assigned in any function of the module.
            _ => home.is_none() || g.at.file == at.file,
        };
        all.iter().filter(is_its).filter_map(|g| g.from).collect()
    }

    fn give(&mut self, name: &'a ast::Ident, from: Option<Span>, declared: bool) {
        self.variables.entry(&name.name).or_default().push(Given {
            at: name.span,
            from,
            declared,
        });
    }

    fn give_member(&mut self, name: &'a ast::Ident, from: Span) {
        self.members.entry(&name.name).or_default().push(from);
    }

    fn give_pattern(&mut self, p: &'a ast::Pattern, from: Option<Span>) {
        match &p.kind {
            ast::PatternKind::Ident(n) => self.give(n, from, true),
            ast::PatternKind::Wildcard => {}
            ast::PatternKind::Object { fields, rest } => {
                fields.iter().for_each(|(_, p)| self.give_pattern(p, from));
                rest.iter().for_each(|n| self.give(n, from, true));
            }
            ast::PatternKind::Array { elems, rest } => {
                elems.iter().for_each(|p| self.give_pattern(p, from));
                rest.iter().for_each(|n| self.give(n, from, true));
            }
            ast::PatternKind::Default { pattern, .. } => self.give_pattern(pattern, from),
        }
    }

    /// The parameters of the arrow `f`, a value of which `from` gives.
    fn give_params(&mut self, f: &'a ast::Expr, from: &[Span]) {
        let ast::ExprKind::Arrow { params, .. } = &f.kind else {
            return;
        };
        for p in params {
            let sources = from.iter().copied().map(Some).chain([None]);
            for s in sources {
                match &p.pattern {
                    Some(pattern) => self.give_pattern(pattern, s),
                    None => self.give(&p.name, s, true),
                }
            }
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
            for f in &c.fields {
                if let Some(init) = &f.default {
                    self.give_member(&f.name, init.span);
                }
            }
        }
    }

    fn function(&mut self, sig: &'a ast::FnSig, body: &'a ast::Block) {
        // A function's own name is one of the scope around it.
        self.give(&sig.name, Some(body.span), true);
        self.give_member(&sig.name, body.span);
        let lo = sig.params.first().map_or(body.span.lo, |p| p.name.span.lo);
        self.functions.push(Span {
            lo: lo.min(body.span.lo),
            ..body.span
        });
        sig.params
            .iter()
            .for_each(|p| self.give(&p.name, None, true));
    }

    fn stmt(&mut self, s: &'a ast::Stmt) {
        if let ast::StmtKind::ForOf { pattern, iter, .. } = &s.kind {
            self.give_pattern(pattern, Some(iter.span));
        }
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        self.give_pattern(&v.pattern, v.init.as_ref().map(|e| e.span));
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        self.exprs.push(e.span);
        match &e.kind {
            ast::ExprKind::Ident(n) => self.names.push((e.span, &n.name, false)),
            ast::ExprKind::Member { prop, .. } => self.names.push((prop.span, &prop.name, true)),
            ast::ExprKind::Object(ps) => {
                for p in ps {
                    match p {
                        ast::ObjectProp::Shorthand(n) => {
                            self.names.push((n.span, &n.name, false));
                            self.give_member(n, n.span);
                        }
                        ast::ObjectProp::KeyValue(k, v) => self.give_member(k, v.span),
                        _ => {}
                    }
                }
            }
            ast::ExprKind::Assign { target, value, .. } => {
                if let Some(n) = root(target) {
                    self.give(n, Some(value.span), false);
                }
                if let ast::ExprKind::Member { prop, .. } = &target.kind {
                    self.give_member(prop, value.span);
                }
            }
            ast::ExprKind::Arrow { .. } => {
                self.functions.push(e.span);
                // Its parameters hide the names outside, whatever they are given.
                self.give_params(e, &[]);
            }
            // `files.map((f) => …)`: a callback's parameter from what it is called on or beside.
            ast::ExprKind::Call { callee, args, .. } => {
                for a in args {
                    let beside = args.iter().filter(|x| x.span != a.span).map(|x| x.span);
                    let from: Vec<Span> = beside.chain([callee.span]).collect();
                    self.give_params(a, &from);
                }
            }
            _ => {}
        }
    }
}
