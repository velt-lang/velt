//! `s.match(re)` of a regex without `g` is `re.exec(s)` in JavaScript: a match, whose group that took no
//! part is `undefined`, with `index`, `input` and `groups` (#3566). std's `match` gives the texts alone, a
//! `string[]` whose missing group is `""`, which has the methods of an array. So the call is checked as
//! `exec`'s where the program uses what it gives as a match only and could see the difference:
//!
//! - used at once: `s.match(re)?.[1]`, `s.match(re)!.index`, `console.log(s.match(re))`;
//! - taken apart: `const [, a] = s.match(re)!;`, `const { index } = s.match(re)!;`;
//! - a `const` without a written type whose every use is such a one, a test for `null` or its `length`
//!   compared with a number.
//!
//! Any other use (`m.slice(1)`, `for (const t of m)`, an argument, a return) needs the array, and keeps
//! it. So does a call whose uses can't tell `""` from `undefined`: they read only groups that took part
//! wherever the pattern matched (`group_misses.rs`), test a group (`if (m[1])`, `m[1] || d`) or compare it
//! with a text. `exec` gives them the same and makes more than `match` does.

use velt_common::Span;
use velt_syntax::ast::{self, BinaryOp as B, ExprKind as A, PatternKind as P};
use velt_syntax::visit::{type_queries, walk_expr, walk_pattern, walk_stmt, Visit};

use super::callback::synth;
use super::kept_casts::{is_name, unparen, Uses};
use super::method_value::is_path;
use super::regex_args::regex_literal;
use crate::body::FnCx;
use crate::ctx::Item;
use crate::defs::DefInfo;
use crate::hir;

/// What a program reads of a match that `match`'s texts don't have.
#[derive(Default)]
struct Reads {
    /// The groups read by a number.
    groups: Vec<u64>,
    /// A member only a match has, a group whose number isn't known, or all of it (printed).
    more: bool,
}

impl FnCx<'_, '_> {
    /// Declares `v` with `re.exec(s)` in place of its `s.match(re)` (module docs); `false`, with nothing
    /// done, for any other declaration.
    pub(crate) fn match_const_decl(
        &mut self,
        v: &ast::VarDecl,
        span: Span,
        rest: &[ast::Stmt],
        out: &mut Vec<hir::Stmt>,
    ) -> bool {
        let (ast::VarKind::Const, Some(init), None) = (v.kind, &v.init, &v.ty) else {
            return false;
        };
        if match_call(init).is_none() {
            return false;
        }
        let mut reads = Reads::default();
        let only = match &v.pattern.kind {
            P::Ident(name) => match_uses(&name.name, rest, &mut reads),
            _ => pattern_reads(&v.pattern, &mut reads),
        };
        if !only {
            return false;
        }
        let Some(init) = self.as_exec(init, &reads) else {
            return false;
        };
        let kind = ast::StmtKind::Var(Box::new(ast::VarDecl {
            init: Some(init),
            ..v.clone()
        }));
        self.stmt(&ast::Stmt { kind, span }, out);
        true
    }

    /// `e` with the `s.match(re)` it reads at once as `re.exec(s)`, if it has one (module docs).
    pub(super) fn match_read_at_once(&mut self, e: &ast::Expr) -> Option<ast::Expr> {
        let mut reads = Reads::default();
        if let A::Call { callee, args, .. } = &e.kind {
            if prints(callee) {
                let printed = |a: &ast::Expr| match_call(a).is_some();
                if !args.iter().any(printed) || self.peek_local("console").is_some() {
                    return None;
                }
                reads.more = true;
                let mut out = e.clone();
                let mut changed = false;
                if let A::Call { args, .. } = &mut out.kind {
                    for a in args.iter_mut() {
                        if let Some(x) = self.as_exec(a, &reads) {
                            *a = x;
                            changed = true;
                        }
                    }
                }
                return changed.then_some(out);
            }
        }
        // The link of the chain `e` that reads the call.
        let mut link = e;
        let object = loop {
            let object = match &link.kind {
                A::Member { object, .. } | A::Index { object, .. } => object,
                A::Call { callee, .. } => callee,
                A::NonNull(x) | A::Paren(x) => x,
                _ => return None,
            };
            if match_call(object).is_some() && !matches!(link.kind, A::NonNull(_) | A::Paren(_)) {
                break object;
            }
            link = object;
        };
        if !reads_match(link, &mut reads) {
            return None;
        }
        let (at, exec) = (object.span, self.as_exec(object, &reads)?);
        let mut out = e.clone();
        replace(&mut out, at, exec);
        Some(out)
    }

