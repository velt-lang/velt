//! Values frozen at run time (#2623): `Object.freeze(x)` of a value made before, whose type the
//! program writes, or whose values reach `Object.isFrozen`. Node throws a `TypeError` on a write
//! to a frozen object's field, so such a type keeps a mark on each object (`RC_FROZEN` in its
//! count word, rt_abi.md "Counted objects"): `Intrinsic::Freeze` sets it, `Intrinsic::IsFrozen`
//! reads it, and every field write of the type tests it first and calls std's
//! `frozenWriteError`, whose `TypeError` is a runtime fault outside the typed throw sets: a
//! `catch` of the same function catches it, and it ends the program anywhere else
//! (`body::expr::catch_any`, owner decision q105).
//!
//! Which types need the mark is known once every body is checked (`object_copies::check`
//! gathers the writes and the `Object.freeze` sites), so a program that finds such types is
//! checked again with them known, as for the other facts a round learns too late
//! (`crate::rounds`): their keys ride in `lazy_std::Assumed::frozen`, and in that round
//! [`Ctx::frozen_checked`] makes each write of one tested and `Object.freeze` sets the mark. The
//! set is closed over the types sharing a value's storage (`object_copies::related`), so a
//! write through a view type is tested too (`hir::Program::freezable`).
//!
//! A write through `any`, or through a record that may be a view of an object an `any` holds,
//! reaches such a type's objects through its write glue, which tests the mark too (step 2 of
//! #2623, `velt_vir` `any_set.rs`): the field is not written, and the write site throws the same
//! `TypeError`.
//!
//! Arrays (#3513) are keyed by their element type (`frozen_array.rs`); lowering finds their types.
//!
//! A type is freezable when it is an object type without type parameters (not a class, nor a
//! generic object type: those keep the "not supported yet" error), or the hidden type of an
//! object literal with methods without type parameters (`Ctx::marked_literal`) frozen as its
//! interface value, whose objects only the interface and `any` write
//! (`object_views::check_frozen`): `Object.freeze` sets the mark through the interface value
//! (velt_vir `frozen_mark.rs`).

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::{DefId, TyId, TyKind};

impl Ctx<'_> {
    /// The key of object type `d` that stays the same from round to round (a `DefId` of an
    /// anonymous type may not): the type as shown, over its type parameters. Two types shown
    /// the same way share a key, so both are freezable: that only tests more writes.
    pub(crate) fn frozen_key(&mut self, d: DefId) -> Option<String> {
        let n = self.adt(d)?.generics.names.len();
        let args: Vec<TyId> = (0..n as u32).map(|i| self.ty.param(i)).collect();
        let t = self.ty.intern(TyKind::Adt(d, args));
        // Over the def's own parameters, shown without the names a function being checked gives
        // its own (`display_params`): the same key in a generic body and after it.
        let names = std::mem::take(&mut self.display_params);
        let key = self.display(t);
        self.display_params = names;
        Some(key)
    }

    /// Is `t` (an object type, or the payload of `T | null` of one) one this round tests the
    /// writes of: a freezable type (module docs)?
    pub(crate) fn frozen_checked(&mut self, t: TyId) -> bool {
        if self.objects.frozen_keys.is_empty() {
            return false;
        }
        let t = self.ty.opt_payload(t).unwrap_or(t);
        let TyKind::Adt(d, _) = *self.ty.kind(t) else {
            return false;
        };
        if !self.is_object_type(t) && !self.marked_literal(t) {
            return false;
        }
        let Some(key) = self.frozen_key(d) else {
            return false;
        };
        self.objects.frozen_keys.contains(&key)
    }

    /// Is `t` the hidden struct of an object literal with methods, without type parameters
    /// (`Ctx::literal_struct`), that stays a struct (no method uses `this`, which makes it a
    /// class): its objects can keep a mark when its interface value is frozen (module docs).
    pub(crate) fn marked_literal(&self, t: TyId) -> bool {
        self.literal_struct(t)
            && matches!(self.ty.kind(t), TyKind::Adt(d, _)
                if self.adt(*d).is_some_and(|a| a.kind == crate::hir::AdtKind::Struct))
    }

    /// Can values of `t` carry a frozen mark: an object type (module docs)?
    pub(crate) fn may_be_freezable(&mut self, t: TyId) -> bool {
        let t = self.ty.opt_payload(t).unwrap_or(t);
        matches!(self.ty.kind(t), TyKind::Adt(..)) && self.is_object_type(t)
    }

    /// Record object type `t` (with the types sharing its storage) as freezable, for the next
    /// round's check (module docs).
    pub(crate) fn found_freezable(&mut self, t: TyId) {
        let t = self.ty.opt_payload(t).unwrap_or(t);
        let TyKind::Adt(d, _) = *self.ty.kind(t) else {
            return;
        };
        if let Some(key) = self.frozen_key(d) {
            self.objects.frozen_found.insert(key);
        }
    }
}

