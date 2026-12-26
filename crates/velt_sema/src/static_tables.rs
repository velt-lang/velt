//! Which classes' objects answer for the class's static members (`body/expr/class_statics.rs`).
//!
//! One `x.constructor` of an `any` makes the object of every class of the program. An answer for
//! the static members holds each as an `any`: each may then be called with anything, which
//! changes what the program's own calls of it may be given, throw and take to another task. So a
//! class has it only where the program can get to its object: the program names the class where an
//! `any` is expected, or an object of the class may be in a dynamic value
//! (`ownership/local_async/dynamic_classes.rs`), whose `constructor` it is.
//!
//! The second is only known once the bodies are checked. A round takes a class as out of reach
//! until one before it found otherwise (`lazy_std::Assumed::static_tables`), and the object of
//! such a class stops the program with a `TypeError` that names the member asked for: never
//! a wrong value, should the types tell less than what runs. A class only goes from out of reach to
//! in reach, so the rounds end.

use rustc_hash::FxHashSet;

use crate::ctx::Ctx;
use crate::hir::DefId;

/// This round's state (module docs).
#[derive(Clone, Default)]
pub(crate) struct StaticTables {
    /// The keys ([`key`]) of the classes the rounds before found in reach.
    pub(crate) reached: FxHashSet<String>,
    /// The classes named where a dynamic value is expected.
    pub(crate) named: Vec<DefId>,
    /// The classes with static members whose object doesn't answer for them.
    pub(crate) without: Vec<DefId>,
    /// Those of `without` found in reach.
    pub(crate) late: Vec<DefId>,
}

impl StaticTables {
    /// Is there a class whose object is taken as out of reach?
    pub(crate) fn asks(&self) -> bool {
        !self.without.is_empty()
    }
}

/// The key of class `d` that stays the same from round to round: its module and name.
fn key(cx: &Ctx, d: DefId) -> Option<String> {
    let a = cx.adt(d)?;
    Some(format!("{}::{}", cx.modules[a.module].path, a.qual_name))
}

impl Ctx<'_> {
    /// The program names class `d` where a dynamic value is expected.
    pub(crate) fn note_named_class(&mut self, d: DefId) {
        let tables = &mut self.objects.static_tables;
        if !tables.named.contains(&d) {
            tables.named.push(d);
        }
        if tables.without.contains(&d) && !tables.late.contains(&d) {
            tables.late.push(d);
        }
    }

    /// Does the object of class `d`, which has static members, answer for them, as far as this
    /// round assumes (module docs)?
    pub(crate) fn has_static_table(&mut self, d: DefId) -> bool {
        let known = self.objects.static_tables.named.contains(&d)
            || key(self, d).is_some_and(|k| self.objects.static_tables.reached.contains(&k));
        if !known && !self.objects.static_tables.without.contains(&d) {
            self.objects.static_tables.without.push(d);
        }
        known
    }

    /// The classes of which an object may be in a dynamic value; `None`: any may.
    pub(crate) fn note_dynamic_classes(&mut self, held: Option<FxHashSet<DefId>>) {
        let tables = &mut self.objects.static_tables;
        for &d in &tables.without {
            let reached = held.as_ref().is_none_or(|h| h.contains(&d));
            if reached && !tables.late.contains(&d) {
                tables.late.push(d);
            }
        }
    }
}

/// Starts a round with the classes the rounds before found in reach.
pub(crate) fn assume(cx: &mut Ctx, reached: &[String]) {
    cx.objects.static_tables.reached = reached.iter().cloned().collect();
}

/// Did this round find classes in reach that it took as out of it? They are added to `reached`.
pub(crate) fn grown(cx: &Ctx, reached: &mut Vec<String>) -> bool {
    let before = reached.len();
    for &d in &cx.objects.static_tables.late {
        reached.extend(key(cx, d).filter(|k| !reached.contains(k)));
    }
    reached.len() > before
}

// The encoding of a finished unit (`units::codec`): every field, so a new one fails to build.
crate::units::codec::structs! {
    StaticTables { reached, named, without, late, }
}
