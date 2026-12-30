//! Whether a `for...of` body leaves the elements of every array of the loop's element type where
//! they are (`ForOf::elems_stay`). A loop over an array other references reach (velt_vir
//! `for_of_shared`) holds the array itself and, without this, shares each element into its
//! binding, as the body might remove it through another reference (`others.pop()` on the same
//! array). For class instances that removal is the only way the element could go: the array the
//! loop holds keeps the rest alive. So when the body removes or overwrites no element of any
//! array that may hold them, and runs no code that might (a call of the program, a hook, an
//! `await` or `yield`), the binding needs no count of its own: a BFS's `for (const nb of
//! cur.neighbors)` binds each neighbor as a plain pointer.

use crate::ctx::Ctx;
use crate::hir::{Block, Callee, Expr, ExprKind as E, Intrinsic as I, Stmt, StmtKind as S};
use crate::hir::{TyId, TyKind, UseMode};
use crate::visit_ref::{self, Visit};

use super::intrinsic_code::{runs_program_code, Code};
use super::may_dispose::Disposes;

/// Does the body of a loop over class instances of type `elem` leave every element of every
/// array that may hold them in place?
pub(super) fn elems_stay(cx: &Ctx, disposes: &Disposes, body: &Block, elem: TyId) -> bool {
    if cx.class_of(elem).is_none() {
        return false;
    }
    let mut k = Keeps::new(cx, disposes, false);
    visit_ref::block(body, &mut k);
    k.ok
}

/// Visits a stretch of code: `ok` stays true while it leaves the elements of arrays in place
/// and runs no code of the program. With `fields`, also every object a field refers to
/// (`super::cursor_lets`): no field of a type that is not a plain value is written. A drop that
/// may be a value's last reference counts as code when the value may have a
/// `[Symbol.dispose]()` (`super::may_dispose`): a local assigned, a value bound or moved.
/// With [`places`](Self::places), also every place outside the function that holds something to
/// release, a string included, and the buffers of the arrays holding them.
pub(super) struct Keeps<'a, 'm> {
    cx: &'a Ctx<'m>,
    fields: bool,
    places: bool,
    pub ok: bool,
    disposes: &'a Disposes,
}

impl<'a, 'm> Keeps<'a, 'm> {
    pub(super) fn new(cx: &'a Ctx<'m>, disposes: &'a Disposes, fields: bool) -> Self {
        Keeps {
            cx,
            fields,
            places: false,
            ok: true,
            disposes,
        }
    }

    /// For names bound into a place (`super::cursor_lets`), which may be a string or lie in an
    /// array's buffer: no string is overwritten, no module `let` assigned and no array of
    /// anything but numbers grown either.
    pub(super) fn places(cx: &'a Ctx<'m>, disposes: &'a Disposes) -> Self {
        Keeps {
            places: true,
            ..Keeps::new(cx, disposes, true)
        }
    }

    /// Is `t` a plain value, which refers to no object (nor, with `places`, to a text)?
    fn plain(&self, t: TyId) -> bool {
        plain(self.cx, t) && !(self.places && matches!(self.cx.ty.kind(t), TyKind::Str))
    }

    /// May `t` be an array whose elements must stay? Any array of elements that are not plain
    /// values: the same array may be seen under a wider element type (`(N | null)[]`, an
    /// interface, `any[]`).
    fn may_hold(&self, t: TyId) -> bool {
        match self.cx.ty.kind(t) {
            TyKind::Array(e) => !self.plain(*e),
            _ => false,
        }
    }

    fn disposes(&self, t: TyId) -> bool {
        self.disposes.may(self.cx, t)
    }