/// Close the freezable types found this round over the object types sharing their storage
/// (`object_copies::related`), for the next round (module docs).
pub(crate) fn close_over_views(cx: &mut Ctx, found: &[TyId]) {
    if found.is_empty() {
        return;
    }
    let defs: Vec<DefId> = (crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT)
        .into_iter())
    .map(|i| DefId(i as u32))
    .collect();
    let mut objects = vec![];
    for d in defs {
        // A generic one over its own type parameters: the key covers every instance.
        let Some(n) = cx.adt(d).map(|a| a.generics.names.len()) else {
            continue;
        };
        let args: Vec<TyId> = (0..n as u32).map(|i| cx.ty.param(i)).collect();
        let t = cx.ty.intern(TyKind::Adt(d, args));
        if cx.is_object_type(t) {
            objects.push(t);
        }
    }
    for &f in found {
        cx.found_freezable(f);
        for &o in &objects {
            if o != f && crate::object_copies::related(cx, o, f) {
                cx.found_freezable(o);
            }
        }
    }
}

/// The program's freezable types (`hir::Program::freezable`): the object types whose keys this
/// round assumed.
pub(crate) fn finish(cx: &mut Ctx) {
    if cx.objects.frozen_keys.is_empty() {
        return;
    }
    let mut generic_fields: Vec<Vec<String>> = vec![];
    for i in crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT) {
        let d = DefId(i as u32);
        let Some(n) = cx.adt(d).map(|a| a.generics.names.len()) else {
            continue;
        };
        let args: Vec<TyId> = (0..n as u32).map(|i| cx.ty.param(i)).collect();
        let t = cx.ty.intern(TyKind::Adt(d, args));
        if (cx.is_object_type(t) || cx.marked_literal(t))
            && cx
                .frozen_key(d)
                .is_some_and(|k| cx.objects.frozen_keys.contains(&k))
        {
            cx.objects.freezable.insert(d);
            // Each value has a count word for the mark (hir_encodings.md "Sharing"); of a
            // generic object type, each instance's (velt_vir `Boxing::initial`).
            if !cx.counted_objects.contains(&t) {
                cx.counted_objects.push(t);
            }
            if n > 0 {
                let mut names: Vec<String> = (cx.adt(d).into_iter())
                    .flat_map(|a| a.fields.iter().map(|f| f.name.clone()))
                    .collect();
                names.sort();
                generic_fields.push(names);
            }
        }
    }
    if generic_fields.is_empty() {
        return;
    }
    // Lowering lays out an instance of a generic object type as the object type of its shape
    // when the program has one (velt_vir `Cx::canon`): those with the same fields keep the mark
    // too (sharing a key with an instance only tests more writes).
    for i in crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT) {
        let d = DefId(i as u32);
        let Some(a) = cx.adt(d) else {
            continue;
        };
        if !a.generics.names.is_empty() || cx.objects.freezable.contains(&d) {
            continue;
        }
        let mut names: Vec<String> = a.fields.iter().map(|f| f.name.clone()).collect();
        names.sort();
        let t = cx.ty.intern(TyKind::Adt(d, vec![]));
        if cx.is_object_type(t) && generic_fields.contains(&names) {
            cx.objects.freezable.insert(d);
            if !cx.counted_objects.contains(&t) {
                cx.counted_objects.push(t);
            }
            // Its writes test the mark from the next round on (`Ctx::frozen_checked`), as those
            // of an object type a frozen one is related to (`close_over_views`).
            cx.found_freezable(t);
        }
    }
}

/// Did this round find freezable types the round didn't know (`Assumed::frozen`)? Then they
/// are assumed from the next round on, which is checked again (`crate::rounds`).
pub(crate) fn grown(cx: &mut Ctx, assumed: &mut Vec<String>) -> bool {
    let found = std::mem::take(&mut cx.objects.frozen_found);
    let new: Vec<String> = found.into_iter().filter(|k| !assumed.contains(k)).collect();
    if new.is_empty() {
        return false;
    }
    assumed.extend(new);
    assumed.sort();
    true
}

/// Start a round with the freezable types the rounds before found (`Assumed::frozen`).
pub(crate) fn assume(cx: &mut Ctx, assumed: &[String]) {
    cx.objects.frozen_keys = assumed.iter().cloned().collect::<FxHashSet<_>>();
}
