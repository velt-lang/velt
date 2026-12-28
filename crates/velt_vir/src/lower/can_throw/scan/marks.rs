//! The operations of std's that velt_sema marks as ones that may throw, whatever the type, and what
//! lowering leaves out for a class.

use velt_sema::hir::{Callee, Def, Expr, ExprKind as E, Intrinsic as I, Mentions, TyId, TyKind};

use super::{record_views, Scan, Source};

impl Scan<'_, '_> {
    /// Is it a call of one of std's functions whose own body has what throws, by the type it is given:
    /// `JSON.stringify` (generated.rs)? Or an operation on a record of a type no view has
    /// (record_views.rs)? velt_sema marks each in a program that has one that may throw.
    pub(super) fn says_itself(&self, callee: &Callee, args: &[Expr]) -> bool {
        let Callee::Def(d, _) = callee else {
            return false;
        };
        let Def::Fn(f) = self.p.def(*d) else {
            return false;
        };
        use velt_common::std_hooks::{is_json_fault, is_text_fault};
        if is_text_fault(&f.name) {
            return is_json_fault(&f.name);
        }
        velt_sema::record_traps::record_method(&f.name).is_some()
            && (self.records.zip(args.first()))
                .is_some_and(|(v, r)| record_views::never(self.p, v, r.ty))
    }

    /// Is `cond` a `!isExactClass(x)` of a class nothing extends, which lowering leaves out with what it
    /// guards (`FnLower::const_cond`)?
    pub(super) fn never_extended(&self, cond: &Expr) -> bool {
        let E::Unary {
            op: velt_sema::hir::UnOp::Not,
            expr,
        } = &cond.kind
        else {
            return false;
        };
        let E::Call {
            callee: Callee::Intrinsic(I::IsExactClass),
            args,
        } = &expr.kind
        else {
            return false;
        };
        let class = |t: TyId| match self.p.types.kind(t) {
            TyKind::Adt(d, _) => Some(*d),
            _ => None,
        };
        let Some(d) = args.first().and_then(|x| class(x.ty)) else {
            return false;
        };
        let extends = |a: &Def| matches!(a, Def::Adt(a) if a.base.and_then(class) == Some(d));
        !self.p.defs.iter().any(extends)
    }

    /// What the operation `e` on a record that velt_sema marks throws, where the record is of a type
    /// parameter's values: as each instance says.
    pub(super) fn record_marked(&self, e: &Expr) -> Option<Source> {
        let E::Call {
            callee: Callee::Def(d, _),
            args,
        } = &e.kind
        else {
            return None;
        };
        let Def::Fn(f) = self.p.def(*d) else {
            return None;
        };
        velt_sema::record_traps::record_method(&f.name)?;
        let r = args.first()?;
        let own = self.p.types.may_mention(r.ty, Mentions::PARAM)
            && record_views::record_value(|d| self.p.def(d), &self.p.types, r.ty).is_some();
        (self.records.is_some() && own).then_some(Source::Refused(r.ty))
    }
}
