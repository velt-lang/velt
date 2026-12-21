//! The operand of a conversion out of a dynamic value (`dynamic.rs` `unbox_dynamic`, and the
//! conversions that take a share of a place): a variable at its last use moves into it, any
//! other place is shared.

use crate::body::places::{is_place, set_place_mode};
use crate::body::{FnCx, LocalKind};
use crate::hir::{self, ExprKind as H, Intrinsic, UseMode};

impl FnCx<'_, '_> {
    /// The operand of a conversion out of a dynamic value: a variable moves into it, as into a
    /// `return` or a store, and ownership's soft moves (`crate::ownership::shares`) make that a
    /// share where the variable is read again; its last use (`return r as T`) hands its
    /// reference over instead of sharing it and dropping the variable's. Any other place keeps
    /// its value: the conversion takes a share of it, as does a capture (its declarer's), a
    /// `using` variable (disposed at its block's end, never moved out) and a parameter (a move
    /// would make it owned, changing the function's passing modes, which a std hook's table
    /// fixes).
    pub(super) fn moved_or_shared(&mut self, mut h: hir::Expr) -> hir::Expr {
        if let H::Local(l, _) = h.kind {
            let own = matches!(self.local_kind(l), LocalKind::Const | LocalKind::Let)
                && !self.f.captures.iter().any(|c| c.inner == l);
            if own && self.cx.is_shared_value(h.ty) {
                set_place_mode(&mut h, UseMode::Move);
                return h;
            }
        }
        self.share_if_place(h)
    }

    /// A variable keeps its value: a conversion out of it takes a share of it, reading the
    /// variable (which stays owned and is dropped with its scope).
    pub(crate) fn share_if_place(&mut self, mut h: hir::Expr) -> hir::Expr {
        if !is_place(&h) {
            return h;
        }
        let (ty, span) = (h.ty, h.span);
        set_place_mode(&mut h, UseMode::Borrow);
        self.intrinsic(Intrinsic::Share, vec![h], ty, span)
    }
}
