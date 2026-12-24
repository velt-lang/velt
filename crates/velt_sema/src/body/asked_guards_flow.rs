//! Where the values of a program come from, by name, for the calls of type guards an error asks
//! for ([`super::chosen`]): `fs` of `fs[0].size` from what the `fs` in scope is declared with or
//! assigned, a callback's parameter from what the callback is called on or beside, `r.files` from
//! every member `files` of the program, and a call from the function's body. Only used once a
//! check has failed. Blocks are not told apart, so it finds too much rather than too little.
//!
//! It is one graph for the program, made once: a variable (of one function, or a module) or a
//! member name leads to the values it is given ([`Flow::given`]), and a value, a part of the
//! source, to the names used in it. A lookup is a binary search, so a program with many errors
//! costs about what its size does, however often a name comes back.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;
use velt_syntax::ast;
use velt_syntax::visit::{self, Visit};

use crate::check_work::add_guard_flow_steps as count;
use crate::ctx::Ctx;

fn inside(s: Span, of: Span) -> bool {
    s.file == of.file && of.lo <= s.lo && s.hi <= of.hi
}

/// Where a span starts, in the order everything here is sorted by.
fn start(s: Span) -> (u32, u32) {
    (s.file.0, s.lo)
}

/// The part of `sorted`, in the order of `at`, that starts in `part`.
fn starting_in<T>(sorted: &[T], at: impl Fn(&T) -> Span, part: Span) -> std::ops::Range<usize> {
    let from = sorted.partition_point(|x| start(at(x)) < start(part));
    let to = sorted.partition_point(|x| start(at(x)) < (part.file.0, part.hi));
    from..to.max(from)
}

/// Parts of the source that hold each other (functions, expressions).
#[derive(Default)]
struct Nested {
    spans: Vec<Span>,
    /// The innermost of the others around each.
    around: Vec<Option<usize>>,
}

impl Nested {
    fn of(mut spans: Vec<Span>) -> Nested {
        spans.sort_by_key(|s| (start(*s), std::cmp::Reverse(s.hi)));
        spans.dedup();
        let mut around = vec![];
        let mut open: Vec<usize> = vec![];
        for (i, s) in spans.iter().enumerate() {
            while open.last().is_some_and(|&o| !inside(*s, spans[o])) {
                open.pop();
            }
            around.push(open.last().copied());
            open.push(i);
        }
        Nested { spans, around }
    }

    /// The innermost one around `s`.
    fn innermost(&self, s: Span) -> Option<usize> {
        let after = self.spans.partition_point(|x| start(*x) <= start(s));
        let mut at = after.checked_sub(1);
        while let Some(i) = at.filter(|&i| !inside(s, self.spans[i])) {
            count(1);
            at = self.around[i];
        }
        at
    }
}

/// A variable's scope: its file, and the function that declares it (none: the module).
type Scope = (u32, Option<usize>);

/// Something a variable is given: where (the name in its declaration, or the assignment's
/// target), and the value (a function's body). A parameter has none, and hides the names outside.
struct Given<'a> {
    name: &'a str,
    at: Span,
    from: Option<Span>,
}

/// What the walk over the syntax trees finds.
#[derive(Default)]
struct Found<'a> {
    /// The names used, and whether each is a member's.
    uses: Vec<(Span, &'a str, bool)>,
    exprs: Vec<Span>,
    /// The functions (their parameters and bodies).
    functions: Vec<Span>,
    declared: Vec<Given<'a>>,
    assigned: Vec<Given<'a>>,
    /// What the fields and methods of a name hold, whatever type has them.
    members: Vec<(&'a str, Span)>,
}

pub(super) struct Flow<'a> {
    functions: Nested,
    exprs: Nested,
    variables: FxHashMap<(Scope, &'a str), usize>,
    /// The variables of modules, by name, for an imported one.
    exported: FxHashMap<&'a str, usize>,
    members: FxHashMap<&'a str, usize>,
    /// The values each variable or member name is given.
    given: Vec<Vec<Span>>,
    uses: Uses,
}

/// Where names are used, with what each is, sorted.
#[derive(Default)]
pub(super) struct Uses(Vec<(Span, usize)>);

impl Uses {
    /// What the names used in `part` are.
    pub(super) fn used_in(&self, part: Span) -> impl Iterator<Item = usize> + '_ {
        let range = starting_in(&self.0, |(s, _)| *s, part);
        count(1 + range.len() as u64);
        self.0[range].iter().map(|(_, id)| *id)
    }
}

