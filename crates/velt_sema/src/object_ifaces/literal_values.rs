//! Values of literal types (`"a"`, `1 | 2`) that go through `any` in an object type's
//! implementation of an interface (`crate::object_call_on`): one holds no string or number of its
//! own, so it goes in as the constant its type says.

use crate::ctx::Ctx;
use crate::hir::{self, Callee, DefId, ExprKind as H, Intrinsic, TyId, TyKind};
use crate::object_call_on::set_borrow;

/// The constants of a literal type, or of the members of a union of them, and that union.
pub(crate) type Lits = (Option<DefId>, Vec<hir::Expr>);

impl Ctx<'_> {
    /// The string, number or boolean each member of `t`, a literal type or a union of them
    /// ([`Self::literal_only`]), goes into an `any` as.
    pub(crate) fn lits_boxed(&mut self, t: TyId) -> Option<Lits> {
        if !self.literal_only(t) {
            return None;
        }
        let members = self.union_members(t).unwrap_or_else(|| vec![t]);
        let lits = members.iter().filter_map(|&m| self.lit_value(m));
        let lits: Vec<hir::LitValue> = lits.collect();
        let consts = lits.iter().map(|l| self.lit_expr(l)).collect();
        Some((self.union_def(t).map(|u| u.0), consts))
    }

    /// The constant `l`, of its base type.
    fn lit_expr(&mut self, l: &hir::LitValue) -> hir::Expr {
        use hir::{Lit, LitValue as V};
        let ty = self.lit_base(l);
        let (lit, negative) = match l {
            V::Str(s) => (Lit::Str(s.clone()), false),
            V::Bool(b) => (Lit::Bool(*b), false),
            V::Int(_, n) => (Lit::Int(velt_common::U128::new(n.unsigned_abs())), *n < 0),
            V::Float(_, bits) => {
                let f = f64::from_bits(*bits);
                (Lit::Float(f.abs()), f.is_sign_negative())
            }
        };
        let span = velt_common::Span::DUMMY;
        let kind = H::Lit(lit);
        let e = hir::Expr { kind, ty, span };
        if !negative {
            return e;
        }
        let kind = H::Unary {
            op: hir::UnOp::Neg,
            expr: Box::new(e),
        };
        hir::Expr { kind, ty, span }
    }

    /// Is `t` a literal type (`"a"`, `1`) or a union of them? A value of one goes into an `any` as
    /// the string, number or boolean it is, and one that comes out is compared with them.
    pub(crate) fn literal_only(&self, t: TyId) -> bool {
        if self.lit_value(t).is_some() {
            return true;
        }
        let TyKind::Adt(d, _) = self.ty.kind(t) else {
            return false;
        };
        self.enum_info(*d).is_some_and(|e| {
            e.is_union
                && (e.variants.iter()).all(|v| {
                    v.payload
                        .first()
                        .is_some_and(|&p| self.lit_value(p).is_some())
                })
        })
    }
}

/// `e`, a union of literal types, as the `any` of the constant `lits` has for its member.
pub(crate) fn lits_match(
    mut e: hir::Expr,
    def: DefId,
    lits: &[hir::Expr],
    to_dyn: impl Fn(hir::Expr) -> hir::Expr,
) -> hir::Expr {
    // Looked at where it is.
    while let H::Call {
        callee: Callee::Intrinsic(Intrinsic::Share),
        args,
    } = &mut e.kind
    {
        e = args.remove(0);
    }
    let (ty, span) = (e.ty, e.span);
    let any = to_dyn(lits[0].clone()).ty;
    let arms = (0u32..).zip(lits).map(|(i, l)| hir::Arm {
        pat: hir::Pat {
            kind: hir::PatKind::Variant {
                def,
                variant: i,
                args: vec![hir::Pat {
                    kind: hir::PatKind::Wildcard,
                    ty: l.ty,
                    span,
                }],
            },
            ty,
            span,
        },
        guard: None,
        body: to_dyn(l.clone()),
    });
    let kind = H::Match {
        arms: arms.collect(),
        scrutinee: Box::new(set_borrow(e)),
    };
    hir::Expr {
        kind,
        ty: any,
        span,
    }
}
