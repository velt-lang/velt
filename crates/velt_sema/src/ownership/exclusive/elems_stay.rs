//! Whether a `for...of` body leaves the elements of every array of the loop's element type where
//! they are (`ForOf::elems_stay`). A loop over an array other references reach (velt_vir
//! `for_of_shared`) holds the array itself and, without this, shares each element into its
//! binding, as the body might remove it through another reference (`others.pop()` on the same
//! array). For class instances that removal is the only way the element could go: the array the
//! loop holds keeps the rest alive. So when the body removes or overwrites no element of any
//! array that may hold them, and runs no code that might (a call of the program, a hook, an
//! `await` or `yield`), the binding needs no count of its own: a BFS's `for (const nb of
//! cur.neighbors)` binds each neighbor as a plain pointer.
//!
//! The same loop holds its own reference to the array only because the body might release
//! what holds it. When the body also writes no field that refers to an object and leaves the
//! variable the place starts from alone (`ForOf::array_stays`), `cur` and its `neighbors` live
//! through the loop, which reads the array where it is.

use rustc_hash::FxHashMap;

use crate::ctx::Ctx;
use crate::hir::{Block, Callee, Expr, ExprKind as E, Intrinsic as I, Stmt, StmtKind as S};
use crate::hir::{TyId, TyKind, UseMode};
use crate::visit_ref::{self, Visit};

use super::intrinsic_code::{runs_program_code, Code};
use super::may_dispose::may_dispose;

/// Does the body of a loop over class instances of type `elem` leave every element of every
/// array that may hold them in place?
pub(super) fn elems_stay(cx: &Ctx, body: &Block, elem: TyId) -> bool {
    if cx.class_of(elem).is_none() {
        return false;
    }
    let mut k = Keeps::new(cx, false);
    visit_ref::block(body, &mut k);
    k.ok
}

/// Does the body of a loop over `iter`, an array reached through the fields of objects
/// (`cur.neighbors`, `this.items`, a narrowed `g.root.kids`), leave alive everything that holds
/// that array: no field that refers to an object written, no element of an array that may hold
/// one released, no code of the program run (`Keeps` with fields), and the local the place
/// starts from not moved (a move hands its count to what may drop it in the body; assigning it
/// is already an error while the loop iterates through it)?
pub(super) fn array_stays(cx: &Ctx, body: &Block, iter: &Expr) -> bool {
    let Some(root) = through_objects(iter) else {
        return false;
    };
    let mut k = Keeps::new(cx, true);
    visit_ref::block(body, &mut k);
    let mut a = Moves {
        local: root,
        hit: false,
    };
    visit_ref::block(body, &mut a);
    k.ok && !a.hit
}

/// The local an array place reached through at least one field starts from. An element on the
/// way (`xs[i].kids`) is not: the loop would read the place again with the index changed.
fn through_objects(e: &Expr) -> Option<crate::hir::LocalId> {
    let mut e = e;
    let mut steps = 0;
    loop {
        match &e.kind {
            E::Call {
                callee: Callee::Intrinsic(I::Share),
                args,
            } if args.len() == 1 => e = &args[0],
            E::Field { base, .. } => {
                steps += 1;
                e = base;
            }
            E::UnwrapSome(base, _) | E::UnwrapVariant { expr: base, .. } | E::Downcast(base) => {
                e = base
            }
            E::Local(l, _) => return (steps > 0).then_some(*l),
            _ => return None,
        }
    }
}

/// Finds a move of `local`.
struct Moves {
    local: crate::hir::LocalId,
    hit: bool,
}

impl Visit for Moves {
    fn expr(&mut self, e: &Expr) {
        if matches!(e.kind, E::Local(l, UseMode::Move) if l == self.local) {
            self.hit = true;
        }
    }
}

/// Visits a stretch of code: `ok` stays true while it leaves the elements of arrays in place
/// and runs no code of the program. With `fields`, also every object a field refers to
/// (`super::cursor_lets`): no field of a type that is not a plain value is written. A drop that
/// may be a value's last reference counts as code when the value may have a
/// `[Symbol.dispose]()` (`super::may_dispose`): a local assigned, a value bound or moved.
pub(super) struct Keeps<'a, 'm> {
    cx: &'a Ctx<'m>,
    fields: bool,
    pub ok: bool,
    disposes: FxHashMap<TyId, bool>,
}

impl<'a, 'm> Keeps<'a, 'm> {
    pub(super) fn new(cx: &'a Ctx<'m>, fields: bool) -> Self {
        Keeps {
            cx,
            fields,
            ok: true,
            disposes: FxHashMap::default(),
        }
    }

    fn disposes(&mut self, t: TyId) -> bool {
        let cx = self.cx;
        *self.disposes.entry(t).or_insert_with(|| may_dispose(cx, t))
    }

    /// Does `e` itself keep things in place (its operands are visited on their own)?
    fn keeps(&mut self, e: &Expr) -> bool {
        let cx = self.cx;
        match &e.kind {
            // A constructor is code of the program.
            E::Await(_) | E::New { .. } => false,
            E::Call {
                callee: Callee::Intrinsic(i),
                args,
            } => intrinsic_keeps(cx, *i, args),
            // A function, method or function value of the program: anything may run.
            E::Call { .. } => false,
            // `xs[i] = v` on an array that may hold the element releases the element it
            // overwrites; a local assigned drops its old value.
            E::Assign { place, .. } | E::CompoundAssign { place, .. } => match &place.kind {
                E::Index { base, .. } => !may_hold(cx, base.ty),
                E::Field { .. } if self.fields => plain(cx, place.ty),
                E::Local(..) => !self.disposes(place.ty),
                _ => true,
            },
            E::Local(_, UseMode::Move) => !self.disposes(e.ty),
            _ => true,
        }
    }
}

impl Visit for Keeps<'_, '_> {
    fn stmt(&mut self, s: &Stmt) {
        let init = match &s.kind {
            S::Let { init: Some(e), .. } | S::LetPat { init: e, .. } => e,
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

/// Does intrinsic `i` on `args` leave the elements in place? Only one that runs no code of the
/// program, and, on an array that may hold the elements, only one that reads it or adds to it.
fn intrinsic_keeps(cx: &Ctx, i: I, args: &[Expr]) -> bool {
    if matches!(i, I::Yield | I::YieldDelegate | I::YieldNow) {
        return false;
    }
    if !matches!(runs_program_code(i), Code::None) || writes_memory(i) {
        return false;
    }
    match args.first() {
        Some(a) if may_hold(cx, a.ty) => {
            matches!(i, I::ArrayPush | I::ArrayReserve | I::ArrayLen)
        }
        _ => true,
    }
}

/// May `t` be an array holding an element of the loop? Any array of elements that are not plain
/// values: the same array may be seen under a wider element type (`(N | null)[]`, an interface,
/// `any[]`).
fn may_hold(cx: &Ctx, t: TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::Array(e) => !plain(cx, *e),
        _ => false,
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
