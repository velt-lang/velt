//! Cursor locals (`hir::LocalDef::cursor`, hir_encodings.md "Loops"): a `let` that walks a
//! structure its function's params keep alive (`p = p.next`). Sema made its initializer and
//! assigned values borrowed places and its moves shares; here it is a plain pointer: storing a
//! value copies the pointer, and the local is never dropped.
//!
//! Sema proved that nothing the function does releases an object it may point to, but a read of a
//! field or an element may run a proxy's trap in a program with proxies, which sema doesn't know
//! of. Where one may run between the declaration and the end of its block (scope_stores.rs), and for
//! a value that is not a plain pointer, the local counts what it is given instead.

use velt_sema::hir::{self, LocalId};

use super::{unit, FnLower, ScopeKind};
use crate::vir::{Operand, Place, Rvalue, Ty};

impl FnLower<'_, '_> {
    /// Does the cursor local `l` of VIR type `t` hold no count (`LInfo::cursor`)?
    pub(super) fn bare_cursor(&mut self, l: LocalId, t: Ty, cell: bool) -> bool {
        t == Ty::Ptr && !cell && self.scope_runs_no_trap(l)
    }

    /// `x = value` of a cursor local `x` (`None` for another target).
    pub(super) fn cursor_assign(
        &mut self,
        place: &hir::Expr,
        value: &hir::Expr,
    ) -> Option<Operand> {
        let hir::ExprKind::Local(x, _) = place.kind else {
            return None;
        };
        let bare = self.info[x.0 as usize].cursor?;
        self.cursor_store(x, value, bare, true);
        Some(unit())
    }

    /// `x = value` (`assign`) or `let x = value` of cursor local `x`.
    pub(super) fn cursor_store(&mut self, x: LocalId, value: &hir::Expr, bare: bool, assign: bool) {
        self.push_scope(ScopeKind::Temps);
        let ty = self.info[x.0 as usize].ty;
        let v = self.cursor_value(value);
        if !self.dead() {
            let v = match bare {
                true => v,
                false => self.share_value(v, ty),
            };
            let vt = self.cx.ty(ty);
            let new = Operand::Copy(Place::local(self.copy_to_temp(v, vt)));
            if assign && !bare {
                self.drop_old(x, &new);
            }
            if let Some(p) = self.local_target(x) {
                self.assign(p, Rvalue::Use(new));
            }
            self.mark_init(x);
        }
        self.pop_scope();
    }

    /// A value given to a cursor (`null`, a borrowed place, an option of one), uncounted.
    fn cursor_value(&mut self, value: &hir::Expr) -> Operand {
        let t = self.sub(value.ty);
        match &value.kind {
            // A class pointer as `C | null`: the same pointer.
            hir::ExprKind::WrapSome(inner) if self.cx.ty(t) == Ty::Ptr => self.cursor_value(inner),
            _ => self.expr(value),
        }
    }
}
