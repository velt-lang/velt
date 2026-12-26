//! A read of a field a constructor has not assigned yet, reached through `this` once it escaped
//! (#4082). JavaScript reads `undefined` there, and a member of it, or a call of it, throws a
//! `TypeError`. The program compiles, as tsc accepts it; where the field's type has no empty
//! value (a class instance, a `Map`, a function) its slot holds nothing, so such a read stops the
//! program with that `TypeError`'s text instead (the owner's decision). An interface, `object` or
//! `Function` field is one too (#4273). A number, string, array or
//! nullable field reads its zero, as the classes docs describe.
//!
//! The constructor's own reads of `this.f` before the assignment are refused (TS2565,
//! [`ReadFlow`]). Once `this` escapes the constructor's straight-line code (a closure made there, a
//! method called on it, `this` handed to a function or another constructor) before such a field is
//! assigned, any code may read it unset: the field is marked (`hir::Program::unset_fields`), and
//! lowering tests the slot at every read of it, whatever the syntax (a member, a destructuring, an
//! alias, another constructor, a generic function), and stops with the `TypeError` where it holds
//! nothing. A base constructor that lets `this` escape marks every subclass's own fields too, which
//! are unassigned while it runs as their `super(...)`. No call graph is followed. A field of a type
//! parameter is marked, and lowering tests it only where it is instantiated with one of those
//! types.

mod flow;

pub(crate) use flow::{children, meet, ReadFlow};

use crate::ctx::Ctx;
use crate::hir::{Callee, DefId, Expr, ExprKind as E, LocalId};

/// What a call on `this` runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// A method called directly.
    Method(DefId),
    /// A virtual call of the receiver class's slot.
    Slot(u32),
    /// Constructor `def` itself (no call): where `this` escapes it (`ThisCall::escapes`).
    Ctor(DefId),
}

/// A call on `this` in the constructor of `class`, with the own fields (their indexes) not
/// assigned on every path to it; for [`Target::Ctor`], the fields not assigned where `this`
/// escapes.
#[derive(Clone, Debug)]
pub(crate) struct ThisCall {
    pub class: DefId,
    pub target: Target,
    pub unassigned: Vec<u32>,
    /// For [`Target::Ctor`]: `this` escapes the constructor's straight-line code somewhere,
    /// while every subclass's own fields are unassigned (it runs as their `super(...)`).
    pub escapes: bool,
}

/// The call `x` makes on the local `this`, if it is one.
pub(crate) fn this_call(x: &Expr, this: LocalId) -> Option<Target> {
    let E::Call { callee, args } = &x.kind else {
        return None;
    };
    if !args.first().is_some_and(|a| is_this(a, this)) {
        return None;
    }
    match callee {
        Callee::Def(d, _) => Some(Target::Method(*d)),
        Callee::Virtual { slot } => Some(Target::Slot(*slot)),
        _ => None,
    }
}

fn is_this(e: &Expr, this: LocalId) -> bool {
    match &e.kind {
        E::Local(l, _) => *l == this,
        E::Upcast(x) => is_this(x, this),
        _ => false,
    }
}

/// Marks the fields of [`ThisCall`]'s escapes (module docs) in `Ctx::unset_fields`, for the class
/// and each of its subclasses, which read them at the same index.
pub(crate) fn check(cx: &mut Ctx) {
    let calls = std::mem::take(&mut cx.ctor_this_calls);
    let mut marked: Vec<(DefId, u32)> = vec![];
    // The classes that extend another, looked for once.
    let mut derived: Option<Vec<DefId>> = None;
    for call in calls {
        let Target::Ctor(_) = call.target else {
            continue;
        };
        for &f in &call.unassigned {
            if holds_no_value(cx, call.class, f) {
                marked.push((call.class, f));
            }
        }
        if call.escapes {
            let derived = derived.get_or_insert_with(|| derived_classes(cx));
            for (sub, fields) in subclass_fields(cx, call.class, derived) {
                marked.extend(fields.into_iter().map(|f| (sub, f)));
            }
        }
    }
    if marked.is_empty() {
        return;
    }
    // Each class's subclasses, which hold its fields at the same indexes.
    let classes = derived.unwrap_or_else(|| derived_classes(cx));
    for (class, f) in marked {
        cx.unset_fields.insert((class, f));
        for &sub in &classes {
            if is_subclass(cx, sub, class) {
                cx.unset_fields.insert((sub, f));
            }
        }
    }
}

/// The classes that extend another, in definition order: by units, std's of the modules the program
/// loads, as a whole-program check has them (reading another decodes it).
fn derived_classes(cx: &Ctx) -> Vec<DefId> {
    (crate::body::lazy_std::defs_of(cx, crate::units::kind::ADT).into_iter())
        .map(|i| DefId(i as u32))
        .filter(|&d| cx.adt(d).is_some_and(|a| a.base.is_some()))
        .collect()
}

