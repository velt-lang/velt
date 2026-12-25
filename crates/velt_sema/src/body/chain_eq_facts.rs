//! What a comparison of an optional chain says (`p?.kind === "op"`, `m?.size !== undefined`): a
//! chain that stops at a `?.` gives `undefined`, so where it is found to give something else, the
//! object of each `?.` has a value, and what the comparison says of the plain read (`p.kind ===
//! "op"`) holds.

use velt_syntax::ast;

use super::expr::in_optional_chain;
use super::narrow::{nothing_word, Fact};
use super::FnCx;

impl FnCx<'_, '_> {
    /// Facts of `lhs == rhs` (true / false) where one side is an optional chain and the other
    /// says whether it stopped; `None` for any other comparison.
    pub(super) fn chain_eq_facts(
        &mut self,
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        strict: bool,
    ) -> Option<(Vec<Fact>, Vec<Fact>)> {
        let (lhs, rhs) = (strip_parens(lhs), strip_parens(rhs));
        let (chain, other) = match (in_optional_chain(lhs), in_optional_chain(rhs)) {
            (true, false) => (lhs, rhs),
            (false, true) => (rhs, lhs),
            _ => return None,
        };
        let plain = without_optional(chain);
        match nothing_word(other) {
            // It gives `null` only where it didn't stop.
            Some("null") if strict => {
                let went = self.chain_facts(chain);
                let (t, f) = self.eq_facts_under(&went, &plain, other, strict);
                Some(([went, t].concat(), if_reached(f)))
            }
            // It gives something else only where it didn't stop.
            Some(_) => {
                let went = self.chain_facts(chain);
                let (_, f) = self.eq_facts_under(&went, &plain, other, strict);
                Some((vec![], [went, f].concat()))
            }
            None if self.never_nothing(other) => {
                let mut went = self.chain_facts(chain);
                went.extend(self.truthy_facts(&plain));
                let (t, f) = self.eq_facts_under(&went, &plain, other, strict);
                Some(([went, t].concat(), if_reached(f)))
            }
            None => None,
        }
    }

    /// [`eq_facts`](Self::eq_facts) with `facts` assumed.
    fn eq_facts_under(
        &mut self,
        facts: &[Fact],
        lhs: &ast::Expr,
        rhs: &ast::Expr,
        strict: bool,
    ) -> (Vec<Fact>, Vec<Fact>) {
        self.push_scope();
        facts.iter().for_each(|f| self.narrow(f));
        let out = self.eq_facts(lhs, rhs, strict);
        self.pop_scope();
        out
    }

    /// Facts of `e instanceof ty` for an optional chain `e`, `None` for anything else.
    pub(super) fn chain_instanceof_facts(
        &mut self,
        e: &ast::Expr,
        ty: &ast::TypeExpr,
    ) -> Option<(Vec<Fact>, Vec<Fact>)> {
        let chain = strip_parens(e);
        if !in_optional_chain(chain) {
            return None;
        }
        let plain = without_optional(chain);
        let mut went = self.chain_facts(chain);
        went.extend(self.truthy_facts(&plain));
        self.push_scope();
        went.iter().for_each(|f| self.narrow(f));
        let (t, f) = self.instanceof_facts(&plain, ty);
        self.pop_scope();
        Some(([went, t].concat(), if_reached(f)))
    }

    /// In the body of `cases`, the cases of one body of a `switch` on the optional chain `disc`:
    /// what `disc === test` says for each of them (`case "op":` on `p?.kind`).
    pub(super) fn chain_case_facts(&mut self, disc: &ast::Expr, cases: &[ast::SwitchCase]) {
        if !in_optional_chain(strip_parens(disc)) {
            return;
        }
        let mut all: Option<Vec<Fact>> = None;
        for c in cases {
            // `default` takes a chain that stopped.
            let Some(test) = &c.test else {
                return;
            };
            let (t, _) = self.eq_facts(disc, test, true);
            all = Some(match all {
                Some(before) => self.join_facts(&before, &t),
                None => t,
            });
        }
        let all = all.unwrap_or_default();
        all.iter().for_each(|f| self.narrow(f));
    }

    /// Is `e`, compared with a chain, never `null` or `undefined`: a literal, or a variable, a
    /// field or an enum's member of a type without them? Not a type parameter's value, nor one
    /// of an `any` or `unknown`.
    fn never_nothing(&mut self, e: &ast::Expr) -> bool {
        let t = match &e.kind {
            ast::ExprKind::Lit(_) | ast::ExprKind::Template { .. } => return true,
            ast::ExprKind::Unary { expr, .. } => {
                return matches!(expr.kind, ast::ExprKind::Lit(_));
            }
            ast::ExprKind::Ident(_) | ast::ExprKind::This | ast::ExprKind::Member { .. } => {
                self.trial_type(e)
            }
            _ => None,
        };
        t.is_some_and(|t| {
            self.cx.ty.nothing_of(t).is_none()
                && self.cx.dynamic(t).is_none()
                && t != self.cx.ty.unit
                && !self.cx.ty.is_bottom(t)
                && !self.cx.has_type_params(t)
        })
    }
}

/// Of the facts where a comparison of the plain read fails, those that hold too where the chain
/// stopped: they are about what a read reaches once the object is known to have a value, but
/// that no member of the object's type is left.
fn if_reached(mut facts: Vec<Fact>) -> Vec<Fact> {
    facts.retain(|f| !matches!(f, Fact::Members(_, vs) if vs.is_empty()));
    facts
}

fn strip_parens(e: &ast::Expr) -> &ast::Expr {
    match &e.kind {
        ast::ExprKind::Paren(inner) => strip_parens(inner),
        _ => e,
    }
}

/// The chain `e` with each `?.` a plain link.
pub(crate) fn without_optional(e: &ast::Expr) -> ast::Expr {
    let mut e = e.clone();
    let mut cur = &mut e;
    loop {
        cur = match &mut cur.kind {
            ast::ExprKind::Member {
                object, optional, ..
            }
            | ast::ExprKind::Index {
                object, optional, ..
            } => {
                *optional = false;
                object
            }
            ast::ExprKind::Call {
                callee, optional, ..
            } => {
                *optional = false;
                callee
            }
            ast::ExprKind::NonNull(inner) => inner,
            _ => return e,
        };
    }
}
