//! Errors that no round of the check takes away (`crate::rounds`).
//!
//! A program with errors is checked again in several ways, each for errors that come from what the
//! check assumed: without variables for what function types throw (`throws::vars`), without the
//! errors of calls through `any`, with array literals that keep their literal types
//! (`body/retries.rs`), and so on. Each is a check of the whole program, and most errors are none of
//! these: a `string` where a `number` is expected, or a name or a class's member that isn't there, is
//! the same in every round. A check whose errors are all such reports them at once: a program costs with a type error
//! what it costs without, as a person who types expects of it, and no error is shown beside them that
//! only a round's assumptions made.
//!
//! An error counts as settled where it is reported, with the types at hand. When in doubt it doesn't:
//! then the program is checked again, as for any other error.

use rustc_hash::{FxHashMap, FxHashSet};

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::error_message;
use crate::hir::{TyId, TyKind};
use crate::object_copies::left_out;

/// The settled errors reported so far, each by where it is and what it says: a check that is rolled
/// back drops its reports, not these, and may report another error at the place.
#[derive(Clone, Default)]
pub(crate) struct Settled<'m> {
    always: FxHashSet<Key>,
    /// Those that are settled unless something else in the program may take them away.
    unless: FxHashMap<Key, Unless>,
    /// The errors there were once the bodies were checked, before any generated code was read
    /// (`crate::rounds` `errors::refused`).
    pub(crate) of_bodies: Vec<crate::rounds::Error>,
    /// Where the program wrote types (`crate::closed_types`).
    pub(crate) types: crate::closed_types::WrittenAt<'m>,
}

type Key = (Span, String, Option<String>);

fn key(d: &Diagnostic) -> Option<Key> {
    let at = d.labels.first()?.span;
    Some((at, d.message.clone(), d.notes.first().cloned()))
}

/// What may take an error away in another round.
#[derive(Clone, Copy)]
struct Unless {
    /// A type guard that narrows the value (`body/asked_guards.rs`).
    guard: Guard,
    /// An object literal that lost a field in this round, checked as this type
    /// (`object_copies::left_out`): it may keep the field in another.
    lost: Option<TyId>,
}

/// Which type guards may narrow the value an error is about.
#[derive(Clone, Copy, PartialEq)]
enum Guard {
    None,
    /// One before it in its file: the value's type is written where it is.
    Before,
    /// Any of the program: its type may come from anywhere.
    Any,
}

/// What a value of a type is, for types that differ in it in every round.
#[derive(Clone, Copy, PartialEq)]
enum Sort {
    Str,
    Num,
    Bool,
    Object,
    Array,
}

impl Ctx<'_> {
    /// `d`, about to be reported, is an error no round takes away.
    pub(crate) fn settle(&mut self, d: &Diagnostic) {
        self.settled_errors.always.extend(key(d));
    }

    /// `d`, about to be reported, is about a value whose type is written: at most a type guard before
    /// it takes the error away, or, when it is that an object of type `lost` lacks a field, a literal
    /// that keeps the field in another round.
    pub(crate) fn settle_written(&mut self, d: &Diagnostic, lost: Option<TyId>) {
        self.settle_unless(d, Guard::Before, lost);
    }

    /// `d`, about to be reported, says that an object literal has a field too many or too few for `t`,
    /// a type with a name.
    pub(crate) fn settle_fields(&mut self, d: &Diagnostic, t: TyId) {
        self.settle_unless(d, Guard::None, Some(t));
    }

    fn settle_unless(&mut self, d: &Diagnostic, guard: Guard, lost: Option<TyId>) {
        if let Some(k) = key(d) {
            self.settled_errors.unless.insert(k, Unless { guard, lost });
        }
    }

    /// `d`, about to be reported, says that a value of type `t` lacks a member. It lacks it in every
    /// round if `t` is a string, a number or a boolean, and if it is a class, where no guard narrows
    /// it to another. Not so an object type: a literal keeps the fields it lost in another round
    /// (`object_copies::left_out`).
    pub(crate) fn settle_member(&mut self, t: TyId, d: &Diagnostic) {
        match self.sort(t) {
            Some(Sort::Str | Sort::Num | Sort::Bool) => self.settle(d),
            Some(Sort::Object) if self.class_of(t).is_some() => {
                self.settle_unless(d, Guard::Any, None);
            }
            _ => {}
        }
    }

    /// Is a value of type `found` where `expected` is one no round takes away: a string, a number or
    /// a boolean for a value of another sort, or the other way round? Two numbers are not (an `f32`
    /// may be read as one, `body/number_reads.rs`), nor is what a guard, a `catch` or a literal may
    /// change: a union, a literal type, a function, a promise, an `any`.
    pub(crate) fn settled_mismatch(&self, expected: TyId, found: TyId) -> bool {
        let (Some(e), Some(f)) = (self.sort(expected), self.sort(found)) else {
            return false;
        };
        let plain = |s: Sort| matches!(s, Sort::Str | Sort::Num | Sort::Bool);
        e != f && (plain(e) || plain(f))
    }

    /// Is a value of type `found` one that has to be tested or awaited before it is what is expected, a
    /// string, a number or a boolean: `T | undefined`, a promise? Each is a mismatch whatever `T` is.
    pub(crate) fn lacks_a_test(&self, expected: TyId, found: TyId) -> bool {
        let nullable = |t: TyId| self.ty.opt_payload(t).is_some_and(|t| t != self.ty.error);
        self.is_plain(expected)
            && (nullable(found) || matches!(self.ty.kind(found), TyKind::Promise(..)))
    }

    /// Is `t` a string, a number or a boolean?
    pub(crate) fn is_plain(&self, t: TyId) -> bool {
        matches!(self.sort(t), Some(Sort::Str | Sort::Num | Sort::Bool))
    }

    fn sort(&self, t: TyId) -> Option<Sort> {
        Some(match self.ty.kind(t) {
            TyKind::Str => Sort::Str,
            TyKind::Int(_) | TyKind::Float(_) => Sort::Num,
            TyKind::Bool => Sort::Bool,
            // Not an error's class: what a `catch` binds is told by the errors a round follows.
            TyKind::Adt(d, _)
                if self.enum_info(*d).is_none()
                    && error_message::error_class(self, t).is_none() =>
            {
                Sort::Object
            }
            TyKind::Array(_) => Sort::Array,
            _ => return None,
        })
    }

    /// Is error `d` of this check settled?
    pub(crate) fn is_settled(&self, d: &Diagnostic) -> bool {
        let guards = &self.objects.kept_literals.guards;
        let Some(k) = key(d) else {
            return false;
        };
        let none = |u: &Unless| {
            !(u.lost).is_some_and(|t| left_out::may_keep(self, t))
                && match u.guard {
                    Guard::None => true,
                    Guard::Before => !guards.may_narrow_before(k.0),
                    Guard::Any => !guards.may_narrow(),
                }
        };
        self.settled_errors.always.contains(&k)
            || self.settled_errors.unless.get(&k).is_some_and(none)
    }

    /// Has this check errors, all of them settled?
    pub(crate) fn only_settled_errors(&self) -> bool {
        let mut errors = self.diags.iter().filter(|d| d.is_error()).peekable();
        errors.peek().is_some() && errors.all(|d| self.is_settled(d))
    }
}