    /// `e`, `s.match(re)` or that with a `!`, as `re.exec(s)`, where `re` is known to have no `g`, `s` is a
    /// string and `reads` can tell them apart.
    fn as_exec(&mut self, e: &ast::Expr, reads: &Reads) -> Option<ast::Expr> {
        if let A::NonNull(x) | A::Paren(x) = &e.kind {
            let x = Box::new(self.as_exec(x, reads)?);
            let kind = match e.kind {
                A::NonNull(_) => A::NonNull(x),
                _ => A::Paren(x),
            };
            return Some(synth(kind, e.span));
        }
        let (s, name, re) = match_call(e)?;
        if self.cx.scopes[self.module].is_std {
            return None;
        }
        let written = self.module_regex(re).unwrap_or_else(|| re.clone());
        let (_, flags) = self.regex_shape(&written)?;
        let missing = || {
            let known = self.regex_misses(&written);
            let may = |n: &u64| match (n.checked_sub(1), &known) {
                (None, _) => false,
                (Some(k), Some(m)) => m.get(k as usize).copied().unwrap_or(true),
                (Some(_), None) => true,
            };
            reads.groups.iter().any(may)
        };
        if flags.contains('g') || !(reads.more || missing()) || !self.is_regexp_arg(re) {
            return None;
        }
        let text = match &unparen(s).kind {
            A::Lit(ast::Lit::Str(_)) | A::Template { .. } => true,
            _ => {
                let t = match is_path(s) {
                    true => self.peek_ty(s),
                    false => self.remembered_type(s),
                };
                t == Some(self.cx.ty.str_)
            }
        };
        if !text {
            return None;
        }
        let exec = A::Member {
            object: Box::new(re.clone()),
            prop: ast::Ident {
                name: "exec".into(),
                span: name.span,
            },
            optional: false,
        };
        let call = A::Call {
            callee: Box::new(synth(exec, name.span)),
            type_args: vec![],
            args: vec![s.clone()],
            optional: false,
        };
        Some(synth(call, e.span))
    }

    /// The literal that the module-level `const` named by `re` holds: `const RE = /…/;`.
    fn module_regex(&self, re: &ast::Expr) -> Option<ast::Expr> {
        let A::Ident(id) = &unparen(re).kind else {
            return None;
        };
        if self.peek_local(&id.name).is_some() {
            return None;
        }
        let Some(Item::Def(d)) = self.cx.lookup_item_at(self.module, &id.name, id.span) else {
            return None;
        };
        let DefInfo::Global(g) = self.cx.info.get(d.0 as usize)? else {
            return None;
        };
        let init = unparen(g.src.init?);
        (!g.mutable && g.src.owner.is_none() && regex_literal(init).is_some()).then(|| init.clone())
    }
}

/// The parts of `e`, `s.match(re)` in parentheses or with a `!`: `s`, the name and `re`.
fn match_call(e: &ast::Expr) -> Option<(&ast::Expr, &ast::Ident, &ast::Expr)> {
    match &e.kind {
        A::NonNull(x) | A::Paren(x) => match_call(x),
        A::Call {
            callee,
            type_args,
            args,
            optional: false,
        } if type_args.is_empty() => {
            let A::Member {
                object,
                prop,
                optional: false,
            } = &unparen(callee).kind
            else {
                return None;
            };
            let [re] = args.as_slice() else {
                return None;
            };
            (prop.name == "match").then_some((object, prop, re))
        }
        _ => None,
    }
}

/// Is `callee` one of `console`'s functions that print what they are given?
fn prints(callee: &ast::Expr) -> bool {
    let A::Member { object, prop, .. } = &unparen(callee).kind else {
        return false;
    };
    let named = ["log", "info", "debug", "error", "warn"].contains(&prop.name.as_str());
    named && is_name(object, "console")
}

/// Does `link`, a member, an element or a call of a match, read what a match has? Adds it to `reads`.
fn reads_match(link: &ast::Expr, reads: &mut Reads) -> bool {
    match &link.kind {
        A::Index { index, more, .. } if more.is_empty() => {
            match &unparen(index).kind {
                A::Lit(ast::Lit::Int { value, .. }) => match u64::try_from(value.get()) {
                    Ok(n) => reads.groups.push(n),
                    Err(_) => return false,
                },
                _ => reads.more = true,
            }
            true
        }
        A::Member { prop, .. } => {
            let own = ["index", "input", "groups", "at"].contains(&prop.name.as_str());
            reads.more |= own;
            own
        }
        _ => false,
    }
}

/// Does the pattern `p` take a match apart as its groups or its members, each to a name?
fn pattern_reads(p: &ast::Pattern, reads: &mut Reads) -> bool {
    fn name(p: &ast::Pattern) -> bool {
        match &p.kind {
            P::Default { pattern, .. } => name(pattern),
            P::Ident(_) | P::Wildcard => true,
            _ => false,
        }
    }
    match &p.kind {
        P::Array { elems, rest: None } => {
            let named = (0..).zip(elems);
            reads.groups.extend(named.map(|(n, _)| n));
            elems.iter().all(name)
        }
        P::Object { fields, rest: None } => {
            reads.more = true;
            let own = |f: &ast::Ident| ["index", "input", "groups"].contains(&f.name.as_str());
            fields.iter().all(|(f, p)| own(f) && name(p))
        }
        _ => false,
    }
}

/// Is every use of the match `name` in `rest` one that a match has? Adds what they read to `reads`. (A
/// name declared again inside counts as the same one: its uses can only keep the array.)
fn match_uses(name: &str, rest: &[ast::Stmt], reads: &mut Reads) -> bool {
    let mut uses = MatchUses {
        name,
        all: vec![],
        taken: vec![],
        tested: vec![],
        given_up: false,
        reads,
    };
    rest.iter().for_each(|s| walk_stmt(s, &mut uses));
    !uses.given_up && uses.all.iter().all(|u| uses.taken.contains(u))
}

