//! Calls of a function whose rest parameter is typed by a type parameter (#943).

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use super::args::Callable;
use crate::body::FnCx;
use crate::hir::{self, TyId, TyKind};

impl FnCx<'_, '_> {
    /// The arguments of a call to a function whose rest parameter is typed by a type parameter
    /// (`function all<S extends unknown[]>(...xs: S)`), as TypeScript infers it: the type
    /// parameter is the tuple of the rest arguments' types (`[number, string]` for `all(1, "a")`,
    /// `[]` for none), and they are passed as that tuple's literal. `None` for another call, or
    /// one whose rest arguments include a spread or don't check on their own (left to the
    /// array they otherwise make).
    pub(super) fn rest_param_tuple(
        &mut self,
        c: &Callable,
        args: &[ast::Expr],
        slots: &mut [Option<TyId>],
    ) -> Option<Vec<ast::Expr>> {
        self.rest_from_callback(c, args, slots);
        let at = c.params.len().checked_sub(1).filter(|_| c.rest)?;
        let TyKind::Param(k) = *self.cx.ty.kind(c.params[at].ty) else {
            return None;
        };
        let given = *slots.get(k as usize)?;
        if args.len() < at {
            return None;
        }
        let rest = &args[at..];
        // `f(...args)` with a value of a type parameter (or an array), and nothing beside it: the
        // rest is that value, whatever it is at an instantiation.
        if let [ast::Expr {
            kind: ast::ExprKind::Spread(x),
            ..
        }] = rest
        {
            let t = self.trial_type(x)?;
            if !self.is_rest_type(t) || given.is_some_and(|g| g != t) {
                return None;
            }
            *slots.get_mut(k as usize)? = Some(t);
            return Some(self.with_rest_value(&args[..at], x));
        }
        // Fixed already (by the class of a method, or written): the arguments are packed against
        // it; none are the empty tuple or array.
        if given.is_some() && !rest.is_empty() {
            return None;
        }
        if rest
            .iter()
            .any(|a| matches!(a.kind, ast::ExprKind::Spread(_)))
        {
            return None;
        }
        let mut tys = vec![];
        for a in rest {
            let t = self.trial_type(a)?;
            tys.push(self.cx.widened(t));
        }
        if given.is_none() {
            *slots.get_mut(k as usize)? = Some(self.cx.ty.intern(TyKind::Tuple(tys)));
        }
        let span = match rest {
            [] => args.last().map_or(c.params[at].span, |a| a.span),
            [first, .., last] => first.span.to(last.span),
            [one] => one.span,
        };
        let mut out = args[..at].to_vec();
        out.push(ast::Expr {
            id: ast::NodeId(u32::MAX),
            kind: ast::ExprKind::Array(rest.to_vec()),
            span,
        });
        Some(out)
    }

    /// The type parameters that are the generic rest of a callback's type (`f: (...args: A) =>
    /// R`), from the parameters the callback passed there writes: `[a: Item, b: Item[]]` for
    /// `(a: Item, b: Item[]) => …`. Other arguments of type `A` (`...args: A`, `args: A`) are then
    /// checked against it, so `[]` is an `Item[]` there and a tuple's literal a tuple.
    fn rest_from_callback(&mut self, c: &Callable, args: &[ast::Expr], slots: &mut [Option<TyId>]) {
        for (p, a) in c.params.iter().zip(args) {
            let TyKind::FnPtr {
                params, rest: true, ..
            } = self.cx.ty.kind(p.ty)
            else {
                continue;
            };
            let Some((&last, fixed)) = params.split_last() else {
                continue;
            };
            let (TyKind::Param(k), at) = (self.cx.ty.kind(last), fixed.len()) else {
                continue;
            };
            let k = *k as usize;
            if slots.get(k).is_none_or(Option::is_some) || !writes_params(a) {
                continue;
            }
            // Used elsewhere among the parameters: alone, the callback's own check infers it.
            let used = (c.params.iter()).any(|q| q.ty == last);
            if !used {
                continue;
            }
            let Some(t) = self.trial_type(a) else {
                continue;
            };
            let TyKind::FnPtr { params, rest, .. } = self.cx.ty.kind(t).clone() else {
                continue;
            };
            slots[k] = match (rest, params.get(at..)) {
                (false, Some(ps)) => Some(self.cx.ty.intern(TyKind::Tuple(ps.to_vec()))),
                (true, Some(&[r])) => Some(r),
                _ => None,
            };
        }
    }

