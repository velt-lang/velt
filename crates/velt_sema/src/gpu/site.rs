//! A call of `gpuCode`: its first argument is the name of a marked function, and it becomes a call
//! of velt/gpu's `gpuCodeOf` with the function and with its number, which [`super::fill`] replaces
//! by the printed text.
//!
//! The function is a value there (`GpuCode.call`), which may be called from anywhere with one array
//! for two parameters, so it is checked as if they were one. What it calls with two of its arrays
//! has to be checked so as well, or `copy(a, b)` in it would be refused ([`share_params`]).

use rustc_hash::FxHashSet;
use velt_common::{std_hook, Diagnostic, Span};
use velt_syntax::ast;

use crate::body::FnCx;
use crate::ctx::{Ctx, Item};
use crate::defs::DefInfo;
use crate::hir::{self, Callee, Def, DefId, ExprKind as H, TyKind};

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
        let (f, target, options) = match args {
            [f] => (f, None, None),
            [f, target] => (f, Some(target), None),
            [f, target, options] => (f, Some(target), Some(options)),
            _ => {
                let msg =
                    "`gpuCode` takes the name of a `@gpu` function, the target's name and options";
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
        let Some(checked) = options.map_or(Some(false), checks) else {
            let at = options.map_or(span, |o| o.span);
            let d = Diagnostic::error("`gpuCode`'s options are written `{ checked: true }`", at)
                .with_note("the code is made while compiling, so what they say must be known then");
            self.cx.error(d);
            return self.error_expr(span);
        };
        let Some(def) = self.marked(f) else {
            return self.error_expr(span);
        };
        let Some(Item::Def(made)) = self.cx.std_def(std_hook!(gpu_code_of)) else {
            self.cx
                .err("ICE: velt/gpu's `gpuCodeOf` is not loaded", span);
            return self.error_expr(span);
        };
        let name = hir::declared_fn_name(&self.cx.fn_info(def).name).to_string();
        let value = self.fn_ref_slots(def, &name, vec![], None, f.span);
        let fn_ty = value.ty;
        let ty = self.cx.fn_info(code).ret;
        let ty = self.cx.subst(ty, &[fn_ty]);
        self.cx.gpu.calls.push((def, checked));
        let number = (self.cx.gpu.calls.len() - 1).to_string();
        let str_ty = self.cx.ty.str_;
        let strings = self.cx.ty.intern(TyKind::Array(str_ty));
        let args = vec![
            self.mk(H::Lit(hir::Lit::Str(number)), str_ty, span),
            self.mk(H::ArrayLit(vec![]), strings, span),
            value,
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
        if def.is_some_and(|d| {
            self.cx.gpu.marked.contains(&d) || super::mark::written_before_check(self.cx, d)
        }) {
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

/// What `{ checked: true }` says; `None` for anything that isn't written so.
fn checks(options: &ast::Expr) -> Option<bool> {
    let ast::ExprKind::Object(props) = &options.kind else {
        return None;
    };
    match &props[..] {
        [] => Some(false),
        [ast::ObjectProp::KeyValue(name, value)] if name.name == "checked" => match &value.kind {
            ast::ExprKind::Lit(ast::Lit::Bool(on)) => Some(*on),
            _ => None,
        },
        _ => None,
    }
}

/// Makes the functions of the program that the functions given to `gpuCode` call with two arrays or
/// more take them as a function value does: each may be the same as another.
pub(crate) fn share_params(cx: &mut Ctx) {
    let mut todo: Vec<DefId> = cx.gpu.calls.iter().map(|c| c.0).collect();
    let mut seen: FxHashSet<DefId> = todo.iter().copied().collect();
    while let Some(d) = todo.pop() {
        let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
            continue;
        };
        let mut called = vec![];
        crate::visit_ref::exprs(&f.body.block, &mut |e| {
            if let H::Call {
                callee: Callee::Def(g, types),
                ..
            } = &e.kind
            {
                called.push((*g, types.clone(), e.span));
            }
        });
        for (g, types, span) in called {
            let Some(DefInfo::Fn(f)) = cx.info.get(g.0 as usize) else {
                continue;
            };
            let is_std = cx.modules.get(f.module).is_some_and(|m| m.is_std);
            let arrays = (f.params.iter()).filter(|p| matches!(cx.ty.kind(p.ty), TyKind::Array(_)));
            let shares = arrays.count() > 1;
            if is_std || !seen.insert(g) {
                continue;
            }
            if shares {
                crate::any_defaults::note_fn_value(cx, g, &types, span);
            }
            todo.push(g);
        }
    }
}
