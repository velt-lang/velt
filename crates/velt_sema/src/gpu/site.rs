//! A call of `gpuCode`: checked as any call, its first argument the name of a marked function; it
//! becomes a call of velt/gpu's `gpuCodeOf` with its number, which [`super::fill`] replaces by the
//! printed text.

use velt_common::{std_hook, Diagnostic, Span};

use crate::body::FnCx;
use crate::ctx::Item;
use crate::hir::{self, Callee, ExprKind as H, TyKind};

impl FnCx<'_, '_> {
    /// `call`, a checked call of `gpuCode`, as what it compiles to.
    pub(crate) fn gpu_code_call(&mut self, call: hir::Expr) -> hir::Expr {
        let span = call.span;
        let H::Call {
            callee: Callee::Def(_, type_args),
            args,
        } = call.kind
        else {
            return call;
        };
        let def = match args.first().map(|a| &a.kind) {
            Some(H::FnRef(d, _)) => Some(*d),
            _ => None,
        };
        let at = args.first().map_or(span, |a| a.span);
        let Some(def) = def.filter(|d| self.cx.gpu.marked.contains(d)) else {
            if !matches!(
                args.first().map(|a| self.cx.ty.kind(a.ty)),
                Some(TyKind::Error)
            ) {
                self.not_marked(def, at);
            }
            return self.error_expr(span);
        };
        let Some(Item::Def(made)) = self.cx.std_def(std_hook!(gpu_code_of)) else {
            self.cx
                .err("ICE: velt/gpu's `gpuCodeOf` is not loaded", span);
            return self.error_expr(span);
        };
        self.cx.gpu.calls.push(def);
        let number = (self.cx.gpu.calls.len() - 1).to_string();
        let str_ty = self.cx.ty.str_;
        let strings = self.cx.ty.intern(TyKind::Array(str_ty));
        let args = vec![
            self.mk(H::Lit(hir::Lit::Str(number)), str_ty, span),
            self.mk(H::ArrayLit(vec![]), strings, span),
        ];
        let callee = Callee::Def(made, type_args);
        self.mk(H::Call { callee, args }, call.ty, span)
    }

    fn not_marked(&mut self, def: Option<hir::DefId>, at: Span) {
        let d = match def {
            Some(d) => {
                let f = self.cx.fn_info(d);
                let (name, declared) = (f.name.clone(), f.name_span);
                let name = hir::declared_fn_name(&name).to_string();
                Diagnostic::error(format!("`{name}` isn't marked `@gpu`"), at)
                    .with_label(declared, "write `@gpu` before it")
            }
            None => Diagnostic::error("`gpuCode` takes the name of a function marked `@gpu`", at)
                .with_note(
                    "its code is made while compiling, so which function it is must be known then",
                ),
        };
        self.cx.error(d);
    }
}