/// The own fields of each of the classes `derived` that extends `class` ([`is_subclass`]) that hold
/// no value before they are assigned.
fn subclass_fields(cx: &Ctx, class: DefId, derived: &[DefId]) -> Vec<(DefId, Vec<u32>)> {
    let mut out = vec![];
    for &sub in derived {
        if !is_subclass(cx, sub, class) {
            continue;
        }
        let Some(a) = cx.adt(sub) else { continue };
        let fields: Vec<u32> = (a.own_fields_start..a.fields.len())
            .map(|f| f as u32)
            .filter(|&f| holds_no_value(cx, sub, f))
            .collect();
        if !fields.is_empty() {
            out.push((sub, fields));
        }
    }
    out
}

/// Is `d` a (transitive) subclass of `of`?
fn is_subclass(cx: &Ctx, d: DefId, of: DefId) -> bool {
    let mut cur = d;
    for _ in 0..64 {
        let Some(b) = cx.adt(cur).and_then(|a| a.base) else {
            return false;
        };
        let Some((b, _)) = cx.class_of(b) else {
            return false;
        };
        if b == of {
            return true;
        }
        cur = b;
    }
    false
}

/// Does the slot of field `f` of `class` hold no value before the field is assigned: is it a
/// class instance, a `Map`, a function or an interface value (`dyn_slot`), whose set value never
/// has 0 in its first word? Only those reads are tested. Any other type keeps the zero read (a
/// number, `false`, `""`, an empty array, `null`, an enum's or a tuple's zero; docs: classes). A
/// type parameter is tested, and lowering keeps the test only where it is one of the first kind.
fn holds_no_value(cx: &Ctx, class: DefId, f: u32) -> bool {
    let Some(fl) = cx.adt(class).and_then(|a| a.fields.get(f as usize)) else {
        return false;
    };
    use crate::hir::TyKind as T;
    match cx.ty.kind(fl.ty) {
        // A class instance; an object type too, tested where it holds a slot type (velt_vir
        // `slot_part`, #4298), and a union, tested where a member is of a slot type (velt_vir
        // `unset_member`, #4191). Not an enum.
        T::Adt(d, _) => cx.adt(*d).is_some() || cx.enum_info(*d).is_some_and(|e| e.is_union),
        // A type parameter: tested where it is one of those (velt_vir `field_unset`).
        T::Map(..) | T::FnPtr { .. } | T::Closure(_) | T::Param(_) => true,
        // An `any` or `unknown` too (#4285), whose zero isn't a value (its descriptor is null):
        // lowering gives it `undefined` where the object is allocated (velt_vir
        // `unset_dynamic_fields`).
        T::Dyn(..) => true,
        // An array, a tuple, a promise, a symbol or a shared cell: lowering tests the slot
        // where the value is a pointer there (a boxed array, a tuple holding one; velt_vir
        // `unset_slot_ty`), else the field reads its zero as before.
        T::Array(_) | T::Tuple(_) | T::Promise(..) | T::Symbol | T::Shared(_) => true,
        _ => false,
    }
}

/// Is `h` a field read of an interface value (`dyn_slot`) or a function, which a constructor may
/// leave unset: a test folded from its type (`typeof`, truthiness) keeps the read, so that
/// lowering tests it where the field is one (`Program::unset_fields`), as it does for a class
/// field. Elsewhere the kept read emits nothing.
pub(crate) fn kept_field_read(cx: &Ctx, h: &Expr) -> bool {
    use crate::hir::TyKind as T;
    let slot = matches!(cx.ty.kind(h.ty), T::FnPtr { .. } | T::Closure(_)) || dyn_slot(cx, h.ty);
    matches!(h.kind, E::Field { .. }) && slot
}

/// Is `h` a place whose read a folded test may drop: not a [`kept_field_read`].
pub(crate) fn folds_away(cx: &Ctx, h: &Expr) -> bool {
    crate::body::places::is_place(h) && !kept_field_read(cx, h)
}

/// Is `t` an interface value whose data pointer is never 0 once set (#4273): an interface,
/// `object` or `Function`, which hold an object or a box. Not `any` or `unknown`, which may hold
/// a primitive in their first word.
pub(crate) fn dyn_slot(cx: &Ctx, t: crate::hir::TyId) -> bool {
    let crate::hir::TyKind::Dyn(d, _) = cx.ty.kind(t) else {
        return false;
    };
    cx.any
        .as_ref()
        .is_none_or(|a| *d != a.any && *d != a.unknown)
}
