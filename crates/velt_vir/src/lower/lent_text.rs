//! Texts read without a count (#5567): `const s = ps[i].name`, `ps[i].a ?? "none"` and the name of
//! a pattern with a default hold the same bytes as the place they are read from, and need no
//! share of them while the place keeps its text and is held itself:
//!
//! - what the place starts from holds its value to the end of the scope: a param or a variable
//!   that is never assigned, moved or captured, or a module variable nothing assigns;
//! - the rest of the block that declares `s`, with what it calls, writes no field on the way
//!   to the place (scope_stores.rs), and where the way goes through an array replaces and removes
//!   no element of any array (`Stores::arrays`);
//! - `s` is only read: whatever keeps it (a `return`, a closure, a store) moves or captures it, or
//!   takes a share.
//!
//! Then `s` is a copy of the text's three words that nothing releases.

use velt_sema::hir::{self, ExprKind as K, Lit, LocalId, PatKind, TyId, TyKind, UseMode};

use super::flags::GOES;
use super::stabilize::shared_place;
use super::FnLower;
use crate::vir::{Operand, Place, Rvalue};

/// The place the text `e` is read from, whole or with a literal for a missing one.
pub(super) fn text_place(e: &hir::Expr) -> Option<&hir::Expr> {
    parts(e).map(|(p, _)| p)
}

/// The place, and the literal of `place ?? "…"`.
fn parts(e: &hir::Expr) -> Option<(&hir::Expr, Option<&Lit>)> {
    let place = |e| {
        let p: &hir::Expr = shared_place(e).unwrap_or(e);
        is_place(p).then_some(p)
    };
    let K::Match { scrutinee, arms } = &e.kind else {
        return place(e).map(|p| (p, None));
    };
    let [some, none] = arms.as_slice() else {
        return None;
    };
    let PatKind::Some(name) = &some.pat.kind else {
        return None;
    };
    let PatKind::Binding(l, _) = name.kind else {
        return None;
    };
    let given = shared_place(&some.body).unwrap_or(&some.body);
    let whole = matches!(given.kind, K::Local(x, _) if x == l);
    let rest = matches!(none.pat.kind, PatKind::None | PatKind::Wildcard);
    let guards = some.guard.is_some() || none.guard.is_some();
    match &none.body.kind {
        K::Lit(lit @ Lit::Str(_)) if whole && rest && !guards => {
            place(scrutinee).map(|p| (p, Some(lit)))
        }
        _ => None,
    }
}

/// A path of fields and elements from a variable. What an index runs, it runs before the read.
fn is_place(e: &hir::Expr) -> bool {
    match &e.kind {
        K::Local(..) | K::Global(_) => true,
        K::Index { base, .. }
        | K::Field { base, .. }
        | K::UnwrapSome(base, _)
        | K::Downcast(base) => is_place(base),
        _ => false,
    }
}

/// What a name bound by reference refers to.
pub(super) enum Refers {
    /// This place.
    Place(hir::Expr),
    /// A value the scope of the name holds.
    Held,
    /// An element of the array at this place, or (`None`) of one the loop holds.
    Element(Option<hir::Expr>),
}

impl FnLower<'_, '_> {
    /// `pat` is a name bound by reference to `place`, or to a share of it the scope holds.
    pub(super) fn refers_to_place(&mut self, pat: &hir::Pat, place: Option<&hir::Expr>) {
        if let PatKind::Binding(l, _) = pat.kind {
            let to = place.map_or(Refers::Held, |p| Refers::Place(p.clone()));
            self.refers.insert(l, to);
        }
    }

    /// `pat` is the variable of a loop that refers to an element of the array at `iter`, or of one
    /// the loop holds.
    pub(super) fn refers_to_element(&mut self, pat: &hir::Pat, iter: Option<&hir::Expr>) {
        if let PatKind::Binding(l, _) = pat.kind {
            // What is no place is a value the loop made.
            let place = iter.map(|e| shared_place(e).unwrap_or(e));
            let place = place.filter(|e| is_place(e)).cloned();
            self.refers.insert(l, Refers::Element(place));
        }
    }

