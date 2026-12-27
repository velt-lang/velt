//! A method replaced on a class instance through a cast (`(x as unknown as { m: () => void }).m =
//! f`, #7208). An instance can't hold a method of its own yet, and the cast is a copy, which
//! would take the write without a word: the write stops with a `TypeError`. Only where the value
//! cast is known to be an instance of a class with that method, in the assignment or in the `const`
//! it assigns through; elsewhere the view of the instance refuses it (`view_refusal/tested.rs`). A
//! read through such a cast is as it was.

use velt_common::Span;
use velt_syntax::ast;

use crate::body::FnCx;
use crate::hir::{self, Callee, ExprKind as H, Intrinsic, TyId};
use crate::hook_calls::{self as hooks, ty, HookTy};

/// The type of the value that `e`, a cast through `unknown` or `any`, converts.
fn cast_from(e: &hir::Expr) -> Option<TyId> {
    match &e.kind {
        H::WrapSome(x) | H::UnwrapSome(x, _) => cast_from(x),
        H::Call {
            callee: Callee::Intrinsic(Intrinsic::AnyTo),
            args,
        } => match args.first().map(|a| &a.kind) {
            Some(H::ToDyn { expr, .. }) => Some(expr.ty),
            _ => None,
        },
        _ => None,
    }
}

impl FnCx<'_, '_> {
    /// `const local = init;`: notes the class whose instance the `const` holds at another type.
    pub(in crate::body) fn note_cast_instance(&mut self, local: hir::LocalId, init: &hir::Expr) {
        if let Some(class) = cast_from(init).filter(|&t| self.cx.view_class(t)) {
            self.f.cast_instances.push((local, class));
        }
    }

    /// Before writing field `prop` of `obj`: stops where that would replace a method of the
    /// instance cast to its type (module docs).
    pub(super) fn replaced_method_check(&mut self, obj: &hir::Expr, prop: &ast::Ident, span: Span) {
        let class = match &obj.kind {
            H::Local(l, _) => {
                let held = self.f.cast_instances.iter().find(|c| c.0 == *l);
                held.map(|c| c.1)
            }
            _ => cast_from(obj).filter(|&t| self.cx.view_class(t)),
        };
        let Some(class) = class else {
            return;
        };
        let members = self.cx.class_members(class);
        if !(members.iter()).any(|m| m.0 == prop.name && m.1.is_none() && m.2.is_none()) {
            return;
        }
        self.cx
            .demand_std(velt_common::std_module!(lang_hooks_frozen));
        self.cx.write_refusals = true;
        let said = format!(
            "Cannot assign to '{0}': a method can't be replaced on an instance of {1} \
             (not supported yet). Declare '{0}' as a field that holds a function",
            prop.name,
            self.cx.display(class)
        );
        let said = ty::Str::of(self.str_lit(&said, span));
        let unit = self.cx.ty.unit;
        let stop = hooks::write_refused(said).emit_fault(self, unit, span);
        self.call_temps.push(hir::Stmt {
            kind: hir::StmtKind::Expr(stop),
            span,
        });
    }
}
