//! Which `s[i]` of a function are inside the string, by what is written: read where a test of
//! `i < s.length` (or of `i + 1 < s.length`, or `i < n` with `const n = s.length`) holds, with an `i`
//! that only grows from a whole number that isn't negative, as in `for (let i = 0; i < s.length;
//! i++)`. These are never `undefined`, so nothing tests them (`expr/str_index.rs`). Found when it is
//! asked.
//!
//! A test holds in the body of its `for`, `while` or `if`, in the `?` of its choice and on the
//! right of its `&&`, up to the first place that assigns `i`, in the condition too.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;
use velt_syntax::{ast, visit};

use super::assigned::{assigned_in_expr, Assigned};
use super::forward_consts::pattern_names;
use super::switch::cases::strip_parens;
use super::FnCx;

/// What a function writes of its variables, by name.
#[derive(Default)]
struct Seen<'a> {
    /// Where each name is bound, with the value it is declared with (`let i = 0`), if one is.
    bound: FxHashMap<&'a str, Vec<(Span, Option<&'a ast::Expr>)>>,
    /// Where each name is assigned, with the value that `i = v`, `i += v` or `i++` (`None`) adds or
    /// gives.
    writes: FxHashMap<&'a str, Vec<(Span, Write<'a>)>>,
    /// Each `s[i]` and `s[i + 1]` of two names.
    reads: Vec<(&'a str, (&'a str, u128), Span)>,
    tests: Vec<Test<'a>>,
    loops: Vec<Span>,
    /// Functions, whose code runs later.
    later: Vec<Span>,
}

/// `i < s.length` (or `i + 1 < s.length`).
struct Test<'a> {
    index: (&'a str, u128),
    bound: &'a ast::Expr,
    /// The test itself, and the condition it is a part of.
    at: Span,
    cond: Span,
    /// Where it holds then.
    there: Span,
}

#[derive(Clone, Copy)]
enum Write<'a> {
    /// `i = v`, `i += v`.
    Of(&'a ast::Expr),
    /// `i++`.
    One,
    Other,
}

fn within(a: Span, b: Span) -> bool {
    a.file == b.file && b.lo <= a.lo && a.hi <= b.hi
}

fn name_of(e: &ast::Expr) -> Option<&str> {
    match &strip_parens(e).kind {
        ast::ExprKind::Ident(id) => Some(&id.name),
        _ => None,
    }
}

/// `e` as a variable and the whole number added to it: `i`, `i + 1`.
fn place_of(e: &ast::Expr) -> Option<(&str, u128)> {
    let e = strip_parens(e);
    if let ast::ExprKind::Binary {
        op: ast::BinaryOp::Add,
        lhs,
        rhs,
    } = &e.kind
    {
        return Some((name_of(lhs)?, whole(rhs)?));
    }
    Some((name_of(e)?, 0))
}

fn whole(e: &ast::Expr) -> Option<u128> {
    match &strip_parens(e).kind {
        ast::ExprKind::Lit(ast::Lit::Int { value, .. }) => Some(value.get()),
        _ => None,
    }
}

/// The `s` of `s.length`.
fn length_of(e: &ast::Expr) -> Option<&str> {
    match &strip_parens(e).kind {
        ast::ExprKind::Member {
            object,
            prop,
            optional: false,
        } if prop.name == "length" => name_of(object),
        _ => None,
    }
}

impl<'a> Seen<'a> {
    fn bind(&mut self, p: &'a ast::Pattern, init: Option<&'a ast::Expr>) {
        if let ast::PatternKind::Ident(id) = &p.kind {
            self.name(id, init);
            return;
        }
        let mut names = vec![];
        pattern_names(p, &mut names);
        names.into_iter().for_each(|id| self.name(id, None));
    }

    fn name(&mut self, id: &'a ast::Ident, init: Option<&'a ast::Expr>) {
        (self.bound.entry(&id.name).or_default()).push((id.span, init));
    }

    fn params(&mut self, sig: &'a ast::FnSig) {
        for p in &sig.params {
            self.name(&p.name, None);
            if let Some(p) = &p.pattern {
                self.bind(p, None);
            }
        }
    }

    /// The tests the condition `whole` makes, `cond` a part of it, that hold in `there`.
    fn holds(&mut self, cond: &'a ast::Expr, whole: Span, there: Span) {
        let ast::ExprKind::Binary { op, lhs, rhs } = &strip_parens(cond).kind else {
            return;
        };
        let (index, bound) = match op {
            ast::BinaryOp::And => {
                self.holds(lhs, whole, there);
                return self.holds(rhs, whole, there);
            }
            ast::BinaryOp::Lt => (place_of(lhs), rhs),
            ast::BinaryOp::Gt => (place_of(rhs), lhs),
            _ => return,
        };
        if let Some(index) = index {
            self.tests.push(Test {
                index,
                bound,
                at: cond.span,
                cond: whole,
                there,
            });
        }
    }