struct MatchUses<'n, 'r> {
    name: &'n str,
    all: Vec<Span>,
    /// Those that a match has.
    taken: Vec<Span>,
    /// The expressions that are only tested, or compared with a text that isn't empty.
    tested: Vec<Span>,
    given_up: bool,
    reads: &'r mut Reads,
}

impl MatchUses<'_, '_> {
    /// The name's own span where `e` is the name, in parentheses or with a `!`.
    fn named(&self, mut e: &ast::Expr) -> Option<Span> {
        while let A::NonNull(x) | A::Paren(x) = &e.kind {
            e = x;
        }
        matches!(&e.kind, A::Ident(i) if i.name == self.name).then_some(e.span)
    }

    fn take(&mut self, e: &ast::Expr) {
        self.taken.extend(self.named(e));
    }

    /// `e` is only tested.
    fn test(&mut self, e: &ast::Expr) {
        self.take(e);
        self.tested.push(unparen(e).span);
    }

    fn has(&self, e: &ast::Expr) -> bool {
        let mut uses = Uses(self.name, vec![]);
        walk_expr(e, &mut uses);
        !uses.1.is_empty()
    }
}

impl<'a> Visit<'a> for MatchUses<'_, '_> {
    fn stmt(&mut self, s: &'a ast::Stmt) {
        if let ast::StmtKind::If { cond, .. } | ast::StmtKind::While { cond, .. } = &s.kind {
            self.test(cond);
        }
    }

    fn var_decl(&mut self, v: &'a ast::VarDecl) {
        if let (Some(init), None, false) = (&v.init, &v.ty, matches!(v.pattern.kind, P::Ident(_))) {
            if self.named(init).is_some() && pattern_reads(&v.pattern, self.reads) {
                self.take(init);
            }
        }
        walk_pattern(&v.pattern, self);
    }

    fn ty(&mut self, t: &'a ast::TypeExpr) {
        let mut named = false;
        type_queries(t, &mut |path| {
            named |= path.first().is_some_and(|i| i.name == self.name);
        });
        self.given_up |= named;
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        match &e.kind {
            A::Ident(i) if i.name == self.name => self.all.push(e.span),
            A::Index { object, .. } if self.tested.contains(&e.span) => self.take(object),
            A::Member { object, .. } | A::Index { object, .. } => {
                if self.named(object).is_some() && reads_match(e, self.reads) {
                    self.take(object);
                }
            }
            A::Call { callee, args, .. } if prints(callee) => {
                for a in args.iter() {
                    if self.named(a).is_some() {
                        self.reads.more = true;
                        self.take(a);
                    }
                }
            }
            A::Unary {
                op: ast::UnaryOp::Not,
                expr,
            } => self.test(expr),
            A::Cond { cond, .. } => self.test(cond),
            A::Binary { op, lhs, rhs } => match op {
                B::And => self.take(lhs),
                // (`m || d` gives the match.)
                B::Or => self.tested.push(unparen(lhs).span),
                B::Eq
                | B::NotEq
                | B::StrictEq
                | B::StrictNotEq
                | B::Lt
                | B::LtEq
                | B::Gt
                | B::GtEq => {
                    let equality = !matches!(op, B::Lt | B::LtEq | B::Gt | B::GtEq);
                    for (a, b) in [(lhs, rhs), (rhs, lhs)] {
                        match &unparen(b).kind {
                            A::Lit(ast::Lit::Null | ast::Lit::Undefined) => self.take(a),
                            // (`undefined < "b"` is false, `"" < "b"` isn't.)
                            A::Lit(ast::Lit::Str(t)) if equality && !t.is_empty() => {
                                self.tested.push(unparen(a).span);
                            }
                            A::Lit(ast::Lit::Int { .. }) => {
                                if let A::Member { object, prop, .. } = &unparen(a).kind {
                                    if prop.name == "length" {
                                        self.take(object);
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            },
            // A write to an element is one to the array.
            A::Assign { target, .. } | A::Update { target, .. } => {
                self.given_up |= self.has(target);
            }
            A::Unary {
                op: ast::UnaryOp::Delete,
                expr,
            } => self.given_up |= self.has(expr),
            A::Arrow { params, .. } => {
                for p in params.iter() {
                    p.pattern.iter().for_each(|p| walk_pattern(p, self));
                    p.default.iter().for_each(|e| walk_expr(e, self));
                }
            }
            _ => {}
        }
    }
}

/// Puts `with` in the place of the part of the chain `e` at `at`.
fn replace(e: &mut ast::Expr, at: Span, with: ast::Expr) {
    let mut e = e;
    while e.span != at || match_call(e).is_none() {
        e = match &mut e.kind {
            A::Member { object, .. } | A::Index { object, .. } => object,
            A::Call { callee, .. } => callee,
            A::NonNull(x) | A::Paren(x) => x,
            _ => return,
        };
    }
    *e = with;
}
