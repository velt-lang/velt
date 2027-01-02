//! `x.step(1)` where `x`'s class has a field in the place of its base class's `step`
//! (`collect::method_fields`): the class's `step` has the base's signature, for calls through the
//! base. A call that leaves an argument out, or of a field whose function takes other parameters
//! or gives another result, calls the function with its own type, as in TypeScript.

use velt_common::Span;
use velt_syntax::ast;

use super::method::Resolved;
use crate::body::{FnCx, Want};
use crate::hir::{self, TyKind};

impl FnCx<'_, '_> {
    /// The value of field `prop` of `recv`, whose method of the name (`r`) stands for it, when the
    /// call with `args` is the function's own to take.
    pub(super) fn field_called_as_typed(
        &mut self,
        recv: &hir::Expr,
        r: &Resolved,
        prop: &ast::Ident,
        args: &[ast::Expr],
        span: Span,
    ) -> Option<hir::Expr> {
        let (Resolved::Def { def, .. } | Resolved::Virtual { def, .. }) = r else {
            return None;
        };
        self.cx.try_fn(*def).filter(|f| !f.source.is_some())?;
        // (The base method's may be inferred still.)
        crate::body::returns::ret_of(self.cx, *def, span);
        let info = self.cx.fn_info(*def);
        let class = self.cx.adt(info.owner?)?;
        let field = class.fields.iter().find(|f| f.name == prop.name)?;
        let TyKind::FnPtr {
            params, ret, rest, ..
        } = self.cx.ty.kind(field.ty)
        else {
            return None;
        };
        let whole = args.len() == params.len() && !*rest;
        if whole && params.len() == info.params.len() && *ret == info.ret {
            return None;
        }
        self.field_access(recv.clone(), prop, Want::Borrow, span)
    }
}