    /// Does `e` itself keep things in place (its operands are visited on their own)?
    fn keeps(&mut self, e: &Expr) -> bool {
        match &e.kind {
            // A constructor is code of the program.
            E::Await(_) | E::New { .. } => false,
            E::Call {
                callee: Callee::Intrinsic(i),
                args,
            } => self.intrinsic_keeps(*i, args),
            // A function, method or function value of the program: anything may run.
            E::Call { .. } => false,
            // `xs[i] = v` on an array that may hold the element releases the element it
            // overwrites. Any place assigned drops its old value, which may be the last reference to
            // an object whose `[Symbol.dispose]()` empties the array.
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => {
                let stays = match &place.kind {
                    E::Index { base, .. } => !self.may_hold(base.ty),
                    E::Field { .. } if self.fields => self.plain(place.ty),
                    // The old value may hold the last reference to what a name refers to.
                    E::Local(..) if self.places => plain(self.cx, place.ty),
                    _ if self.places => self.plain(place.ty),
                    _ => true,
                };
                stays && !self.disposes(place.ty)
            }
            E::Local(_, UseMode::Move) => !self.disposes(e.ty),
            // Reads and new values: every kind is named, so that a new one is looked at here.
            E::Lit(_)
            | E::Local(..)
            | E::Unary { .. }
            | E::Binary { .. }
            | E::Logical { .. }
            | E::Cast(_)
            | E::If { .. }
            | E::Block(_)
            | E::Global(_)
            | E::FnRef(..)
            | E::Field { .. }
            | E::Index { .. }
            | E::AdtLit { .. }
            | E::Variant { .. }
            | E::ArrayLit(_)
            | E::ConstArray(_)
            | E::Tuple(_)
            | E::Closure(_)
            | E::Match { .. }
            | E::WrapSome(_)
            | E::UnwrapSome(..)
            | E::UnwrapVariant { .. }
            | E::Upcast(_)
            | E::Downcast(_)
            | E::ToDyn { .. }
            | E::Throw(_) => true,
        }
    }

    /// Does intrinsic `i` on `args` leave the elements in place? Only one that runs no code of
    /// the program, and, on an array that may hold the elements, only one that reads it or adds
    /// to it (with `places`: that reads it).
    fn intrinsic_keeps(&self, i: I, args: &[Expr]) -> bool {
        if matches!(i, I::Yield | I::YieldDelegate | I::YieldNow) {
            return false;
        }
        if !matches!(runs_program_code(i), Code::None) || writes_memory(i) {
            return false;
        }
        match args.first() {
            Some(a) if self.may_hold(a.ty) => match i {
                I::ArrayLen => true,
                I::ArrayPush | I::ArrayReserve => !self.places,
                _ => false,
            },
            _ => true,
        }
    }
}

impl Visit for Keeps<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        let init = match &s.kind {
            S::Let { init: Some(e), .. } => e,
            S::LetPat { init, .. } => init,
            _ => return,
        };
        if self.ok && self.disposes(init.ty) {
            self.ok = false;
        }
    }

    fn expr(&mut self, e: &Expr) {
        if self.ok && !self.keeps(e) {
            self.ok = false;
        }
    }
}

/// Is `t` a plain value, which refers to no object?
fn plain(cx: &Ctx, t: TyId) -> bool {
    matches!(
        cx.ty.kind(t),
        TyKind::Int(_)
            | TyKind::Float(_)
            | TyKind::Bool
            | TyKind::Str
            | TyKind::Unit
            | TyKind::Never
            | TyKind::Literal(_)
            | TyKind::Symbol
            | TyKind::Simd(_)
    )
}

/// Does `i` write memory by address or move a value out of a slot (std's low-level code), where
/// an element might be released without an array operation?
fn writes_memory(i: I) -> bool {
    matches!(
        i,
        I::PtrWrite
            | I::AddressStore
            | I::AddressCopy
            | I::AddressAtomicStore
            | I::AddressAtomicRmw
            | I::AddressAtomicCas
            | I::AddressAtomicCasWeak
            | I::RawFree
            | I::RawRealloc
            | I::SlotPut
            | I::SlotStore
            | I::SlotTake
            | I::SlotTransfer
            | I::SlotForget
    )
}
