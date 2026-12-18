//! A `string` or `boolean` value converted into a union that has literal members of its type as
//! well as the type itself (`string | "a" | "b"`, `boolean | "x" | true`; TypeScript reduces
//! both to the wider type): the value goes to the literal member it equals, and only a value equal
//! to none of them to the `string` / `boolean` member (#5045). A union value is compared by its
//! member (`v === "b"` tests the `"b"` member, `switch` and narrowing likewise, `includes` and
//! union equality by tag), so a `"b"` held by the `string` member would equal nothing.

use crate::body::places::is_place;
use crate::body::{FnCx, LocalKind};
use crate::hir::{self, ExprKind as H, LitValue, TyId, UseMode};

use super::union_coerce::outer_mode;

impl FnCx<'_, '_> {
    /// `c`, a value of member `v` of union `exp` (`targets`: its members), as `exp`: the
    /// literal member it equals when member `v` is `string` or `boolean` and `exp` has literal
    /// members of that type (module docs), else member `v`.
    pub(super) fn member_variant(
        &mut self,
        v: usize,
        c: hir::Expr,
        exp: TyId,
        targets: &[TyId],
    ) -> hir::Expr {
        let Some((def, args)) = self.cx.union_def(exp) else {
            return self.error_expr(c.span);
        };
        let base = targets[v];
        let (str_, bool_) = (self.cx.ty.str_, self.cx.ty.bool_);
        let lits: Vec<(u32, TyId, LitValue)> = match base == str_ || base == bool_ {
            true => (targets.iter().enumerate())
                .filter_map(|(i, &m)| match self.cx.lit_value(m)? {
                    l @ LitValue::Str(_) if base == str_ => Some((i as u32, m, l)),
                    l @ LitValue::Bool(_) if base == bool_ => Some((i as u32, m, l)),
                    _ => None,
                })
                .collect(),
            false => vec![],
        };
        if lits.is_empty() || c.ty != base {
            return self.union_variant(def, &args, v as u32, c, exp);
        }
        let span = c.span;
        // A constant goes to its member here.
        let constant = match &c.kind {
            H::Lit(hir::Lit::Str(s)) => Some(LitValue::Str(s.clone())),
            H::Lit(hir::Lit::Bool(b)) => Some(LitValue::Bool(*b)),
            _ => None,
        };
        if let Some(k) = constant {
            return match lits.iter().find(|(_, _, l)| *l == k) {
                Some(&(w, m, _)) => {
                    let value = self.lit_const(m, span);
                    self.union_variant(def, &args, w, value, exp)
                }
                None => self.union_variant(def, &args, v as u32, c, exp),
            };
        }
        let copy = self.cx.is_copy(base);
        // A variable keeps its value: the test reads a share of it.
        let init = match !copy && is_place(&c) && outer_mode(&c) != Some(UseMode::Move) {
            true => self.share_if_place(c),
            false => c,
        };
        let tmp = self.new_local("<literal>", base, false, span, LocalKind::Temp);
        let (read, take) = match copy {
            true => (UseMode::Copy, UseMode::Copy),
            false => (UseMode::Borrow, UseMode::Move),
        };
        let rest = self.mk(H::Local(tmp, take), base, span);
        let mut result = self.union_variant(def, &args, v as u32, rest, exp);
        for (w, m, l) in lits.into_iter().rev() {
            let lhs = self.mk(H::Local(tmp, read), base, span);
            let rhs = match l {
                LitValue::Str(s) => self.str_lit(&s, span),
                LitValue::Bool(b) => self.mk(H::Lit(hir::Lit::Bool(b)), bool_, span),
                _ => unreachable!("ICE: a string or boolean literal member"),
            };
            let kind = H::Binary {
                op: hir::BinOp::Eq,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
            let cond = self.mk(kind, bool_, span);
            let value = self.lit_const(m, span);
            let then = self.union_variant(def, &args, w, value, exp);
            let kind = H::If {
                cond: Box::new(cond),
                then: Box::new(then),
                els: Box::new(result),
            };
            result = self.mk(kind, exp, span);
        }
        let block = hir::Block {
            stmts: vec![hir::Stmt {
                kind: hir::StmtKind::Let {
                    local: tmp,
                    init: Some(init),
                },
                span,
            }],
            value: Some(Box::new(result)),
            span,
        };
        self.mk(H::Block(block), exp, span)
    }
}
