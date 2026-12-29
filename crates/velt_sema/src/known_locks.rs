//! The locks' classes (`Mutex`, `RwLock`), and whether a value's type reaches a lock: such a value
//! is read only under its lock, so it can't convert to `any` or cross where a copy would read it
//! unlocked.

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{AdtKind, DefId, TyId, TyKind};
use crate::known::PreludeClass;

impl Ctx<'_> {
    /// `struct Mutex<T> { lock: u64; value: T }` from the prelude.
    pub fn mutex_ty(&self) -> Option<DefId> {
        self.prelude_class(PreludeClass::Mutex)
    }

    /// `struct RwLock<T> { lock: u64; value: T }` from the prelude.
    pub fn rwlock_ty(&self) -> Option<DefId> {
        self.prelude_class(PreludeClass::RwLock)
    }

    /// `T` of a `Mutex<T>` or `RwLock<T>` receiver, or a `shared` one: a lock word and a value,
    /// reached only through the lock.
    pub fn mutex_value(&self, t: TyId) -> Option<TyId> {
        let m = match self.ty.kind(t) {
            TyKind::Shared(inner) => *inner,
            _ => t,
        };
        match self.ty.kind(m) {
            TyKind::Adt(d, args) if Some(*d) == self.mutex_ty() || Some(*d) == self.rwlock_ty() => {
                args.first().copied()
            }
            _ => None,
        }
    }

    /// Is `t` an `RwLock<T>` or `shared<RwLock<T>>`?
    pub fn is_rwlock(&self, t: TyId) -> bool {
        let m = match self.ty.kind(t) {
            TyKind::Shared(inner) => *inner,
            _ => t,
        };
        matches!(self.ty.kind(m), TyKind::Adt(d, _) if Some(*d) == self.rwlock_ty())
    }

    /// Does a value of type `t` reach a `Mutex` or `RwLock`, whose value is read only under
    /// its lock (through a `shared`, a field, an element or a payload)? Interface and `any`
    /// values are not looked into: what they hold was checked when it went in.
    pub fn holds_lock(&mut self, t: TyId) -> bool {
        self.holds_lock_in(
            t,
            LockWalk::All,
            None,
            &mut rustc_hash::FxHashSet::default(),
        )
    }

    /// [`Self::holds_lock`], where a class's private `#` field counts only for a lock in it that
    /// is not behind a `shared`: what a value held as `any` can be read through (printed,
    /// compared, written as JSON, its members named) never reaches a `#` field, as in
    /// JavaScript, but a copy of the value made through `any` (a cast back with a `Proxy` in the
    /// program, a send to another worker) copies an unshared lock, while every copy shares a
    /// `shared` one. An `AbortSignal` (its `#cell`, a `shared<Mutex<…>>`) or a `Request` holding
    /// one is such a value.
    pub fn holds_visible_lock(&mut self, t: TyId) -> bool {
        self.holds_lock_in(
            t,
            LockWalk::Visible,
            None,
            &mut rustc_hash::FxHashSet::default(),
        )
    }

    /// Does a value of type `t` reach a `Mutex` or `RwLock` not behind a `shared` (a class's
    /// `#` fields included), also through what `hiding` lists (`crate::weak_threads`): an
    /// interface or base-class value some lock-holding type converts to, or a function value
    /// that may be a closure capturing a lock. A copy of the value for another task holds a
    /// second lock of its own, while every copy shares a `shared` one (#4855).
    pub(crate) fn holds_unshared_lock_with(&mut self, t: TyId, hiding: &LockHiding) -> bool {
        let mut seen = rustc_hash::FxHashSet::default();
        self.holds_lock_in(t, LockWalk::Unshared, Some(hiding), &mut seen)
    }

    fn holds_lock_in(
        &mut self,
        t: TyId,
        walk: LockWalk,
        hiding: Option<&LockHiding>,
        seen: &mut rustc_hash::FxHashSet<(TyId, LockWalk)>,
    ) -> bool {
        if !seen.insert((t, walk)) || self.dynamic(t).is_some() {
            return false;
        }
        let parts: Vec<(TyId, LockWalk)> = match self.ty.kind(t).clone() {
            // A value of an interface or base class some lock-holding type converts to.
            TyKind::Adt(d, _) | TyKind::Dyn(d, _)
                if hiding.is_some_and(|h| h.defs.contains(&d)) =>
            {
                return true
            }
            TyKind::Dyn(_, args) if hiding.is_some() => {
                args.into_iter().map(|a| (a, walk)).collect()
            }
            // A closure capturing a lock, or a function value one may be.
            TyKind::Closure(n) if hiding.is_some() => {
                return hiding.is_some_and(|h| h.closures.contains(&n))
            }
            TyKind::FnPtr { params, ret, .. } if hiding.is_some() => {
                return hiding.is_some_and(|h| h.fits_fn(self, &params, ret))
            }
            TyKind::Dyn(..) | TyKind::FnPtr { .. } | TyKind::Closure(_) | TyKind::Param(_) => {
                return false
            }
            // The error of a promise that says nothing: what a spawned call is known to throw
            // crosses by itself (`crate::spawned_errors`).
            TyKind::Promise(v, e) if self.ty.table.one_error == Some(e) => vec![(v, walk)],
            // Every copy of a `shared` shares its lock.
            TyKind::Shared(_) if walk == LockWalk::Unshared => return false,
            TyKind::Adt(d, _) if Some(d) == self.mutex_ty() || Some(d) == self.rwlock_ty() => {
                return true
            }
            // A growing type: the walk stops and `crate::expansive_types` reports it
            // (`ObjectState::expansive_cut`). A deep type that is not one is walked to its end.
            TyKind::Adt(d, args) if self.grows_without_end(d, &args) => {
                self.objects.expansive_cut = Some(d);
                return false;
            }
            TyKind::Adt(d, args) => {
                let tys: Vec<(TyId, LockWalk)> = match &self.info[d.0 as usize] {
                    DefInfo::Adt(a) => (a.fields.iter())
                        .map(|f| {
                            let private = a.kind == AdtKind::Class && f.name.starts_with('#');
                            match walk {
                                LockWalk::Visible if private => (f.ty, LockWalk::Unshared),
                                _ => (f.ty, walk),
                            }
                        })
                        .collect(),
                    DefInfo::Enum(e) => e
                        .variants
                        .iter()
                        .flat_map(|v| v.payload.iter().map(|&p| (p, walk)))
                        .collect(),
                    _ => vec![],
                };
                tys.into_iter()
                    .map(|(f, w)| (self.subst(f, &args), w))
                    .collect()
            }
            k => (crate::types::contents(&k).into_iter())
                .map(|p| (p, walk))
                .collect(),
        };
        parts
            .into_iter()
            .any(|(p, w)| self.holds_lock_in(p, w, hiding, seen))
    }
}

