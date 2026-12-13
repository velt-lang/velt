//! The parameter types an object literal's method writes, implementing an interface's: linked
//! to the interface's, so the errors their promises reject with are one set
//! (`throws::written_params`), or the literal is refused where they can't be.

use velt_common::Diagnostic;
use velt_syntax::ast;

use crate::body::FnCx;
use crate::defs::ParamSig;

impl FnCx<'_, '_> {
    /// Links each parameter type written in the arrow `v` (a literal's method) to the
    /// interface's parameter `iface` it implements; false, after reporting it, where one can't
    /// be paired (written through a type of another shape): the interface's callers' errors
    /// would not reach it.
    pub(super) fn link_literal_params(
        &mut self,
        iface: &[ParamSig],
        v: Option<&ast::Expr>,
        (iname, method): (&str, &str),
    ) -> bool {
        let Some(ast::ExprKind::Arrow { params, .. }) = v.map(|v| &v.kind) else {
            return true;
        };
        let mut ok = true;
        for (ip, ap) in iface.iter().zip(params) {
            if ap.ty.is_none() || self.cx.link_written_params(ip.span, ap.name.span) {
                continue;
            }
            ok = false;
            self.cx.error(
                Diagnostic::error(
                    format!("the type of parameter `{}` doesn't match `{iname}.{method}`'s where a promise or a function's errors are inferred", ap.name.name),
                    ap.name.span,
                )
                .with_note(format!("write the parameter's type as `{iname}.{method}` writes it, or leave it out (`({}) => …`): the errors stored into the interface's type must reach this one", ap.name.name)),
            );
        }
        ok
    }
}
