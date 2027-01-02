//! Values of `T["k"]`, the type of a field of a type parameter bounded by a type with fields
//! (`id: T["id"]`, `T extends { id: string | number }`; #5916): used as the field's type at the
//! bound where TypeScript reads the type's constraint, and made by a read of that field
//! (`const k: T["kind"] = x.kind`).

use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir::{self, Callee, DefId, ExprKind as H, TyId, TyKind, TyOp};

/// What `T["k"]` names: the type parameter, and the field of its bound (the interface made of it
/// or named by it, the slot of its getter and its type).
struct BoundMember {
    param: TyId,
    iface: DefId,
    slot: usize,
    ty: TyId,
}

impl FnCx<'_, '_> {
    /// The field of a type parameter's bound that the deferred type `t` is the type of, where
    /// every value of it is a primitive: an object would be seen through the bound's type.
    fn named_member(&mut self, t: TyId) -> Option<BoundMember> {
        let (form, params, args) = match self.cx.ty.kind(t) {
            TyKind::Op(TyOp::Inline(i), args) => {
                let (form, params) = self.cx.type_level.inline.written(*i);
                (form, params, args)
            }
            TyKind::Op(TyOp::Alias(a), args) => {
                let info = &self.cx.aliases[*a as usize];
                let own = info.decl.generics.iter().map(|g| g.name.name.clone());
                let params: Vec<String> = info.outer.iter().cloned().chain(own).collect();
                (&info.decl.ty, params, args)
            }
            _ => return None,
        };
        let ast::TypeExprKind::Indexed { object, key } = &form.kind else {
            return None;
        };
        let (ast::TypeExprKind::Named { path, args: none }, ast::TypeExprKind::Literal(key)) =
            (&object.kind, &key.kind)
        else {
            return None;
        };
        let ([p], true, ast::Lit::Str(name)) = (&path[..], none.is_empty(), &key.lit) else {
            return None;
        };
        let at = params.iter().position(|q| *q == p.name)?;
        let (param, name) = (*args.get(at)?, name.clone());
        if !matches!(self.cx.ty.kind(param), TyKind::Param(_)) {
            return None;
        }
        let f = self.iface_field_of(param, &name)?;
        if self.cx.has_type_params(f.ty) || !self.is_primitive(f.ty) {
            return None;
        }
        Some(BoundMember {
            param,
            slot: self.cx.iface(f.iface).map_or(0, |i| i.methods.len()) + f.index,
            iface: f.iface,
            ty: f.ty,
        })
    }

    /// A value of `T["k"]` where the field's type at `T`'s bound, or one that takes it, is
    /// expected: the value through an `any`, as [`Self::generic_key_string`] converts a key.
    /// `Err(h)` for any other.
    pub(in crate::body::expr) fn bound_member_value(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        if self.cx.dynamic(exp).is_some() || self.cx.has_type_params(exp) {
            return Err(h);
        }
        let Some(m) = self.named_member(h.ty) else {
            return Err(h);
        };
        let v = self.as_bound_member(h.clone(), &m)?;
        match v.ty == exp {
            true => Ok(v),
            false => self.try_coerce(v, exp).map_err(|_| h),
        }
    }

    fn as_bound_member(&mut self, h: hir::Expr, m: &BoundMember) -> Result<hir::Expr, hir::Expr> {
        let span = h.span;
        let boxed = self.generic_as_any(h)?;
        Ok(self.intrinsic(hir::Intrinsic::AnyTo, vec![boxed], m.ty, span))
    }

    /// The operands of a comparison, one of them a `T["k"]` beside another type: that one as the
    /// field's type at `T`'s bound.
    pub(in crate::body::expr) fn bound_member_operands(
        &mut self,
        op: ast::BinaryOp,
        l: hir::Expr,
        r: hir::Expr,
    ) -> (hir::Expr, hir::Expr) {
        if l.ty == r.ty || !super::super::ops::is_comparison(op) {
            return (l, r);
        }
        let mut side = |h: hir::Expr| match self.named_member(h.ty) {
            Some(m) => self.as_bound_member(h, &m).unwrap_or_else(|h| h),
            None => h,
        };
        (side(l), side(r))
    }

    /// A read of field `k` of a value of type parameter `T` where `T["k"]` is expected: the
    /// getter gives it as the bound's type, and it is one of the type argument's.
    pub(in crate::body::expr) fn read_as_bound_member(
        &mut self,
        h: hir::Expr,
        exp: TyId,
    ) -> Result<hir::Expr, hir::Expr> {
        let H::Call { callee, args } = &h.kind else {
            return Err(h);
        };
        let (Callee::ParamMethod { iface, slot, .. }, [obj]) = (callee, &args[..]) else {
            return Err(h);
        };
        let (iface, slot, obj) = (*iface, *slot as usize, obj.ty);
        let reads = |m: &BoundMember| (m.param, m.iface, m.slot) == (obj, iface, slot);
        if !self.named_member(exp).is_some_and(|m| reads(&m)) {
            return Err(h);
        }
        let Some(any) = self.any_ty() else {
            return Err(h);
        };
        let span = h.span;
        let boxed = self.box_dynamic(h, any)?;
        Ok(self.intrinsic(hir::Intrinsic::AnyTo, vec![boxed], exp, span))
    }
}
