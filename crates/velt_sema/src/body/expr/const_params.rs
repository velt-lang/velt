//! `const` type parameters (`function f<const K>(k: K)`, TypeScript 5.0, #6287): a literal a call
//! passes for `K` is typed as if written with `as const`, so `f(["user", { id: 7 }])` gives `K` a
//! tuple. As TypeScript does, only for literals written in the call: the argument itself, an
//! element or a property whose type is `K`, either side of a `?:`, and the result an arrow gives. A
//! variable keeps its type.
//!
//! As a mixed array `as const` is, it is made only in the checks that follow the others of a
//! program with errors, for the calls whose arguments those are about (`Ctx::const_tuple_at`).

use velt_common::Span;
use velt_syntax::ast::{self, ExprKind as E};

use super::callable::Callable;
use crate::body::FnCx;
use crate::hir::{TyId, TyKind};

impl FnCx<'_, '_> {
    /// The arguments `args` of a call of `c` with the literals for its `const` type parameters
    /// `as const`; `None` when there are none.
    pub(super) fn const_args(
        &mut self,
        c: &Callable,
        args: &[ast::Expr],
    ) -> Option<Vec<ast::Expr>> {
        if c.consts.is_empty() {
            return None;
        }
        let mut made = vec![];
        let mut now = false;
        for (i, a) in args.iter().enumerate() {
            let rest = c.rest && i + 1 >= c.params.len();
            // Which parameter takes what follows a spread is not known here.
            if !rest && matches!(a.kind, E::Spread(_)) {
                break;
            }
            let at = if rest { c.params.len() - 1 } else { i };
            let Some(p) = c.params.get(at) else {
                break;
            };
            let of = match *self.cx.ty.kind(p.ty) {
                TyKind::Array(el) if rest => el,
                _ => p.ty,
            };
            let m = self.as_const_for(a, of, &c.consts);
            now |= m.is_some() && self.cx.const_tuple_at(a.span);
            made.push(m);
        }
        if !now {
            return None;
        }
        let mut out = args.to_vec();
        for (a, m) in out.iter_mut().zip(made) {
            if let Some(m) = m {
                *a = m;
            }
        }
        Some(out)
    }

    /// `e`, of declared type `t`, with the literals in it for a slot of `consts` `as const`.
    fn as_const_for(&mut self, e: &ast::Expr, t: TyId, consts: &[bool]) -> Option<ast::Expr> {
        let t = self.cx.ty.core(t).unwrap_or(t);
        // `K | false`: the literal is a `K`.
        if let Some(ms) = self.cx.union_members(t) {
            return ms.into_iter().find_map(|m| self.as_const_for(e, m, consts));
        }
        let kind = self.cx.ty.kind(t).clone();
        let made = match (&e.kind, kind) {
            (E::Paren(x), _) => E::Paren(Box::new(self.as_const_for(x, t, consts)?)),
            (E::Cond { cond, then, els }, _) => {
                let (a, b) = (
                    self.as_const_for(then, t, consts),
                    self.as_const_for(els, t, consts),
                );
                if a.is_none() && b.is_none() {
                    return None;
                }
                E::Cond {
                    cond: cond.clone(),
                    then: a.map_or_else(|| then.clone(), Box::new),
                    els: b.map_or_else(|| els.clone(), Box::new),
                }
            }
            (_, TyKind::Param(i)) => {
                if !consts.get(i as usize).is_some_and(|c| *c) {
                    return None;
                }
                E::Cast {
                    expr: Box::new(e.clone()),
                    ty: Box::new(const_type(e)?),
                }
            }
            (E::Array(xs), TyKind::Array(el)) => {
                E::Array(self.each_as_const(xs, |_| Some(el), consts)?)
            }
            (E::Array(xs), TyKind::Tuple(ts)) => {
                E::Array(self.each_as_const(xs, |i| ts.get(i).copied(), consts)?)
            }
            (E::Object(props), TyKind::Adt(d, targs)) => {
                let fields: Vec<(String, TyId)> = (self.cx.adt(d)?.fields.iter())
                    .map(|f| (f.name.clone(), f.ty))
                    .collect();
                let mut props = props.clone();
                let mut any = false;
                for p in &mut props {
                    let ast::ObjectProp::KeyValue(name, v) = p else {
                        continue;
                    };
                    let Some(&(_, ty)) = fields.iter().find(|f| f.0 == name.name) else {
                        continue;
                    };
                    let ty = self.cx.subst(ty, &targs);
                    if let Some(m) = self.as_const_for(v, ty, consts) {
                        *v = m;
                        any = true;
                    }
                }
                any.then_some(E::Object(props))?
            }
            (E::Arrow { body, .. }, TyKind::FnPtr { ret, .. }) => {
                let ast::ArrowBody::Expr(b) = body else {
                    return None;
                };
                let ret = self.cx.ty.promise_payload(ret).unwrap_or(ret);
                let b = self.as_const_for(b, ret, consts)?;
                let mut kind = e.kind.clone();
                if let E::Arrow { body, .. } = &mut kind {
                    *body = ast::ArrowBody::Expr(Box::new(b));
                }
                kind
            }
            _ => return None,
        };
        Some(ast::Expr {
            kind: made,
            ..e.clone()
        })
    }

    /// [`Self::as_const_for`] of each of `xs`, of the type `of` gives for its place.
    fn each_as_const(
        &mut self,
        xs: &[ast::Expr],
        of: impl Fn(usize) -> Option<TyId>,
        consts: &[bool],
    ) -> Option<Vec<ast::Expr>> {
        let mut out = xs.to_vec();
        let mut any = false;
        for (i, x) in out.iter_mut().enumerate() {
            if let Some(m) = of(i).and_then(|t| self.as_const_for(x, t, consts)) {
                *x = m;
                any = true;
            }
        }
        any.then_some(out)
    }
}

/// What the literal `e` is cast to: `const` for an array or an object, its own type for a string,
/// a number or a boolean. `None` for any other expression.
fn const_type(e: &ast::Expr) -> Option<ast::TypeExpr> {
    let at = |kind, span: Span| ast::TypeExpr { kind, span };
    let literal = |lit: &ast::Lit, negative| {
        let plain = matches!(
            lit,
            ast::Lit::Str(_)
                | ast::Lit::Bool(_)
                | ast::Lit::Int { suffix: None, .. }
                | ast::Lit::Float { suffix: None, .. }
        );
        plain.then(|| {
            let lit = lit.clone();
            at(
                ast::TypeExprKind::Literal(ast::SignedLit { lit, negative }),
                e.span,
            )
        })
    };
    match &e.kind {
        E::Array(_) | E::Object(_) => {
            let name = ast::Ident {
                name: "const".into(),
                span: e.span,
            };
            let kind = ast::TypeExprKind::Named {
                path: vec![name],
                args: vec![],
            };
            Some(at(kind, e.span))
        }
        E::Lit(lit) => literal(lit, false),
        E::Unary {
            op: ast::UnaryOp::Neg,
            expr,
        } => match &expr.kind {
            E::Lit(lit @ (ast::Lit::Int { .. } | ast::Lit::Float { .. })) => literal(lit, true),
            _ => None,
        },
        _ => None,
    }
}
