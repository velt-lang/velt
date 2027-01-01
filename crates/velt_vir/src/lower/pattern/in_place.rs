//! `const { a, b: { c } } = o` and `({ a }) => …` of an object stored where it stands (a type that is not
//! counted): the names refer to the parts of `o` itself. Reading `o` whole would count all it holds, and
//! give the counts back, for the names and for what the pattern leaves out alike.
//!
//! The parts stay as long as their names when
//!
//! - what holds `o` keeps one value to the end of its scope, which the names' lies in
//!   (`holds_to_the_end`, lent_read.rs): a param the caller keeps, or a variable never assigned,
//!   moved or captured;
//! - nothing that runs meanwhile writes a field on the way to a part. A name for which that
//!   isn't known takes a share of its part (`RefBinds::Proven`, pattern.rs).
//!
//! In a function that suspends, others run while it waits: there `o` is read whole.

use velt_sema::hir::{self, ExprKind as K, Pat, PatKind as P, TyId, UseMode};

use super::super::callee_stores::Stores;
use super::super::place::part_root;
use super::super::stabilize::shared_place;
use super::super::FnLower;
use super::RefBinds;

impl FnLower<'_, '_> {
    /// Binds `pat` to the parts of the object `init` shares, of type `ty`, in place (module docs);
    /// `false` when it has to be read whole.
    pub(in crate::lower) fn let_pat_in_place(
        &mut self,
        pat: &Pat,
        init: &hir::Expr,
        ty: TyId,
    ) -> bool {
        let at = shared_place(init).unwrap_or(init);
        let Some(root) = part_root(at) else {
            return false;
        };
        let here = self.asyncx.is_none() && self.init_locals.is_none();
        if !here
            || !matches!(pat.kind, P::Adt { .. })
            || !by_field(pat)
            || !self.cx.needs_drop(ty)
            || self.cx.counted(ty)
            || self.through_counted(at, ty)
            || self.in_shared_cell(at)
            || self.frozen_root(at)
            || !(self.holds_to_the_end(root) || self.caller_keeps(root))
        {
            return false;
        }
        let stores = self.stores_while_bound(pat, None);
        let written = self.way_written(at, stores.as_deref());
        let v = self.expr(&borrowed(at));
        if !self.dead() {
            self.cx.note_share(ty);
            let place = self.place_of(v, ty);
            // A name that something keeps (a closure) has a share of its part.
            let outer = std::mem::replace(&mut self.share_binds, true);
            self.bind_declared((pat, RefBinds::Proven, written), stores, &place, ty, true);
            self.share_binds = outer;
        }
        true
    }

    /// Is `root` a param whose value the caller keeps for the call? Its last use, which the pattern is
    /// then, gives nothing away.
    fn caller_keeps(&self, root: hir::LocalId) -> bool {
        let info = &self.info[root.0 as usize];
        self.own_param(root) && info.indirect && !info.droppable && !info.in_cell
    }

    /// May a field on the way to `place` be written while the names live (`stores`)?
    fn way_written(&mut self, place: &hir::Expr, stores: Option<&Stores>) -> bool {
        match &place.kind {
            K::Local(..) => false,
            K::Field { base, index, .. } => {
                let of = self.sub(base.ty);
                self.cx.field_rewritten(of, *index) && self.cx.stores_may_write(stores, of, *index)
                    || self.way_written(base, stores)
            }
            _ => true,
        }
    }
}

/// The place `e`, read where it is.
fn borrowed(e: &hir::Expr) -> hir::Expr {
    let mut e = e.clone();
    if let K::Local(_, mode) | K::Field { mode, .. } = &mut e.kind {
        *mode = UseMode::Borrow;
    }
    e
}

/// Does `pat` name fields alone, and none that is written through its name?
fn by_field(pat: &Pat) -> bool {
    match &pat.kind {
        P::Binding(_, mode) => *mode != UseMode::BorrowMut,
        P::Adt { fields } => fields.iter().all(|(_, p)| by_field(p)),
        P::Wildcard => true,
        _ => false,
    }
}