    fn write(&mut self, name: &'a str, at: Span, w: Write<'a>) {
        self.writes.entry(name).or_default().push((at, w));
    }
}

impl<'a> visit::Visit<'a> for Seen<'a> {
    fn function(&mut self, sig: &'a ast::FnSig, body: &'a ast::Block) {
        self.params(sig);
        self.later.push(body.span);
    }

    fn stmt(&mut self, s: &'a ast::Stmt) {
        use ast::StmtKind as S;
        match &s.kind {
            S::If { cond, then, .. } => self.holds(cond, cond.span, then.span),
            S::While { cond, body } => {
                self.loops.push(s.span);
                self.holds(cond, cond.span, body.span);
            }
            S::For { cond, body, .. } => {
                self.loops.push(s.span);
                if let Some(cond) = cond {
                    self.holds(cond, cond.span, body.span);
                }
            }
            S::DoWhile { .. } => self.loops.push(s.span),
            S::ForOf { pattern, .. } => {
                self.loops.push(s.span);
                self.bind(pattern, None);
            }
            S::Try {
                catch: Some((Some(p), _)),
                ..
            } => self.bind(p, None),
            _ => {}
        }
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        self.bind(&v.pattern, v.init.as_ref());
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        use ast::{BinaryOp as B, ExprKind as E};
        match &e.kind {
            E::Binary {
                op: B::And,
                lhs,
                rhs,
            } => self.holds(lhs, lhs.span, rhs.span),
            E::Cond { cond, then, .. } => self.holds(cond, cond.span, then.span),
            E::Index { object, index, .. } => {
                if let (Some(s), Some(i)) = (name_of(object), place_of(index)) {
                    self.reads.push((s, i, e.span));
                }
            }
            E::Update { op, target, .. } => {
                if let Some(name) = name_of(target) {
                    let up = matches!(op, ast::UpdateOp::Inc);
                    self.write(name, e.span, if up { Write::One } else { Write::Other });
                }
            }
            E::Assign { op, target, value } => match name_of(target) {
                Some(name) => {
                    let w = match op {
                        None | Some(B::Add) => Write::Of(value),
                        _ => Write::Other,
                    };
                    self.write(name, e.span, w);
                }
                None if matches!(target.kind, E::Array(_) | E::Object(_)) => {
                    let mut names = Assigned::default();
                    assigned_in_expr(e, &mut names);
                    for name in names.into_keys() {
                        self.write(name, e.span, Write::Other);
                    }
                }
                None => {}
            },
            E::Arrow { params, .. } => {
                self.later.push(e.span);
                for p in params {
                    self.name(&p.name, None);
                    if let Some(p) = &p.pattern {
                        self.bind(p, None);
                    }
                }
            }
            E::Function(f) => {
                self.later.push(e.span);
                self.params(&f.sig);
            }
            _ => {}
        }
    }
}

/// Is `e` a whole number that isn't negative, when `known` says which variables are?
fn counts(e: &ast::Expr, known: &dyn Fn(&str) -> bool) -> bool {
    use ast::{BinaryOp as B, ExprKind as E};
    match &e.kind {
        E::Paren(x) => counts(x, known),
        E::Lit(ast::Lit::Int { .. }) => true,
        E::Ident(id) => known(&id.name),
        E::Binary {
            op: B::Add | B::Mul,
            lhs,
            rhs,
        } => counts(lhs, known) && counts(rhs, known),
        E::Member { .. } => length_of(e).is_some(),
        _ => false,
    }
}