impl<'a> Flow<'a> {
    pub(super) fn of(cx: &Ctx<'a>) -> Flow<'a> {
        let mut found = Found::default();
        for m in cx.modules.iter().filter(|m| !m.is_std) {
            visit::walk_module(&m.ast, &mut found);
        }
        count(found.exprs.len() as u64);
        let mut flow = Flow {
            functions: Nested::of(found.functions),
            exprs: Nested::of(found.exprs),
            variables: FxHashMap::default(),
            exported: FxHashMap::default(),
            members: FxHashMap::default(),
            given: vec![],
            uses: Uses::default(),
        };
        for g in &found.declared {
            let scope = (g.at.file.0, flow.functions.innermost(g.at));
            let next = flow.given.len();
            let id = *flow.variables.entry((scope, g.name)).or_insert(next);
            if id == next {
                flow.given.push(vec![]);
            }
            flow.given[id].extend(g.from);
            if scope.1.is_none() {
                let next = flow.given.len();
                let all = *flow.exported.entry(g.name).or_insert(next);
                if all == next {
                    flow.given.push(vec![]);
                }
                flow.given[all].extend(g.from);
            }
        }
        for g in &found.assigned {
            if let Some(id) = flow.variable(g.name, g.at) {
                flow.given[id].extend(g.from);
            }
        }
        for (name, from) in found.members {
            let next = flow.given.len();
            let id = *flow.members.entry(name).or_insert(next);
            if id == next {
                flow.given.push(vec![]);
            }
            flow.given[id].push(from);
        }
        for (at, name, member) in found.uses {
            let id = match member {
                // One nothing is given to has an id too: a condition may narrow it.
                true => {
                    let next = flow.given.len();
                    let id = *flow.members.entry(name).or_insert(next);
                    if id == next {
                        flow.given.push(vec![]);
                    }
                    Some(id)
                }
                false => flow.variable(name, at),
            };
            flow.uses.0.extend(id.map(|id| (at, id)));
        }
        flow.uses.0.sort_by_key(|(s, _)| start(*s));
        flow
    }

    /// The variable `name`, used at `at`, is: that of the innermost function around it that
    /// declares one, of the module, or of another module.
    pub(super) fn variable(&self, name: &str, at: Span) -> Option<usize> {
        let file = at.file.0;
        let mut scope = self.functions.innermost(at);
        loop {
            count(1);
            if let Some(id) = self.variables.get(&((file, scope), name)) {
                return Some(*id);
            }
            match scope {
                Some(f) => scope = self.functions.around[f],
                None => return self.exported.get(name).copied(),
            }
        }
    }

    /// The members named `name`.
    pub(super) fn member(&self, name: &str) -> Option<usize> {
        self.members.get(name).copied()
    }

    /// The variables and members used in `part`, by [`Self::given`].
    fn used_in(&self, part: Span) -> impl Iterator<Item = usize> + '_ {
        self.uses.used_in(part)
    }

    /// The uses of the variables and members that `wanted` takes.
    pub(super) fn uses_of(&self, wanted: impl Fn(usize) -> bool) -> Uses {
        let uses = self.uses.0.iter().filter(|(_, id)| wanted(*id));
        Uses(uses.copied().collect())
    }

