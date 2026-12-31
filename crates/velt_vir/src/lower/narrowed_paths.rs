//! A narrowed field path that lowering checks again (`check_narrowed_field`), and its source
//! form for the check's `TypeError` (`state.next`, `this.left.right`).

use velt_sema::hir::{self, ExprKind as E, TyId, TyKind};

use super::FnLower;
use crate::vir::Place;

impl FnLower<'_, '_> {
    /// Sema unwraps a narrowed local directly (nothing can change it unseen) and a narrowed
    /// field path (`node.left` after `node.left !== null`) through this check: a call since
    /// the test may have set the field to null, which panics here instead of reading `null`
    /// (true: it checked).
    pub(super) fn check_narrowed_field(&mut self, inner: &hir::Expr, p: &Place, oty: TyId) -> bool {
        if matches!(inner.kind, hir::ExprKind::Local(..)) || self.dead() {
            return false;
        }
        let some = self.option_is_some(p, oty);
        let (ok, null) = (self.new_block(), self.new_block());
        self.branch(some, ok, null);
        self.switch_to(null);
        // The nothing the field's type has (`undefined` for an optional field).
        let word = match self.cx.kind(oty) {
            TyKind::Option(_, n) => n.word(),
            _ => "null",
        };
        let msg = self.narrowed_read_error(inner, word);
        let a = self.panic_text(&msg);
        self.panic_call(a);
        self.switch_to(ok);
        true
    }

    /// `state.next` for the place `inner` (a local or module variable and its fields, under
    /// payload projections); `None` for anything else (a record's `r[k]`, a temporary).
    pub(super) fn narrowed_path_name(&mut self, inner: &hir::Expr) -> Option<String> {
        match &inner.kind {
            E::Local(l, _) => {
                let v = self.info.get(l.0 as usize)?.vir?;
                self.locals.get(v.0 as usize)?.name().map(str::to_string)
            }
            E::Global(d) => match self.cx.hir.def(*d) {
                hir::Def::Global(g) => g.name.rsplit("::").next().map(str::to_string),
                _ => None,
            },
            E::Field { base, index, .. } => {
                let root = self.narrowed_path_name(base)?;
                let bty = self.sub(base.ty);
                let TyKind::Adt(d, _) = self.cx.kind(bty) else {
                    return None;
                };
                let hir::Def::Adt(a) = self.cx.hir.def(d) else {
                    return None;
                };
                let field = &a.fields.get(*index as usize)?.name;
                Some(format!("{root}.{field}"))
            }
            E::UnwrapSome(base, _) | E::UnwrapVariant { expr: base, .. } | E::Downcast(base) => {
                self.narrowed_path_name(base)
            }
            _ => None,
        }
    }

    /// The `TypeError` of a narrowed read of `inner` that found `what` (`null`, `a value of
    /// another type`) instead (`panic_text` adds where it happened).
    pub(super) fn narrowed_read_error(&mut self, inner: &hir::Expr, what: &str) -> String {
        let awaited = matches!(&inner.kind, E::Downcast(x) if matches!(x.kind, E::Local(..)));
        match self.narrowed_path_name(inner) {
            // `const r = await this.q` of a `q` cleared after its test.
            Some(name) if awaited => {
                format!("TypeError: `{name}` was copied from a checked value, but it is {what}")
            }
            Some(path) => {
                format!(
                    "TypeError: `{path}` was checked, but it was set to {what} before this read"
                )
            }
            None => format!("TypeError: a narrowed field was set to {what} before this read"),
        }
    }
}
