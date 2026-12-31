//! The facts the lock checks go by, as numbers.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use super::{About, Fact, Known, Names};
use crate::any_iface_sites::Instance;
use crate::ctx::Ctx;
use crate::hir::DefId;
use crate::interface::Named;
use crate::module_state::{each_lock_fact, LockFact};

/// What body `d` says of locks ([`each_lock_fact`]), by names.
///
/// Where it takes a lock and which functions it makes or gives to others is `d`'s own, as is what is about its
/// own type parameters. The rest is what the program as a whole does: the same said by another function is
/// the same number.
pub(super) fn of(cx: &mut Ctx, d: DefId, known: &mut Known) -> Box<[Fact]> {
    let mut said = vec![];
    each_lock_fact(cx, d, &mut |cx, fact| {
        let mut n = Names::new(cx, known);
        said.push(number(&mut n, d, fact));
    });
    said.sort_unstable();
    said.dedup();
    said.into()
}

fn number(n: &mut Names, d: DefId, fact: LockFact) -> Fact {
    let mut s = DefaultHasher::new();
    let about = match fact {
        LockFact::With { callback, method } => {
            (0u8, n.def(d), n.code(callback), method).hash(&mut s);
            About::Lock
        }
        LockFact::Callback(c) => {
            (1u8, n.def(d), n.def(c)).hash(&mut s);
            About::Lock
        }
        LockFact::Makes(c) => {
            (0u8, n.def(d), n.def(c)).hash(&mut s);
            About::Made
        }
        LockFact::Gives { to, arg, given } => {
            (1u8, n.def(d), n.def(to), arg, given.map(|c| n.def(c))).hash(&mut s);
            About::Made
        }
        LockFact::Stores { field, given } => {
            (field, given.map(|c| n.def(c))).hash(&mut s);
            About::Stored
        }
        LockFact::Views { within, ty } => {
            (0u8, within.map(|w| n.def(w)), n.ty(ty)).hash(&mut s);
            About::View
        }
        LockFact::Instance { of_std, instance } => {
            instance_into(n, instance, &mut s);
            match of_std {
                true => About::OfStd,
                false => About::View,
            }
        }
        LockFact::Converts { from, to } => {
            (from.map(|t| n.ty(t)), to.map(|t| n.ty(t))).hash(&mut s);
            About::Converted
        }
        LockFact::Writes(t) => {
            n.def(t).hash(&mut s);
            About::Written
        }
    };
    about.fact(s.finish())
}

fn instance_into(n: &mut Names, instance: Instance, s: &mut DefaultHasher) {
    match instance {
        Instance::Of { within, def, targs } => {
            (1u8, within.map(|w| n.def(w)), n.def(def), n.tys(targs)).hash(s);
        }
        Instance::Through {
            within,
            iface,
            slot,
            args,
            own,
        } => {
            let whose = within.map(|w| n.def(w));
            (2u8, whose, n.def(iface), slot, n.tys(args), n.tys(own)).hash(s);
        }
        Instance::ByTable {
            within,
            class,
            slot,
        } => (3u8, within.map(|w| n.def(w)), n.ty(class), slot).hash(s),
    }
}

/// Each thing body `d` says by the program's own numbers, which tell all things apart, and as [`of`] has it:
/// for the compilers that compare the two ([`super::Record`]).
pub(super) fn by_ids(cx: &mut Ctx, d: DefId, known: &mut Known) -> Vec<(Fact, Fact)> {
    let mut said = vec![];
    each_lock_fact(cx, d, &mut |cx, fact| {
        let by_name = number(&mut Names::new(cx, known), d, fact);
        said.push((number_of_ids(d, fact), by_name));
    });
    said
}

fn number_of_ids(d: DefId, fact: LockFact) -> Fact {
    let mut s = DefaultHasher::new();
    std::mem::discriminant(&fact).hash(&mut s);
    let about = match fact {
        LockFact::With { callback, method } => {
            (d, crate::units::codec::shape_of(callback), method).hash(&mut s);
            About::Lock
        }
        LockFact::Callback(c) => {
            (d, c).hash(&mut s);
            About::Lock
        }
        LockFact::Makes(c) => {
            (d, c).hash(&mut s);
            About::Made
        }
        LockFact::Gives { to, arg, given } => {
            (d, to, arg, given).hash(&mut s);
            About::Made
        }
        LockFact::Stores { field, given } => {
            (field, given).hash(&mut s);
            About::Stored
        }
        LockFact::Views { within, ty } => {
            (within, ty).hash(&mut s);
            About::View
        }
        LockFact::Instance { of_std, instance } => {
            instance.hash(&mut s);
            match of_std {
                true => About::OfStd,
                false => About::View,
            }
        }
        LockFact::Converts { from, to } => {
            (from, to).hash(&mut s);
            About::Converted
        }
        LockFact::Writes(t) => {
            t.hash(&mut s);
            About::Written
        }
    };
    about.fact(s.finish())
}
