//! Errors of the program's code that writes a text (`toString()`, `valueOf()`,
//! `[Symbol.toPrimitive]`) which a glue function calls: a base class's text, written through the
//! object's table (`Glue::ObjToString`), and an array that may hold itself (`Glue::JsText`). Glue
//! throws nothing, so with one error type for all it writes the error where its caller says and
//! tells so, and the caller throws it.

use velt_sema::hir::TyId;

use super::operand::proj;
use super::{cint, FnLower, ScopeKind};
use crate::vir::{Operand, Place, Proj, Rvalue, Terminator, Ty};

impl FnLower<'_, '_> {
    /// The error type of the text of a `t`, where that may throw.
    fn text_error(&mut self, t: TyId) -> Option<TyId> {
        let one = self.cx.hir.types().one_error?;
        self.cx.text_throws(t).then_some(one)
    }

    /// Where a glue function called next, which writes the text of a `t`, writes an error, and its
    /// address (null: nothing throws).
    pub(super) fn text_error_slot(&mut self, t: TyId) -> (Option<Place>, Operand) {
        match self.text_error(t) {
            Some(e) => {
                let vt = self.cx.ty(e);
                let slot = Place::local(self.temp(vt));
                (Some(slot.clone()), self.addr(slot))
            }
            None => (None, cint(0, Ty::Ptr)),
        }
    }

    /// In a glue function that writes the text of a `t`: `body`, which ends it. What it throws goes to `*err`, and the function
    /// returns `threw`.
    pub(super) fn text_catching(
        &mut self,
        t: TyId,
        (err, threw): (Operand, Operand),
        body: impl FnOnce(&mut Self),
    ) {
        let Some(ty) = self.text_error(t) else {
            return body(self);
        };
        let vt = self.cx.ty(ty);
        let slot = self.new_local(vt, Some("threw".into()));
        let handler = self.new_block();
        self.push_scope(ScopeKind::Try { handler, slot, ty });
        let outer = std::mem::replace(&mut self.slot_catch, true);
        body(self);
        self.slot_catch = outer;
        self.scopes.pop();
        self.switch_to(handler);
        let out = proj(&self.operand_place(err, Ty::Ptr), Proj::Deref(vt));
        self.assign(out, Rvalue::Use(Operand::Copy(Place::local(slot))));
        self.terminate(Terminator::Return(threw));
    }

    /// After a glue function was given `slot` for its error: where `threw`, that error thrown here.
    pub(super) fn text_threw(
        &mut self,
        t: TyId,
        slot: Option<Place>,
        threw: impl FnOnce(&mut Self) -> Operand,
    ) {
        let (Some(slot), Some(ty)) = (slot, self.text_error(t)) else {
            return;
        };
        let threw = threw(self);
        let (yes, no) = (self.new_block(), self.new_block());
        self.branch(threw, yes, no);
        self.switch_to(yes);
        // In code no one catches an error of (glue), it is uncaught.
        let nowhere = self.throws.is_none() && self.never_throws.is_none() && !self.in_try();
        if nowhere {
            self.push_scope(ScopeKind::Uncaught);
        }
        self.route_error(Operand::Copy(slot), ty);
        if nowhere {
            self.scopes.pop();
        }
        if !self.dead() {
            self.terminate(Terminator::Unreachable);
        }
        self.switch_to(no);
    }
}
