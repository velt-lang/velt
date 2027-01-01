//! A condition on a conditional type, decided where a function is made for its type arguments.
//!
//! TypeScript has no expression for "is this type that one". What a program writes is a value whose
//! type says it: `undefined` as `K extends keyof P ? null : undefined`, held as an `any` and compared
//! with `undefined`. At each instance that type is `null` or `undefined` alone, so the value and the
//! comparison are known, and a function that does nothing else (`hasKey<P>()`) has a known result.
//! `const_cond` takes both: the branch not taken is never lowered, and what it would have done with
//! a value (held it as an `any`, kept it in a module variable) makes nobody box that value.

use velt_sema::hir::{self, Callee, DefId, ExprKind as E, Intrinsic, LocalId, Nothing, StmtKind};
use velt_sema::hir::{TyId, TyKind};

use crate::lower::Cx;

/// The type arguments of the instance looked at, and the variables declared before.
struct Known<'a> {
    targs: &'a [TyId],
    vars: Vec<(LocalId, Nothing)>,
}

impl Cx<'_> {
    /// What the call of `d` at `targs`, without arguments, gives, where its type arguments decide
    /// it.
    pub(in crate::lower) fn known_instance(&mut self, d: DefId, targs: &[TyId]) -> Option<bool> {
        crate::lower::record::answer("known_instance", (d, targs.to_vec()), |_| {
            self.find_known_instance(d, targs)
        })
    }

    fn find_known_instance(&mut self, d: DefId, targs: &[TyId]) -> Option<bool> {
        let hir::Def::Fn(f) = self.hir.def(d) else {
            return None;
        };
        // It may be declared to throw, as a conversion of an `any` can: these don't.
        if f.is_async || f.is_generator || !f.params.is_empty() {
            return None;
        }
        // Constants, then the result.
        let (last, before) = match (&f.body.block.value, f.body.block.stmts.as_slice()) {
            (Some(v), before) => (&**v, before),
            (None, [before @ .., last]) => match &last.kind {
                StmtKind::Return(Some(v)) => (v, before),
                _ => return None,
            },
            _ => return None,
        };
        let mut known = Known {
            targs,
            vars: vec![],
        };
        for s in before {
            let StmtKind::Let {
                local,
                init: Some(init),
            } = &s.kind
            else {
                return None;
            };
            let value = self.known_nothing(init, &known)?;
            known.vars.push((*local, value));
        }
        self.known_test(last, &known)
    }

    /// What the comparison `e` of two such values gives in an instance at `targs`.
    pub(in crate::lower) fn known_comparison(
        &mut self,
        e: &hir::Expr,
        targs: &[TyId],
    ) -> Option<bool> {
        let vars = vec![];
        self.known_test(e, &Known { targs, vars })
    }

    fn known_test(&mut self, e: &hir::Expr, known: &Known) -> Option<bool> {
        match &e.kind {
            E::Unary {
                op: hir::UnOp::Not,
                expr,
            } => Some(!self.known_test(expr, known)?),
            E::Call {
                callee: Callee::Intrinsic(Intrinsic::AnyStrictEq),
                args,
            } => {
                let [a, b] = args.as_slice() else {
                    return None;
                };
                Some(self.known_nothing(a, known)? == self.known_nothing(b, known)?)
            }
            _ => None,
        }
    }

    /// Which nothing the `any` `e` holds: `null` or `undefined` written, or converted to a type
    /// that is one of them alone in this instance, which it is from then on.
    fn known_nothing(&mut self, e: &hir::Expr, known: &Known) -> Option<Nothing> {
        match &e.kind {
            E::Local(id, _) => known.vars.iter().find(|(v, _)| v == id).map(|(_, n)| *n),
            E::ToDyn { expr, .. } => {
                let written = match &expr.kind {
                    E::Lit(hir::Lit::Null) => true,
                    E::Call {
                        callee: Callee::Intrinsic(Intrinsic::AnyTo),
                        args,
                    } if args.len() == 1 => {
                        self.known_nothing(&args[0], known)?;
                        false
                    }
                    _ => return None,
                };
                let t = self.subst(expr.ty, known.targs);
                let TyKind::Option(payload, n) = self.kind(t) else {
                    return None;
                };
                let alone = written || matches!(self.kind(payload), TyKind::Never);
                (alone && n != Nothing::Both).then_some(n)
            }
            _ => None,
        }
    }
}
