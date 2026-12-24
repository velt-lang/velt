//! What a class's `toJSON` throws, `JSON.stringify` throws (std/lang/hooks/json_fault.velt), as a
//! fault that a `catch` of the function calling it takes (`std_hooks::text_faults`). The function
//! throws it too, so that a caller's `catch` takes it as in JavaScript (#6534): it counts as what a
//! proxy's trap throws (`proxy_field_errors.rs`), under the same conditions, so that it is never a
//! compile error (`throws::proxy_fields`).

use velt_common::Span;
use velt_syntax::{ast, visit};

use crate::body::FnCx;
use crate::defs::{DefInfo, FnSource, ThrowSrc};
use crate::hir::{AdtKind, DefId, TyId, TyKind};
use crate::object_copies::holds_by;

/// May the body throw, by what is written: a `throw`, a call, a `new`?
#[derive(Default)]
struct MayThrow(bool);

impl<'a> visit::Visit<'a> for MayThrow {
    fn stmt(&mut self, s: &'a ast::Stmt) {
        self.0 |= matches!(s.kind, ast::StmtKind::Throw(..));
    }

    fn expr(&mut self, e: &'a ast::Expr) {
        self.0 |= matches!(
            e.kind,
            ast::ExprKind::Call { .. } | ast::ExprKind::New { .. }
        );
    }
}

impl FnCx<'_, '_> {
    /// A call at `span` that writes a value of `targs`' type as JSON, outside a `try` with a
    /// `catch` in its function: the body throws what a `toJSON` of the program's classes throws,
    /// where the value may hold an object with one.
    pub(super) fn json_method_src(&mut self, targs: &[TyId], span: Span) {
        if !self.proxy_errors_count() {
            return;
        }
        let methods = self.throwing_to_json();
        if methods.is_empty() || !(targs.first()).is_none_or(|&t| self.may_hold_instance(t)) {
            return;
        }
        self.cx.fn_sites.proxy_fields = true;
        self.proxy_field_spans.insert(span);
        for m in methods {
            // What one of a generic class throws doesn't say which instance it is of.
            let n = self.cx.fn_info(m).generics.len();
            let any = self.any_ty().unwrap_or(self.cx.ty.error);
            self.throw_src(ThrowSrc::Call(m, vec![any; n], span));
        }
    }

    /// The `toJSON` methods of the program's own classes that may throw. Every call of
    /// `JSON.stringify` asks, so only the definitions made since the last one are looked at.
    fn throwing_to_json(&mut self) -> Vec<DefId> {
        let (seen, mut found) = std::mem::take(&mut self.cx.throwing_to_json);
        let end = self.cx.info.len();
        // (A check by units: the app's definitions follow std's.)
        let from = seen.max(self.cx.unit_base as usize);
        for i in from..end {
            let Some(m) = self.own_to_json(i) else {
                continue;
            };
            let f = self.cx.fn_info(m);
            let Some(FnSource::Decl(d)) = f.source.get().filter(|_| !f.is_async) else {
                continue;
            };
            let mut may = MayThrow::default();
            let body = crate::body::driver::decl_body(self.cx.modules[f.module], d);
            visit::walk_block(body, &mut may);
            if may.0 {
                found.push(m);
            }
        }
        self.cx.throwing_to_json = (end.max(seen), found.clone());
        found
    }

    /// The `toJSON` method that definition `i`, a class of the program's own, declares.
    fn own_to_json(&self, i: usize) -> Option<DefId> {
        let DefInfo::Adt(a) = &self.cx.info[i] else {
            return None;
        };
        if a.kind != AdtKind::Class || self.cx.scopes[a.module].is_std {
            return None;
        }
        let m = a.methods.get(crate::hooks::TO_JSON)?;
        let own = self.cx.fn_info(m.def).owner == Some(DefId(i as u32));
        (own && !m.is_static).then_some(m.def)
    }

    /// May a value of type `t` hold an instance of a class: is one, a dynamic value, an interface's
    /// or a type parameter's among what it holds?
    fn may_hold_instance(&mut self, t: TyId) -> bool {
        let mut is = |cx: &mut crate::ctx::Ctx, x: TyId| {
            cx.class_of(x).is_some() || matches!(cx.ty.kind(x), TyKind::Dyn(..) | TyKind::Param(_))
        };
        holds_by(self.cx, t, &mut is, &mut rustc_hash::FxHashSet::default())
    }
}