    /// `args` of a type parameter bounded by `unknown[]` or `any[]`, as the receiver of an array
    /// method that only reads it (`args.map(show)`): an array of its elements, whatever it is at
    /// an instantiation (`Intrinsic::SpreadParam`). Any other receiver as it is.
    pub(super) fn rest_receiver(&mut self, h: hir::Expr, method: &str) -> hir::Expr {
        const READS: [&str; 22] = [
            "map",
            "forEach",
            "filter",
            "join",
            "slice",
            "some",
            "every",
            "find",
            "findIndex",
            "findLast",
            "findLastIndex",
            "includes",
            "indexOf",
            "lastIndexOf",
            "reduce",
            "reduceRight",
            "concat",
            "at",
            "flatMap",
            "entries",
            "keys",
            "values",
        ];
        let TyKind::Param(n) = self.cx.ty.kind(h.ty) else {
            return h;
        };
        let bound = self.cx.constraint_of(*n);
        let elem = bound.and_then(|b| self.cx.ty.array_elem(b));
        let Some(elem) = elem.filter(|&e| READS.contains(&method) && self.cx.dynamic(e).is_some())
        else {
            return h;
        };
        let (ty, span) = (self.cx.ty.array(elem), h.span);
        self.intrinsic(hir::Intrinsic::SpreadParam, vec![h], ty, span)
    }

    /// The arguments `args` of a call of a function value `(x: X, ...args: A) => R` in a generic
    /// body, when they are its fixed ones and a spread of an `A` (`f(x, ...args)`), the only
    /// value TypeScript takes there: the fixed ones and that value. It is one argument, whose
    /// type is what `A` is at an instantiation; lowering passes a tuple's elements each on its own
    /// (hir_encodings.md "Spreads and conversions in generic bodies").
    pub(super) fn forwarded_rest(
        &mut self,
        params: &[TyId],
        args: &[ast::Expr],
    ) -> Option<Vec<ast::Expr>> {
        let (&rest, fixed) = params.split_last()?;
        let (last, before) = args.split_last()?;
        let ast::ExprKind::Spread(x) = &last.kind else {
            return None;
        };
        if before.len() != fixed.len()
            || (before.iter()).any(|a| matches!(a.kind, ast::ExprKind::Spread(_)))
            || self.trial_type(x)? != rest
        {
            return None;
        }
        Some(self.with_rest_value(before, x))
    }

    /// Another call of such a function value: an error.
    pub(super) fn unforwarded_rest(&mut self, args: &[ast::Expr], span: Span) -> hir::Expr {
        // The spread itself is no error of its own.
        let values: Vec<ast::Expr> = (args.iter())
            .map(|a| match &a.kind {
                ast::ExprKind::Spread(x) => (**x).clone(),
                _ => a.clone(),
            })
            .collect();
        self.check_args_loose(&values);
        self.cx.error(
            Diagnostic::error(
                "a function value whose rest parameter is typed by a type parameter (`...args: A`) takes a spread of an `A` there",
                span,
            )
            .with_note("what `A` holds is known only where the function is used: pass its value on (`f(...args)`)"),
        );
        self.error_expr(span)
    }

    fn with_rest_value(&self, before: &[ast::Expr], x: &ast::Expr) -> Vec<ast::Expr> {
        let mut out = before.to_vec();
        out.push(x.clone());
        out
    }

    /// May `t` be the type of a rest parameter as it is: an array type, or a type parameter
    /// bounded by an array or a tuple type?
    pub(super) fn is_rest_type(&self, t: TyId) -> bool {
        let listed = |t: TyId| {
            self.cx.ty.array_elem(t).is_some() || matches!(self.cx.ty.kind(t), TyKind::Tuple(_))
        };
        match self.cx.ty.kind(t) {
            TyKind::Param(n) => self.cx.constraint_of(*n).is_some_and(listed),
            _ => self.cx.ty.array_elem(t).is_some(),
        }
    }
}

/// Does argument `a` say its parameters' types itself: an arrow that annotates each, or a name?
fn writes_params(a: &ast::Expr) -> bool {
    match &a.kind {
        ast::ExprKind::Paren(x) => writes_params(x),
        ast::ExprKind::Arrow { params, .. } => params.iter().all(|p| p.ty.is_some()),
        ast::ExprKind::Ident(_) | ast::ExprKind::Member { .. } => true,
        _ => false,
    }
}
