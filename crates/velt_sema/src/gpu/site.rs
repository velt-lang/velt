//! A call of `gpuCode`: its first argument is the name of a marked function, and it becomes a call
//! of velt/gpu's `gpuCodeOf` with its number, which [`super::fill`] replaces by the printed text.
//! The function is not a value there: one that is may be called from anywhere, with one array for
//! two parameters, and what it does would be checked for that.

use velt_common::{std_hook, Diagnostic, Label, Span};
use velt_syntax::ast;

use crate::body::FnCx;
use crate::ctx::Item;
use crate::defs::DefInfo;
use crate::hir::{self, Callee, DefId, ExprKind as H, FloatTy, TyId, TyKind};

impl FnCx<'_, '_> {
    /// `gpuCode<…>(args)`, `code` being velt/gpu's `gpuCode`.
    pub(crate) fn gpu_code_call(
        &mut self,
        code: DefId,
        type_args: &[ast::TypeExpr],
        args: &[ast::Expr],
        span: Span,
    ) -> hir::Expr {
        if let Some(t) = type_args.first() {
            self.cx.err(
                "`gpuCode` takes its type from the function: leave the type argument out",
                t.span,
            );
            return self.error_expr(span);
        }
        let (f, target) = match args {
            [f] => (f, None),
            [f, target] => (f, Some(target)),
            _ => {
                let msg = "`gpuCode` takes the name of a `@gpu` function and the target's name";
                self.cx.err(msg, span);
                return self.error_expr(span);
            }
        };
        let wgsl =
            |t: &ast::Expr| matches!(&t.kind, ast::ExprKind::Lit(ast::Lit::Str(s)) if s == "wgsl");
        if let Some(t) = target.filter(|t| !wgsl(t)) {
            let d = Diagnostic::error("`gpuCode`'s target is written `\"wgsl\"`", t.span)
                .with_note("the code is made while compiling, so the target must be known then");
            self.cx.error(d);
            return self.error_expr(span);
        }
        let Some(def) = self.marked(f) else {
            return self.error_expr(span);
        };
        let Some(Item::Def(made)) = self.cx.std_def(std_hook!(gpu_code_of)) else {
            self.cx
                .err("ICE: velt/gpu's `gpuCodeOf` is not loaded", span);
            return self.error_expr(span);
        };
        let params = self.cx.fn_info(def).params.iter().map(|p| p.ty).collect();
        let ret = crate::body::returns::ret_of(self.cx, def, f.span);
        let fn_ty = self.fn_value_type(def, params, ret, false);
        let ty = self.cx.fn_info(code).ret;
        let ty = self.cx.subst(ty, &[fn_ty]);
        self.cx.gpu.calls.push(def);
        let number = (self.cx.gpu.calls.len() - 1).to_string();
        let str_ty = self.cx.ty.str_;
        let strings = self.cx.ty.intern(TyKind::Array(str_ty));
        let args = vec![
            self.mk(H::Lit(hir::Lit::Str(number)), str_ty, span),
            self.mk(H::ArrayLit(vec![]), strings, span),
        ];
        let callee = Callee::Def(made, vec![fn_ty]);
        self.mk(H::Call { callee, args }, ty, span)
    }

    /// Reports function `d` used as a value when it is `gpuCode`; true when it is.
    pub(crate) fn gpu_code_value(&mut self, d: DefId, span: Span) -> bool {
        let is_code = self.cx.gpu.code == Some(d);
        if is_code {
            self.cx.error(
                Diagnostic::error("`gpuCode` can't be used as a value", span).with_note(
                    "the code is made while compiling, for the function each call names: call it directly",
                ),
            );
        }
        is_code
    }

    /// `d`, the error that `found` is an `f64` where an `f32` is `expected`, in a program with
    /// `@gpu` functions: with the constants in `found` that would be an `f32` if they said so.
    pub(crate) fn gpu_number_note(
        &self,
        expected: TyId,
        found: &hir::Expr,
        mut d: Diagnostic,
    ) -> Diagnostic {
        let float = |t: TyId, f: FloatTy| matches!(self.cx.ty.kind(t), TyKind::Float(x) if *x == f);
        if self.cx.gpu.marked.is_empty()
            || !float(expected, FloatTy::F32)
            || !float(found.ty, FloatTy::F64)
        {
            return d;
        }
        let mut told: Vec<Span> = vec![];
        crate::visit_ref::exprs_in(found, &mut |e| {
            let (name, at) = match &e.kind {
                H::Local(l, _) if float(e.ty, FloatTy::F64) => {
                    let local = &self.f.locals[l.0 as usize];
                    (&local.name, local.span)
                }
                H::Global(g) if float(e.ty, FloatTy::F64) => match self.cx.info.get(g.0 as usize) {
                    Some(DefInfo::Global(g)) => (&g.name, g.span),
                    _ => return,
                },
                _ => return,
            };
            if !told.contains(&at) && !name.starts_with(['<', '#']) {
                told.push(at);
                let label = format!(
                    "`{name}` is a `number`, an `f64`: for an `f32` write `{name}: f32 = …`"
                );
                d.labels.push(Label {
                    span: at,
                    message: label,
                });
            }
        });
        d
    }

    /// The marked function `f` names, or an error.
    fn marked(&mut self, f: &ast::Expr) -> Option<DefId> {
        let def = crate::decorators::path_of(f).and_then(|path| {
            let (first, last) = (path.first()?, path.last()?);
            // A variable of the name hides the function.
            if self.lookup_local(&first.name, first.span).is_some() {
                return None;
            }
            match self.cx.lookup_path_at(self.module, &path, last.span) {
                Some(Item::Def(d)) if self.cx.try_fn(d).is_some() => Some(d),
                _ => None,
            }
        });
        if def.is_some_and(|d| self.cx.gpu.marked.contains(&d)) {
            return def;
        }
        let d = match def {
            Some(d) => {
                let f_info = self.cx.fn_info(d);
                let name = hir::declared_fn_name(&f_info.name).to_string();
                let declared = f_info.name_span;
                Diagnostic::error(format!("`{name}` isn't marked `@gpu`"), f.span)
                    .with_label(declared, "write `@gpu` before it")
            }
            None => Diagnostic::error(
                "`gpuCode` takes the name of a function marked `@gpu`",
                f.span,
            )
            .with_note(
                "its code is made while compiling, so which function it is must be known then",
            ),
        };
        self.cx.error(d);
        None
    }
}