    /// The expressions around `at`, the innermost first (`at` itself when there are none).
    pub(super) fn around(&self, at: Span) -> impl Iterator<Item = Span> + '_ {
        let first = self.exprs.innermost(at);
        std::iter::successors(first, |&i| self.exprs.around[i])
            .map(|i| self.exprs.spans[i])
            .chain(first.is_none().then_some(at))
    }

    /// Those of [`Self::around`] in the innermost function around `at`: an expression around the
    /// function may hold any number of others, each with an error of its own.
    pub(super) fn around_in_function(&self, at: Span) -> impl Iterator<Item = Span> + '_ {
        let function = self
            .functions
            .innermost(at)
            .map(|f| self.functions.spans[f]);
        self.around(at)
            .take_while(move |part| function.is_none_or(|f| inside(*part, f)))
    }

    /// The function declared around `at`, through the arrows in it (`None`: module code).
    pub(super) fn declared_around(&self, at: Span) -> Option<Span> {
        let first = self.functions.innermost(at);
        let mut around = std::iter::successors(first, |&f| self.functions.around[f])
            .map(|f| self.functions.spans[f]);
        around.find(|f| {
            let e = self.exprs.innermost(*f);
            e.is_none_or(|e| self.exprs.spans[e] != *f)
        })
    }

    /// For the calls `calls`, sorted: what finds them from a part of the source.
    pub(super) fn finder<'f>(&'f self, calls: &'f [Span]) -> Finder<'f> {
        // The names each value holds, turned around, from the values that hold a call.
        let mut parts: FxHashMap<Span, Vec<usize>> = FxHashMap::default();
        for (id, from) in self.given.iter().enumerate() {
            from.iter()
                .for_each(|f| parts.entry(*f).or_default().push(id));
        }
        let mut used_by: Vec<Vec<usize>> = vec![vec![]; self.given.len()];
        let mut leads = vec![false; self.given.len()];
        let mut next: Vec<usize> = vec![];
        for (part, ids) in &parts {
            if !holds(calls, *part).is_empty() {
                next.extend(ids);
            }
            for used in self.used_in(*part) {
                used_by[used].extend(ids);
            }
        }
        while let Some(id) = next.pop() {
            if !std::mem::replace(&mut leads[id], true) {
                next.extend(&used_by[id]);
            }
        }
        // How many uses before each lead to a call.
        let mut leading = vec![0; self.uses.0.len() + 1];
        for (i, (_, id)) in self.uses.0.iter().enumerate() {
            leading[i + 1] = leading[i] + u32::from(leads[*id]);
        }
        Finder {
            flow: self,
            calls,
            leading,
            seen: FxHashSet::default(),
            taken: vec![false; self.given.len()],
        }
    }
}

/// Those of `calls`, sorted, that are in `part`.
fn holds(calls: &[Span], part: Span) -> std::ops::Range<usize> {
    count(1);
    starting_in(calls, |c| *c, part)
}

/// Finds the calls that the values of parts of the source come from.
pub(super) struct Finder<'f> {
    flow: &'f Flow<'f>,
    calls: &'f [Span],
    leading: Vec<u32>,
    /// The parts and the names whose calls were taken.
    seen: FxHashSet<Span>,
    taken: Vec<bool>,
}

impl Finder<'_> {
    /// Does a value in `part` come from one of the calls?
    pub(super) fn finds(&self, part: Span) -> bool {
        let uses = starting_in(&self.flow.uses.0, |(s, _)| *s, part);
        !holds(self.calls, part).is_empty() || self.leading[uses.end] > self.leading[uses.start]
    }

    /// Those calls, but for the ones taken before, by their places in the list.
    pub(super) fn take(&mut self, part: Span) -> Vec<usize> {
        let mut out = vec![];
        let mut next = vec![part];
        while let Some(part) = next.pop() {
            if !self.seen.insert(part) {
                continue;
            }
            out.extend(holds(self.calls, part));
            for id in self.flow.used_in(part) {
                if !std::mem::replace(&mut self.taken[id], true) {
                    next.extend(&self.flow.given[id]);
                }
            }
        }
        out
    }
}

impl<'a> Found<'a> {
    fn declare(&mut self, name: &'a ast::Ident, from: Option<Span>) {
        let (name, at) = (name.name.as_str(), name.span);
        self.declared.push(Given { name, at, from });
    }