/// What may hide a lock not behind a `shared` from a value's written type
/// ([`Ctx::holds_unshared_lock_with`]).
#[derive(Default)]
pub(crate) struct LockHiding {
    /// Interfaces and base classes some lock-holding type converts to.
    pub defs: rustc_hash::FxHashSet<DefId>,
    /// The program's closures that capture a lock (a capture whose type holds one).
    pub closures: rustc_hash::FxHashSet<DefId>,
    /// Their signatures: parameter types, the result, and whether the closure is async (its
    /// function type's result is then a promise of that result).
    pub sigs: Vec<(Vec<TyId>, TyId, bool)>,
}

impl LockHiding {
    /// May a function value of a type with `params` and `ret` be one of the closures: a
    /// closure with those parameters and that result? (Its type says nothing of what it
    /// captures, so every closure that could be the value counts.)
    pub(crate) fn fits_type(&self, cx: &Ctx, t: TyId) -> bool {
        match cx.ty.kind(t) {
            TyKind::FnPtr { params, ret, .. } => self.fits_fn(cx, params, *ret),
            _ => false,
        }
    }

    fn fits_fn(&self, cx: &Ctx, params: &[TyId], ret: TyId) -> bool {
        self.sigs.iter().any(|(ps, r, is_async)| {
            ps.len() == params.len()
                && ps.iter().zip(params).all(|(&p, &q)| fits(cx, p, q))
                && match (is_async, cx.ty.kind(ret)) {
                    (true, TyKind::Promise(v, _)) => fits(cx, *r, *v),
                    (true, _) => false,
                    (false, _) => fits(cx, *r, ret),
                }
        })
    }
}

/// Does a closure's parameter or result type `own` fit `t` in a function type: the same type,
/// or one with type parameters that a generic closure's instantiation may make `t`. Its shape
/// is matched with the parameters as any type (`T[]` fits `string[]`, not `string`, #4915).
/// Where an instantiation may rewrite the shape (a union or an object type with a parameter in
/// it, whose members or fields the argument changes), a type with parameters fits any type.
fn fits(cx: &Ctx, own: TyId, t: TyId) -> bool {
    fits_at(cx, own, t, 0)
}

/// How deeply [`fits`] matches shapes; past it a type with parameters fits.
const MAX_FIT_DEPTH: u32 = 16;

fn fits_at(cx: &Ctx, own: TyId, t: TyId, depth: u32) -> bool {
    if own == t {
        return true;
    }
    let mut ps = vec![];
    crate::types::collect_params(&cx.ty, own, &mut ps);
    if ps.is_empty() {
        return false;
    }
    let (ko, kt) = (cx.ty.kind(own), cx.ty.kind(t));
    if matches!(ko, TyKind::Param(_)) || depth > MAX_FIT_DEPTH || !rigid(cx, ko) {
        return true;
    }
    // The same kind of type around different parts: compared with every part blanked.
    let blank = cx.ty.never;
    let head = |k: &TyKind| crate::types::map_children(k, &mut |_| blank);
    if head(ko) != head(kt) {
        return false;
    }
    let (po, pt) = (crate::types::children(ko), crate::types::children(kt));
    po.len() == pt.len()
        && po
            .iter()
            .zip(&pt)
            .all(|(&a, &b)| fits_at(cx, a, b, depth + 1))
}

/// Does every instantiation of a type of kind `k` keep its shape: an array, map, result,
/// promise, tuple, function type, interface, or a class or struct (not an object type or a
/// union, which an argument may rewrite, nor an option, whose payload may be an option)?
fn rigid(cx: &Ctx, k: &TyKind) -> bool {
    match k {
        TyKind::Array(_)
        | TyKind::Map(..)
        | TyKind::Result(..)
        | TyKind::Promise(..)
        | TyKind::Tuple(_)
        | TyKind::FnPtr { .. }
        | TyKind::Dyn(..) => true,
        TyKind::Adt(d, _) => cx.adt(*d).is_some_and(|a| a.kind != AdtKind::Anon),
        _ => false,
    }
}

/// What [`Ctx::holds_lock`]'s walk counts.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum LockWalk {
    /// Every lock.
    All,
    /// Every lock, and inside a class's `#` field only one not behind a `shared` (`Unshared`).
    Visible,
    /// Only a lock not behind a `shared`.
    Unshared,
}
