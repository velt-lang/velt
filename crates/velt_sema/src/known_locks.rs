//! Whether a value's type reaches a lock (`Mutex`, `RwLock`): such a value is read only under
//! its lock, so it can't convert to `any` or cross where a copy would read it unlocked.

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{AdtKind, TyId, TyKind};

impl Ctx<'_> {
    /// Does a value of type `t` reach a `Mutex` or `RwLock`, whose value is read only under
    /// its lock (through a `shared`, a field, an element or a payload)? Interface and `any`
    /// values are not looked into: what they hold was checked when it went in.
    pub fn holds_lock(&mut self, t: TyId) -> bool {
        self.holds_lock_in(t, LockWalk::All, &mut rustc_hash::FxHashSet::default())
    }

    /// [`Self::holds_lock`], where a class's private `#` field counts only for a lock in it that
    /// is not behind a `shared`: what a value held as `any` can be read through (printed,
    /// compared, written as JSON, its members named) never reaches a `#` field, as in
    /// JavaScript, but a copy of the value made through `any` (a cast back with a `Proxy` in the
    /// program, a send to another worker) copies an unshared lock, while every copy shares a
    /// `shared` one. An `AbortSignal` (its `#cell`, a `shared<Mutex<…>>`) or a `Request` holding
    /// one is such a value.
    pub fn holds_visible_lock(&mut self, t: TyId) -> bool {
        self.holds_lock_in(t, LockWalk::Visible, &mut rustc_hash::FxHashSet::default())
    }

    fn holds_lock_in(
        &mut self,
        t: TyId,
        walk: LockWalk,
        seen: &mut rustc_hash::FxHashSet<(TyId, LockWalk)>,
    ) -> bool {
        if !seen.insert((t, walk)) || self.dynamic(t).is_some() {
            return false;
        }
        let parts: Vec<(TyId, LockWalk)> = match self.ty.kind(t).clone() {
            TyKind::Dyn(..) | TyKind::FnPtr { .. } | TyKind::Closure(_) | TyKind::Param(_) => {
                return false
            }
            // Every copy of a `shared` shares its lock.
            TyKind::Shared(_) if walk == LockWalk::Unshared => return false,
            TyKind::Adt(d, _) if Some(d) == self.mutex_ty() || Some(d) == self.rwlock_ty() => {
                return true
            }
            // A growing type: the walk stops and `crate::expansive_types` reports it
            // (`ObjectState::expansive_cut`). A deep type that is not one is walked to its end.
            TyKind::Adt(d, args) if self.ty.args_too_deep(&args) && self.expansive(d) => {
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
            .any(|(p, w)| self.holds_lock_in(p, w, seen))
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