impl Seen<'_> {
    /// The variables that only ever hold whole numbers that aren't negative.
    fn counters(&self) -> FxHashSet<&str> {
        let mut names: FxHashSet<&str> = (self.bound.iter())
            .filter(|(_, at)| at.iter().all(|(_, init)| init.is_some()))
            .map(|(n, _)| *n)
            .collect();
        loop {
            let known = |x: &str| names.contains(x);
            let bad = |n: &&str| {
                let declared = |(_, init): &(Span, Option<&ast::Expr>)| {
                    init.is_some_and(|init| counts(init, &known))
                };
                let written = |(at, w): &(Span, Write)| {
                    let value = match w {
                        Write::Of(v) => counts(v, &known),
                        Write::One => true,
                        Write::Other => false,
                    };
                    value && !self.closure_writes(n, *at)
                };
                !(self.bound[*n].iter().all(declared)
                    && (self.writes.get(*n)).is_none_or(|w| w.iter().all(written)))
            };
            let gone: Vec<&str> = names.iter().filter(|n| bad(n)).copied().collect();
            if gone.is_empty() {
                return names;
            }
            gone.iter().for_each(|n| {
                names.remove(n);
            });
        }
    }

    /// Is the write of `name` at `at` in a function that doesn't declare it: does a call change it?
    fn closure_writes(&self, name: &str, at: Span) -> bool {
        (self.later.iter())
            .any(|f| within(at, *f) && !self.bound[name].iter().any(|(decl, _)| within(*decl, *f)))
    }

    /// The string whose length `e` is, and what `e` takes off it: `s.length`, `s.length - 1`, or
    /// `n` of `const n = s.length`.
    fn measured<'s>(&'s self, e: &'s ast::Expr) -> Option<(&'s str, u128)> {
        if let ast::ExprKind::Binary {
            op: ast::BinaryOp::Sub,
            lhs,
            rhs,
        } = &strip_parens(e).kind
        {
            return Some((length_of(lhs)?, whole(rhs)?));
        }
        let s = length_of(e).or_else(|| {
            let n = name_of(e).filter(|n| !self.writes.contains_key(n))?;
            match self.bound.get(n)?.as_slice() {
                [(_, Some(init))] => length_of(init),
                _ => None,
            }
        })?;
        Some((s, 0))
    }

    fn inside(&self) -> FxHashSet<Span> {
        // Tests by the names they are about, each with how far past the variable is inside too.
        let mut tests: FxHashMap<(&str, &str), Vec<(u128, Span)>> = FxHashMap::default();
        for t in &self.tests {
            let ((i, ahead), there) = (t.index, t.there);
            // The string is the one tested: one variable has its name, and nothing assigns it.
            let s = (self.measured(t.bound)).filter(|(s, _)| {
                self.bound.get(s).is_some_and(|b| b.len() == 1) && !self.writes.contains_key(s)
            });
            // `i < s.length && s[i++] === "a"`: `i` is another number once the condition is done.
            let moved = (self.writes.get(i))
                .is_some_and(|ws| (ws.iter()).any(|(w, _)| within(*w, t.cond) && w.lo >= t.at.lo));
            if let Some((s, less)) = s.filter(|_| !moved) {
                let ahead = ahead.saturating_add(less);
                tests.entry((s, i)).or_default().push((ahead, there));
            }
        }
        if tests.is_empty() {
            return FxHashSet::default();
        }
        let counters = self.counters();
        (self.reads.iter())
            .filter(|(s, (i, off), at)| {
                counters.contains(i)
                    && (tests.get(&(*s, *i))).is_some_and(|ts| {
                        ts.iter()
                            .any(|(ahead, t)| off <= ahead && self.reaches(*t, (s, i), *at))
                    })
            })
            .map(|(_, _, at)| *at)
            .collect()
    }

    /// Does what holds from the start of `there` hold for `s[i]` at `at`?
    fn reaches(&self, there: Span, (s, i): (&str, &str), at: Span) -> bool {
        // In both, but not itself around `there`.
        let shared = |x: &Span, y: Span| within(at, *x) && within(y, *x) && within(*x, there);
        within(at, there)
            && !self.later.iter().any(|f| shared(f, at))
            && ![s, i].iter().any(|n| {
                (self.bound.get(n)).is_some_and(|b| b.iter().any(|(decl, _)| within(*decl, there)))
            })
            && (self.writes.get(i)).is_none_or(|ws| {
                (ws.iter().filter(|(w, _)| within(*w, there)))
                    .all(|(w, _)| at.lo < w.lo && !self.loops.iter().any(|l| shared(l, *w)))
            })
    }
}

impl FnCx<'_, '_> {
    /// Is the `s[i]` at `at` known to be inside its string (module docs)?
    pub(super) fn index_inside(&self, at: Span) -> bool {
        let inside = self.inside.get_or_init(|| {
            let mut seen = Seen::default();
            self.walk_checked(&mut seen, |seen, sig| seen.params(sig));
            seen.inside()
        });
        inside.contains(&at)
    }

    /// Visits the function being checked, or its module outside one. `params` gets its signature.
    pub(super) fn walk_checked<'a, V: visit::Visit<'a>>(
        &'a self,
        v: &mut V,
        params: impl FnOnce(&mut V, &'a ast::FnSig),
    ) {
        use crate::defs::FnSource;
        let Some(f) = self.body_def.map(|d| self.cx.fn_info(d)) else {
            return visit::walk_module(&self.cx.modules[self.module].ast, v);
        };
        let body = match f.source.get() {
            Some(FnSource::Decl(d)) => {
                params(v, &d.sig);
                super::driver::decl_body(self.cx.modules[f.module], d)
            }
            Some(FnSource::Default(_, b)) => b,
            None => return,
        };
        visit::walk_block(body, v);
    }
}
