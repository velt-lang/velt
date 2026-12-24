//! A `string` known to be one of some literals, as TypeScript narrows it: after
//! `w === "left" || w === "right"`, `case "left":` or a type predicate `isSide(w)` (`w is "left" |
//! "right"`, `w is keyof T`, `predicates`), for a local and a field path.
//!
//! The local stays a `string`: a read of it is the literal only where a string literal type is
//! expected (`turn(w)`, `return w` of a `"left" | "right"`, `o[w]`), converted as
//! `w as "left" | "right"` is, which checks it. So a test costs nothing by itself, and a program
//! whose predicate takes more than its type says (one that ignores case) runs on with the string
//! it has, as in Node, until a literal is needed.

use std::rc::Rc;

use velt_syntax::ast;

use super::{literal_of, Fact};
use crate::body::{FnCx, Scope, Want};
use crate::hir::{self, ExprKind as H, LocalId, TyId};

/// What a scope knows of a class, interface or `string` local (`Scope::classes`).
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Known {
    /// It is read as this type (`Fact::Class`).
    As(TyId),
    /// It is one of these strings (`Fact::Literals`).
    Literals(Rc<[String]>),
}

impl Known {
    pub(crate) fn fact(&self, l: LocalId) -> Fact {
        match self {
            Known::As(t) => Fact::Class(l, *t),
            Known::Literals(vs) => Fact::Literals(l, vs.clone()),
        }
    }

    /// The type it is read as.
    pub(crate) fn class(&self) -> Option<TyId> {
        match self {
            Known::As(t) => Some(*t),
            Known::Literals(_) => None,
        }
    }
}

/// What local `l` is known to be in `scopes` (the innermost fact).
pub(in crate::body) fn scope_known(scopes: &[Scope], l: LocalId) -> Option<&Known> {
    (scopes.iter().rev())
        .find_map(|s| (s.classes.iter().rev().find(|(x, _)| *x == l)).map(|(_, k)| k))
}

/// The literals that a switch's body is entered with, from the cases that reach it.
#[derive(Default)]
pub(in crate::body) struct CaseLiterals {
    /// `None`: reached with other values too.
    reach: Option<Vec<String>>,
}

impl CaseLiterals {
    /// The strings with which the body of `case test:` runs; `fell`: the case before falls into
    /// it.
    pub(in crate::body) fn enter(
        &mut self,
        test: Option<&ast::Expr>,
        fell: bool,
    ) -> Option<Rc<[String]>> {
        let own = test.and_then(literal_of).and_then(|l| match l.lit {
            ast::Lit::Str(s) => Some(s),
            _ => None,
        });
        let before = if fell {
            self.reach.take()
        } else {
            Some(vec![])
        };
        self.reach = before.zip(own).map(|(mut all, own)| {
            all.push(own);
            all
        });
        self.reach.as_ref().map(|r| r.as_slice().into())
    }

    /// The body of the case ran: only an empty one passes its literals on.
    pub(in crate::body) fn leave(&mut self, body: &[ast::Stmt]) {
        if !body.is_empty() {
            self.reach = None;
        }
    }
}

impl FnCx<'_, '_> {
    /// Facts of `other === "s"` for a `string` (or nullable) local or field path when true.
    pub(in crate::body) fn string_literal_facts(
        &mut self,
        other: &ast::Expr,
        s: &str,
    ) -> Vec<Fact> {
        let found = (self.local_with_members(other))
            .or_else(|| (self.field_with_members(other)).map(|(l, n, t, _)| (l, n, t)));
        let Some((l, nullable, t)) = found else {
            return vec![];
        };
        if t != self.cx.ty.str_ || self.narrowed_class(l).is_some() {
            return vec![];
        }
        let mut facts = vec![Fact::Literals(l, [s.to_string()].into())];
        if nullable {
            facts.push(Fact::NonNull(l));
        }
        facts
    }

    /// The fact that the `string` local the switched value `scrut` reads is one of `values`.
    pub(in crate::body) fn case_literal_fact(
        &self,
        scrut: &hir::Expr,
        values: Option<Rc<[String]>>,
    ) -> Option<Fact> {
        let H::Local(l, _) = scrut.kind else {
            return None;
        };
        if scrut.ty != self.cx.ty.str_ || self.narrowed_class(l).is_some() {
            return None;
        }
        Some(Fact::Literals(l, values?))
    }