    /// Lower `let local = init` as a text without a count (module docs); `false` when it needs one.
    pub(super) fn lent_text(&mut self, local: LocalId, init: &hir::Expr) -> bool {
        let own = &self.info[local.0 as usize];
        let ty = own.ty;
        let plain = !own.cell && !own.indirect && own.weak.is_none() && own.cursor.is_none();
        if own.fate & GOES != 0 || !plain || own.vir.is_none() || !self.texts_only(ty) {
            return false;
        }
        let Some((place, default)) = parts(init) else {
            return false;
        };
        let from = self.sub(place.ty);
        let fits = match (default, self.cx.kind(from)) {
            (None, _) => from == ty,
            (Some(_), TyKind::Option(inner, _)) => self.sub(inner) == ty,
            _ => false,
        };
        let path = !matches!(place.kind, K::Local(..) | K::Global(_));
        if !fits || !path || self.cx.has_proxies() || self.asyncx.is_some() {
            return false;
        }
        if self.frozen_root(place) || !self.text_stays(local, place) {
            return false;
        }
        let mut read = place.clone();
        borrowed(&mut read);
        let v = self.expr(&read);
        self.info[local.0 as usize].droppable = false;
        if self.dead() {
            return true;
        }
        let Some(l) = self.info[local.0 as usize].vir else {
            return true;
        };
        match default {
            None => self.assign(Place::local(l), Rvalue::Use(v)),
            Some(lit) => {
                let at = self.place_of(v, from);
                let some = self.option_present(&at, from);
                let (given, missing, done) = (self.new_block(), self.new_block(), self.new_block());
                self.branch(some, given, missing);
                self.switch_to(given);
                let (text, _) = self.present_part(&at, from);
                self.assign(Place::local(l), Rvalue::Use(Operand::Copy(text)));
                self.goto(done);
                self.switch_to(missing);
                let text = self.lit(lit, ty);
                self.assign(Place::local(l), Rvalue::Use(text));
                self.goto(done);
                self.switch_to(done);
            }
        }
        self.mark_init(local);
        true
    }

    /// Is `ty` a text, or one or nothing?
    fn texts_only(&mut self, ty: TyId) -> bool {
        match self.cx.kind(ty) {
            TyKind::Option(inner, _) => matches!(self.kind(inner), TyKind::Str),
            k => matches!(k, TyKind::Str),
        }
    }

    /// Does `place` keep its text, and is it held, while `local` lives (module docs)?
    fn text_stays(&mut self, local: LocalId, place: &hir::Expr) -> bool {
        match &place.kind {
            K::Local(l, _) if self.ref_bindings.contains(l) => self.referred_stays(local, *l),
            K::Local(l, _) => self.holds_to_the_end(*l),
            K::Global(d) => !self.slot_reassigned(*d),
            K::Index { base, .. } => {
                let bty = self.sub(base.ty);
                matches!(self.cx.kind(bty), TyKind::Array(_))
                    && !self.cx.array_view(bty)
                    && !self.scope_may_change_arrays(local)
                    && self.text_stays(local, base)
            }
            K::Field { base, index, .. } => {
                let bty = self.sub(base.ty);
                !self.cx.lock_counted(bty)
                    && (!self.cx.field_rewritten(bty, *index)
                        || !self.scope_may_write(local, bty, *index))
                    && self.text_stays(local, base)
            }
            K::UnwrapSome(base, _) | K::Downcast(base) => self.text_stays(local, base),
            _ => false,
        }
    }

    /// Does what `l`, bound by reference, refers to stay and is it held while `local` lives?
    fn referred_stays(&mut self, local: LocalId, l: LocalId) -> bool {
        let info = &self.info[l.0 as usize];
        if info.fate & GOES != 0 || info.in_cell {
            return false;
        }
        let Some(to) = self.refers.remove(&l) else {
            return false;
        };
        let stays = match &to {
            Refers::Held => true,
            Refers::Place(p) => self.text_stays(local, p),
            Refers::Element(p) => {
                !self.scope_may_change_arrays(local)
                    && p.as_ref().is_none_or(|p| self.text_stays(local, p))
            }
        };
        self.refers.insert(l, to);
        stays
    }
}

/// Read `e` in place.
fn borrowed(e: &mut hir::Expr) {
    match &mut e.kind {
        K::Local(_, mode) => *mode = UseMode::Borrow,
        K::Field { base, mode, .. } | K::Index { base, mode, .. } | K::UnwrapSome(base, mode) => {
            *mode = UseMode::Borrow;
            borrowed(base);
        }
        K::Downcast(base) => borrowed(base),
        _ => {}
    }
}
