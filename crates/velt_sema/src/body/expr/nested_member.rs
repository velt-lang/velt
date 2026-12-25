//! An array literal of several types of elements, or that holds other arrays, where a union with
//! several array members is expected (`(A | number)[] | (B | string)[]`, as union aliases that
//! name each other have). On its own `["a", 1, ["b"]]` is a `(string | number | string[])[]`,
//! which is none of those, though each element fits one: the literal is made as the narrowest
//! member all its elements fit.

use velt_common::Span;
use velt_syntax::ast;
use velt_syntax::visit::{walk_expr, Visit};

use crate::body::defaults::is_undefined;
use crate::body::narrow::literal_of;
use crate::body::FnCx;
use crate::hir::{TyId, TyKind};
use crate::literals::lit_matches;

impl FnCx<'_, '_> {
    /// The array member of union `u` the literal of `elems` is made as; `None` when its own type
    /// may say it: its elements are of one type, one is of a kind not looked at here, or a member
    /// it fits holds one type only, or no more than a literal without arrays has.
    pub(super) fn nested_member(&mut self, elems: &[ast::Expr], u: TyId) -> Option<TyId> {
        self.cx.union_def(u)?;
        let nested = elems
            .iter()
            .any(|e| matches!(e.kind, ast::ExprKind::Array(_)));
        let kinds = literal_kinds(elems);
        if !nested && kinds < 2 {
            return None;
        }
        let mut paths = vec![];
        self.paths_in(elems, &mut paths)?;
        let mut best: Option<(usize, TyId)> = None;
        for m in self.cx.union_members(u)? {
            let Some(e) = self.cx.ty.array_elem(m) else {
                continue;
            };
            if !self.all_fit(elems, &paths, e) {
                continue;
            }
            let of = self.members_of(e);
            if of.len() < 2 {
                return None;
            }
            if best.is_none_or(|(n, _)| of.len() < n) {
                best = Some((of.len(), m));
            }
        }
        // A literal without arrays in it may be one of a member's own type.
        best.filter(|(n, _)| nested || *n > kinds).map(|(_, m)| m)
    }

    /// Into `out`, the types of the expressions that are no literals among `elems` and the arrays
    /// in them, by place; `None` when the type of one isn't known here. A call or an operator is
    /// checked for its type, unless it has an array, an object or a function in it: those would be
    /// checked again at each level around them.
    fn paths_in(&mut self, elems: &[ast::Expr], out: &mut Vec<(Span, TyId)>) -> Option<()> {
        for e in elems {
            match &e.kind {
                ast::ExprKind::Array(es) => self.paths_in(es, out)?,
                ast::ExprKind::Lit(ast::Lit::Null) => {}
                _ if literal_of(e).is_some() || is_undefined(e) => {}
                _ => {
                    let known = self.peek_ty(e);
                    let checked = || HasParts::none_in(e).then(|| self.trial_type(e)).flatten();
                    out.push((e.span, known.or_else(checked)?));
                }
            }
        }
        Some(())
    }

    /// Is each of `elems` a value of type `t`?
    fn all_fit(&mut self, elems: &[ast::Expr], paths: &[(Span, TyId)], t: TyId) -> bool {
        let nothing = self.cx.ty.nothing_of(t);
        let members = self.members_of(t);
        elems.iter().all(|e| match &e.kind {
            ast::ExprKind::Array(es) => members
                .iter()
                .any(|&m| (self.cx.ty.array_elem(m)).is_some_and(|of| self.all_fit(es, paths, of))),
            ast::ExprKind::Lit(ast::Lit::Null) => nothing.is_some_and(|n| n.has_null()),
            _ if is_undefined(e) => nothing.is_some_and(|n| n.has_undefined()),
            _ => match (literal_of(e), paths.iter().find(|(at, _)| *at == e.span)) {
                (Some(l), _) => members.iter().any(|&m| self.literal_is(&l, m)),
                (None, Some(&(_, of))) => (self.members_of(of).iter()).all(|m| members.contains(m)),
                (None, None) => false,
            },
        })
    }

    /// The members of `t` but `null` and `undefined`: itself, when it is no union.
    fn members_of(&mut self, t: TyId) -> Vec<TyId> {
        let t = self.cx.ty.opt_payload(t).unwrap_or(t);
        self.cx.union_members(t).unwrap_or_else(|| vec![t])
    }

    /// Is literal `l` a value of type `t`: a `string`, number or `boolean`, or that literal type?
    fn literal_is(&self, l: &ast::SignedLit, t: TyId) -> bool {
        match (self.cx.ty.kind(t), &l.lit) {
            (TyKind::Str, ast::Lit::Str(_)) | (TyKind::Bool, ast::Lit::Bool(_)) => true,
            (TyKind::Float(_), ast::Lit::Int { .. } | ast::Lit::Float { .. }) => true,
            (TyKind::Int(_), ast::Lit::Int { .. }) => true,
            _ => (self.cx.lit_value(t)).is_some_and(|v| lit_matches(&v, l)),
        }
    }
}

/// How many of `string`, numbers and `boolean` literals `elems` has.
fn literal_kinds(elems: &[ast::Expr]) -> usize {
    let lits: Vec<ast::SignedLit> = elems.iter().filter_map(literal_of).collect();
    let has = |is: fn(&ast::Lit) -> bool| usize::from(lits.iter().any(|l| is(&l.lit)));
    has(|l| matches!(l, ast::Lit::Str(_)))
        + has(|l| matches!(l, ast::Lit::Int { .. } | ast::Lit::Float { .. }))
        + has(|l| matches!(l, ast::Lit::Bool(_)))
}

/// Has an expression an array, an object or a function in it?
struct HasParts(bool);

impl HasParts {
    fn none_in(e: &ast::Expr) -> bool {
        let mut v = HasParts(false);
        walk_expr(e, &mut v);
        !v.0
    }
}

impl<'a> Visit<'a> for HasParts {
    fn expr(&mut self, e: &'a ast::Expr) {
        use ast::ExprKind as A;
        self.0 |= matches!(
            e.kind,
            A::Array(_)
                | A::NumArray(_)
                | A::Object(_)
                | A::StructLit { .. }
                | A::Arrow { .. }
                | A::Function(_)
        );
    }
}