    /// [`local_expr`](Self::local_expr) where `exp` is expected.
    pub(in crate::body) fn local_read(
        &mut self,
        l: LocalId,
        exp: Option<TyId>,
        want: Want,
        span: velt_common::Span,
    ) -> hir::Expr {
        if let Some(h) = self.open_instance_whole(l, exp, want, span) {
            return h;
        }
        let h = self.local_expr(l, want, span);
        let h = self.key_local_read(h, exp);
        self.string_read(l, h, exp, want)
    }

    /// `h`, a read of the `string` local (or field with token) `l`: the literal, when `exp` is a
    /// type of string literals with all that `l` is known to be. Elsewhere it is read as it is: a
    /// call since the test may have changed a field, and Node goes on with what it holds.
    pub(in crate::body) fn string_read(
        &mut self,
        l: LocalId,
        h: hir::Expr,
        exp: Option<TyId>,
        want: Want,
    ) -> hir::Expr {
        let test = self.field_test == Some(h.span) || self.raw_read == Some(h.span);
        let Some(exp) = exp.filter(|_| want != Want::BorrowMut && !test) else {
            return h;
        };
        if h.ty != self.cx.ty.str_ {
            return h;
        }
        let known = scope_known(&self.f.scopes, l).cloned();
        let Some(known) = known.and_then(|k| self.known_strings(k)) else {
            return h;
        };
        let target = self.cx.ty.core(exp).unwrap_or(exp);
        let fits = (self.string_literals(target))
            .is_some_and(|allowed| known.iter().all(|v| allowed.contains(v)));
        if !fits {
            return h;
        }
        let span = h.span;
        self.literal_union_cast(h, target, span)
            .unwrap_or_else(|h| h)
    }

    /// The strings `vs` that `l` is found to be one of, without those ruled out before.
    pub(in crate::body) fn still_literals(&self, l: LocalId, vs: &Rc<[String]>) -> Rc<[String]> {
        let Some(Known::Literals(before)) = scope_known(&self.f.scopes, l) else {
            return vs.clone();
        };
        let both: Vec<String> = vs.iter().filter(|v| before.contains(v)).cloned().collect();
        match both.is_empty() {
            true => vs.clone(),
            false => both.into(),
        }
    }

    /// Is the string with token `t` known to be one of some literals?
    pub(in crate::body) fn is_known_string(&self, t: LocalId) -> bool {
        matches!(scope_known(&self.f.scopes, t), Some(Known::Literals(_)))
    }

    /// The strings that `e`, a variable or a field path, is known to be one of.
    pub(in crate::body) fn strings_of(&mut self, e: &ast::Expr) -> Option<Rc<[String]>> {
        let known = match &e.kind {
            ast::ExprKind::Paren(x) => return self.strings_of(x),
            ast::ExprKind::Ident(id) if self.is_local_name(&id.name) => self.peek_known(&id.name),
            ast::ExprKind::Ident(_) => {
                let t = self.existing_global_token(e)?;
                scope_known(&self.f.scopes, t).cloned()
            }
            ast::ExprKind::Member { .. } => {
                let t = self.path_token(e)?;
                scope_known(&self.f.scopes, t).cloned()
            }
            _ => None,
        };
        self.known_strings(known?)
    }

    fn known_strings(&mut self, known: Known) -> Option<Rc<[String]>> {
        match known {
            Known::Literals(vs) => Some(vs),
            Known::As(t) => self.string_literals(t).map(Into::into),
        }
    }

    /// `const l = init`: `l` is one of the strings that `init` is known to be.
    pub(in crate::body) fn note_const_strings(&mut self, l: LocalId, init: &ast::Expr) {
        if self.local_ty(l) != self.cx.ty.str_ {
            return;
        }
        if let Some(vs) = self.strings_of(init) {
            self.narrow(&Fact::Literals(l, vs));
        }
    }

    /// `h`, the key `e` of `o[e]`: the literal, for a `string` known to be some.
    pub(in crate::body) fn literal_index(&mut self, e: &ast::Expr, h: hir::Expr) -> hir::Expr {
        if h.ty != self.cx.ty.str_ {
            return h;
        }
        let Some(vs) = self.strings_of(e) else {
            return h;
        };
        let lits: Vec<TyId> = (vs.iter())
            .map(|v| self.cx.lit_type(hir::LitValue::Str(v.clone())))
            .collect();
        let (t, span) = (self.cx.union_of(&lits, false, h.span), h.span);
        self.literal_union_cast(h, t, span).unwrap_or_else(|h| h)
    }
}

/// What `a` and `b` both say: one of either's strings.
pub(in crate::body) fn join_literals(a: &[String], b: &[String]) -> Rc<[String]> {
    let more = b.iter().filter(|v| !a.contains(v));
    a.iter().chain(more).cloned().collect()
}