    fn declare_pattern(&mut self, p: &'a ast::Pattern, from: Option<Span>) {
        match &p.kind {
            ast::PatternKind::Ident(n) => self.declare(n, from),
            ast::PatternKind::Wildcard => {}
            ast::PatternKind::Object { fields, rest } => {
                (fields.iter()).for_each(|(_, p)| self.declare_pattern(p, from));
                rest.iter().for_each(|n| self.declare(n, from));
            }
            ast::PatternKind::Array { elems, rest } => {
                elems.iter().for_each(|p| self.declare_pattern(p, from));
                rest.iter().for_each(|n| self.declare(n, from));
            }
            ast::PatternKind::Default { pattern, .. } => self.declare_pattern(pattern, from),
        }
    }

    /// The parameters of the arrow `f`, given `from` (none: whatever it is called with).
    fn declare_params(&mut self, f: &'a ast::Expr, from: Option<Span>) {
        let ast::ExprKind::Arrow { params, .. } = &f.kind else {
            return;
        };
        for p in params {
            match &p.pattern {
                Some(pattern) => self.declare_pattern(pattern, from),
                None => self.declare(&p.name, from),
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

impl<'a> Visit<'a> for Found<'a> {
    fn item(&mut self, item: &'a ast::Item) {
        if let ast::ItemKind::Class(c) = &item.kind {
            for f in &c.fields {
                if let Some(init) = &f.default {
                    self.members.push((&f.name.name, init.span));
                }
            }
        }
    }

    fn function(&mut self, sig: &'a ast::FnSig, body: &'a ast::Block) {
        // A function's own name is one of the scope around it.
        self.declare(&sig.name, Some(body.span));
        self.members.push((&sig.name.name, body.span));
        let lo = sig.params.first().map_or(body.span.lo, |p| p.name.span.lo);
        self.functions.push(Span {
            lo: lo.min(body.span.lo),
            ..body.span
        });
        sig.params.iter().for_each(|p| self.declare(&p.name, None));
    }

    fn stmt(&mut self, s: &'a ast::Stmt) {
        if let ast::StmtKind::ForOf { pattern, iter, .. } = &s.kind {
            self.declare_pattern(pattern, Some(iter.span));
        }
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        self.declare_pattern(&v.pattern, v.init.as_ref().map(|e| e.span));
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        self.exprs.push(e.span);
        match &e.kind {
            ast::ExprKind::Ident(n) => self.uses.push((e.span, &n.name, false)),
            ast::ExprKind::Member { prop, .. } => self.uses.push((prop.span, &prop.name, true)),
            ast::ExprKind::Object(ps) => {
                for p in ps {
                    match p {
                        ast::ObjectProp::Shorthand(n) => {
                            self.uses.push((n.span, &n.name, false));
                            self.members.push((&n.name, n.span));
                        }
                        ast::ObjectProp::KeyValue(k, v) => self.members.push((&k.name, v.span)),
                        _ => {}
                    }
                }
            }
            ast::ExprKind::Assign { target, value, .. } => {
                if let Some(n) = root(target) {
                    self.assigned.push(Given {
                        name: &n.name,
                        at: n.span,
                        from: Some(value.span),
                    });
                }
                if let ast::ExprKind::Member { prop, .. } = &target.kind {
                    self.members.push((&prop.name, value.span));
                }
            }
            ast::ExprKind::Arrow { .. } => {
                self.functions.push(e.span);
                // Its parameters hide the names outside, whatever they are given.
                self.declare_params(e, None);
            }
            // `files.map((f) => …)`: a callback's parameter from what it is called on or beside.
            ast::ExprKind::Call { callee, args, .. } => {
                for a in args {
                    let beside = args.iter().filter(|x| x.span != a.span).map(|x| x.span);
                    for from in beside.chain([callee.span]) {
                        self.declare_params(a, Some(from));
                    }
                }
            }
            _ => {}
        }
    }
}
