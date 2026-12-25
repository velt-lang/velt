//! Defaults of an arrow's parameters that use what surrounds the arrow: `this`, or a variable of
//! an enclosing function (`(x = this.k) => …`, `(n = limit) => …`). A default without those is
//! checked in the module's scope and evaluated where the arrow is called (`body::defaults`);
//! these the arrow applies itself, at the start of its body (`default_prologue`), so its callers
//! see a `T | undefined`. For a parameter with a written type the parser says so
//! (`applied_in_callee`); here is what a parameter without one needs.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;
use velt_syntax::visit::{walk_expr, Visit};

use crate::body::defaults::{arrow_defaults, in_callee, is_undefined};
use crate::body::{FnCx, Want};
use crate::hir::{DefId, Nothing, TyId};

impl FnCx<'_, '_> {
    /// Does default `e` name `this`, `super` or a variable of the functions around it?
    pub(super) fn uses_surroundings(&mut self, e: &ast::Expr) -> bool {
        #[derive(Default)]
        struct Names<'e> {
            this: bool,
            names: Vec<&'e str>,
        }
        impl<'e> Visit<'e> for Names<'e> {
            fn expr(&mut self, e: &'e ast::Expr) {
                match &e.kind {
                    ast::ExprKind::This | ast::ExprKind::Super => self.this = true,
                    ast::ExprKind::Ident(id) => self.names.push(&id.name),
                    ast::ExprKind::Object(props) => {
                        self.names.extend(props.iter().filter_map(|p| match p {
                            ast::ObjectProp::Shorthand(id) => Some(id.name.as_str()),
                            _ => None,
                        }));
                    }
                    _ => {}
                }
            }
        }
        let mut v = Names::default();
        walk_expr(e, &mut v);
        v.this || v.names.iter().any(|n| self.is_local_name(n))
    }

    /// The type of a parameter without one whose default `e` uses its surroundings: the
    /// default's, or `undefined`.
    pub(super) fn surrounded_default_type(&mut self, e: &ast::Expr) -> TyId {
        let errors = self.cx.diags.len();
        let h = self.trial_expr(e);
        self.cx.diags.truncate(errors);
        // A variable of a declared literal type keeps it, as in TypeScript.
        let ty = match &e.kind {
            ast::ExprKind::Ident(id) if !self.widening_name(id) => h.ty,
            _ => self.cx.widened(h.ty),
        };
        if self.cx.ty.is_bottom(ty) {
            // Checked again for its error.
            let h = self.expr(e, None, Want::Move);
            return h.ty;
        }
        match self.cx.ty.nothing_of(ty) {
            None if self.cx.dynamic(ty).is_none() => self.cx.ty.option_of(ty, Nothing::Undefined),
            Some(n) if n.has_null() => {
                let shown = self.cx.display(ty);
                self.cx.error(
                    Diagnostic::error(
                        format!("a parameter default that uses `this` or a variable around the function cannot be `null` yet, and this one is `{shown}`"),
                        e.span,
                    )
                    .with_note("take the parameter as optional (`x?: T | null`) and write `const y = x === undefined ? … : x;` in the body"),
                );
                self.cx.ty.error
            }
            _ => ty,
        }
    }

    /// The types `ptys` of the parameters `params` of the arrow at `at`, used as a value whose type
    /// nothing gives (`const g = add`, `return add`, a class field). Where the program needs it
    /// (`body::asked_defaults`), one with a default may be left out by a call through the value,
    /// which knows only the type: it takes `undefined` and the arrow applies the default itself, as
    /// TypeScript types it (`b?: number` of `b = 10`, #6766).
    pub(super) fn left_out_defaults(
        &mut self,
        at: Span,
        params: &[ast::ArrowParam],
        ptys: &mut [TyId],
    ) {
        if !self.cx.arrow_defaults_left_out(at, params) {
            return;
        }
        for (p, ty) in params.iter().zip(ptys) {
            let plain = !p.optional
                && !p.rest
                && self.cx.ty.nothing_of(*ty).is_none()
                && self.cx.dynamic(*ty).is_none()
                && !self.cx.ty.has_error(*ty);
            if plain && p.default.as_ref().is_some_and(|e| !is_undefined(e)) {
                *ty = self.cx.ty.option_of(*ty, Nothing::Undefined);
            }
        }
    }

    /// The defaults of closure `def`'s parameters, for the calls that leave an argument out. One
    /// that uses its surroundings and isn't applied by the closure is of a parameter whose type
    /// the context gives, without `undefined`: every call passes it, so it is only checked.
    pub(super) fn closure_defaults(&mut self, def: DefId, params: &[ast::ArrowParam]) {
        let mut own = params.to_vec();
        for (i, p) in own.iter_mut().enumerate() {
            let Some(e) = p.default.as_ref().filter(|_| !p.optional) else {
                continue;
            };
            let Some(ty) = self.cx.fn_info(def).params.get(i).map(|p| p.ty) else {
                continue;
            };
            if !in_callee(self.cx, e, ty) && self.uses_surroundings(e) {
                // The index a std callback gets is a number to the program.
                let ty = if self.cx.ty.is_int(ty) {
                    self.cx.ty.f64
                } else {
                    ty
                };
                self.expr_coerce(e, ty, Want::Move);
                p.default = None;
            }
        }
        arrow_defaults(self.cx, self.module, def, &own, true);
    }
}
