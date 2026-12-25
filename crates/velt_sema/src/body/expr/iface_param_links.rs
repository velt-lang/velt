//! The parameter types an object literal's method writes, implementing an interface's: linked
//! to the interface's, so the errors their promises reject with are one set
//! (`throws::written_params`), or the literal is refused where they can't be.

use velt_common::Diagnostic;
use velt_syntax::ast;

use crate::body::FnCx;
use crate::defs::ParamSig;

impl FnCx<'_, '_> {
    /// The parameters of the arrow `v` (a literal's method) that have their types from the
    /// interface's parameters `iface`: noted before its body is checked, so what it stores from
    /// them is followed (`throws::value_origins`).
    pub(super) fn note_literal_params(&mut self, iface: &[ParamSig], v: Option<&ast::Expr>) {
        let Some(ast::ExprKind::Arrow { params, .. }) = v.map(|v| &v.kind) else {
            return;
        };
        for (ip, ap) in iface.iter().zip(params) {
            if ap.ty.is_none() {
                self.cx.note_context_param(ap.name.span, ip.span);
            }
        }
    }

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

impl FnCx<'_, '_> {
    /// Does closure `def`, made for the generic function type whose signature is `want`, take
    /// the values that type passes as they are? Each parameter type it writes is `want`'s, up
    /// to what promises in it reject with and functions in it throw, or `any` / `unknown`,
    /// which takes anything. Another type (`string` for `T`, `() => Promise<T>` for `() => T |
    /// Promise<T>`; TypeScript accepts one, as method parameters are bivariant) would read the
    /// values with another layout: reported, false.
    pub(super) fn closure_takes(
        &mut self,
        def: crate::hir::DefId,
        want: crate::hir::TyId,
        at: velt_common::Span,
    ) -> bool {
        let crate::hir::TyKind::FnPtr { params, .. } = self.cx.ty.kind(want).clone() else {
            return true;
        };
        let own: Vec<(String, crate::hir::TyId)> = (self.cx.fn_info(def).params.iter())
            .map(|p| (p.name.clone(), p.ty))
            .collect();
        for ((name, t), w) in own.into_iter().zip(params) {
            if self.cx.dynamic(t).is_some() || self.cx.same_up_to_errors(t, w, 0) {
                continue;
            }
            let (shown, wanted) = (self.cx.display(t), self.cx.display(w));
            self.cx.error(
                Diagnostic::error(
                    format!("parameter `{name}` has type `{shown}`, but this function is used as one whose callers pass a `{wanted}`"),
                    at,
                )
                .with_note("write the parameter's type as the function type writes it, or leave it out: TypeScript accepts another one, as method parameters are bivariant, but the values passed would be read with another layout"),
            );
            return false;
        }
        true
    }
}
