//! Answers that turn out wrong within a pass (`lower_program`).
//!
//! A pass starts with what the one before found. Some of it are answers that choose what a
//! function's code is: whether code of std that notes its use is reached (`Cx::std_used`), whether
//! a method is called by a name through `any`, whether a record type has shapes. A function that
//! got a "no" and would get a "yes" by the end of the same pass leaves out code, and with it what
//! that code shares, which the next pass would find and take a pass more for: the constructor of
//! `Error` keeps its options only where some code reads a `cause`, which is lowered later.
//!
//! So a pass that is not the last keeps which functions got such a "no" ([`Late`]), and lowers
//! these again once it knows better ([`Cx::again_late`]), for their facts alone. The slots of the
//! `any` tables are such answers too: whether a table has one that writes a member, or lists the
//! keys, depends on whether some code asks for it, and what the slot reaches is all of std's code
//! for it ([`Cx::late_any_slots`]). So is whether a type has an `any` table where only a value of an
//! interface of it reaches an `any` ([`Cx::late_any_tables`]), and whether a dynamic type has an
//! identity, which counts the object types converted to it: these are kept beside the functions
//! (`Late::identities`). Last, the maker of views, where the pass finds the first types that may
//! hold one ([`Cx::late_view_maker`]). Nothing depends on
//! it being complete: the last pass is still the one that finds nothing new.

use std::cell::{RefCell, RefMut};
use std::collections::BTreeSet;

use velt_common::std_hooks::hook_index;
use velt_sema::hir::{DefId, TyId};

use super::boxing::Boxing;
use super::{record, Cx, VtableKey, Work};
use crate::vir::{FuncId, StaticId};

/// How often a pass goes over its late answers: what the functions lowered again reach may bring
/// another one. What is left after that takes a pass, as before.
const TIMES: usize = 4;

/// A question answered with "no".
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum No {
    /// Is it called by this name through `any`, or, with U+0001 in front, used in std?
    Name(String),
    /// Is it called by this very name, which no computed one is (`Cx::std_only`)?
    Only(String),
    /// Has this record type shapes?
    Shaped(TyId),
    /// Is a value of this type borrowed inside a counted object (`Boxing::interior`)? Asked by
    /// `Cx::unique_refs` alone.
    Interior(TyId),
}

#[cfg(test)]
thread_local! {
    /// The questions by a name of std ([`Late::std_key`]) and the strings made to keep them
    /// (tests/std_asks.rs).
    pub(crate) static STD_ASKS: std::cell::Cell<[usize; 2]> = const { std::cell::Cell::new([0; 2]) };
}

/// Counts for [`STD_ASKS`].
#[cfg(test)]
fn count(asks: usize, strings: usize) {
    let [a, s] = STD_ASKS.get();
    STD_ASKS.set([a + asks, s + strings]);
}

/// Who got a "no" in this pass.
#[derive(Default)]
pub(super) struct Late {
    /// Whether the pass keeps them: one that may be followed by another.
    pub on: bool,
    /// Those of the function being built.
    noes: RefCell<Vec<No>>,
    /// What [`Late::std_key`] spells into.
    key: RefCell<String>,
    askers: Vec<(FuncId, Work, Vec<No>)>,
    /// The object types converted to a dynamic type that had no identity by then, with that type
    /// (`Cx::note_dyn_identity`): one that gets it has them counted, whoever converts them.
    identities: RefCell<BTreeSet<(TyId, TyId)>>,
    /// Whether the maker of views was asked for (`Cx::late_view_maker`).
    views: bool,
    /// Why a pass that only learned of borrowed types was not kept (`VELT_LOWER_PROFILE`).
    pub not_kept: Option<String>,
    /// The functions lowered again (`VELT_LOWER_PROFILE`).
    pub again: usize,
    /// The answers these got, each time the pass went over them, where what functions ask is
    /// recorded (`Cx::check_again`).
    pub answers: Vec<Boxing>,
}

impl Late {
    /// The question `no` was answered with "no".
    pub(super) fn note(&self, no: impl FnOnce() -> No) {
        if self.on {
            let (mut noes, no) = (self.noes.borrow_mut(), no());
            if !noes.contains(&no) {
                noes.push(no);
            }
        }
    }

    /// The key of `name`, one that code of std notes its use by: U+0001 in front of it.
    pub(super) fn std_key(&self, name: &str) -> RefMut<'_, String> {
        #[cfg(test)]
        count(1, 0);
        let mut key = self.key.borrow_mut();
        key.clear();
        key.push('\u{1}');
        key.push_str(name);
        key
    }

    /// [`Late::note`] of [`No::Name`]: a string is made only for the first "no" a function gets.
    pub(super) fn note_name(&self, name: &str) {
        let kept = |no: &No| matches!(no, No::Name(n) if n == name);
        if self.on && !self.noes.borrow().iter().any(kept) {
            #[cfg(test)]
            count(0, 1);
            (self.noes.borrow_mut()).push(No::Name(name.to_string()));
        }
    }

    /// `t` was converted to `dyn_ty`, which had no identity.
    pub(super) fn note_identity(&self, dyn_ty: TyId, t: TyId) {
        if self.on {
            self.identities.borrow_mut().insert((dyn_ty, t));
        }
    }

    /// A function's build starts; gives what [`Late::leave`] takes.
    pub(super) fn enter(&self) -> Vec<No> {
        self.noes.take()
    }

    /// The build of `f` for `work`, started with `outer`, is done.
    pub(super) fn leave(&mut self, f: FuncId, work: &Work, outer: Vec<No>) {
        let noes = self.noes.replace(outer);
        if !noes.is_empty() {
            self.askers.push((f, work.clone(), noes));
        }
    }
}

/// Is `work` a poll function? Its state is part of what builds it: left to the next pass, but where
/// the pass is thrown away (`Cx::sketches`), whose states hold the inputs alone.
fn polls(work: &Work) -> bool {
    match work {
        Work::Checked(w)
        | Work::Read(w)
        | Work::ReadOwn(w)
        | Work::ByMode(w)
        | Work::Deferred(w) => polls(w),
        w => matches!(w, Work::Poll(..) | Work::ValuePoll(..)),
    }
}

impl Cx<'_> {
    /// Is the answer to `no` "yes" by now?
    fn is_yes(&mut self, no: &No) -> bool {
        match no {
            No::Name(n) if n.starts_with('\u{1}') => self.boxing.any_call_keys.contains(n),
            No::Name(n) => self.any_called(n),
            No::Only(n) => self.boxing.any_call_keys.contains(n),
            No::Shaped(t) => self.record_shaped(*t),
            // The next pass has them: how values are held stays.
            No::Interior(_) => false,
        }
    }

    /// Lowers `f` again for `work`, with the answers there are now.
    pub(super) fn lower_again(&mut self, f: FuncId, work: &Work) {
        self.funcs[f.0 as usize] = None;
        record::forget(f);
        self.build_now(f, work);
    }

    /// Lowers the functions again that got a "no" which is a "yes" in `next`, what the pass
    /// closed with, and gives what it closes with then.
    pub(super) fn again_late(&mut self, mut next: Boxing) -> Boxing {
        let started = self.boxing.clone();
        let sketches = self.sketches();
        for _ in 0..TIMES {
            // These answers alone: how values are held stays as it was for the whole pass, which
            // its layouts are made for.
            (self.boxing.any_call_keys).clone_from(&next.any_call_keys);
            (self.boxing.record_shaped).clone_from(&next.record_shaped);
            self.boxing.cycles.clone_from(&next.cycles);
            let mut stale = vec![];
            self.late.on = false;
            for (f, work, noes) in std::mem::take(&mut self.late.askers) {
                // Nor a body shared by shape, whose types are told apart by this pass's answers.
                let left = polls(&work) && !sketches || self.shapes.insts.contains_key(&f);
                match !left && noes.iter().any(|no| self.is_yes(no)) {
                    true => stale.push((f, work)),
                    false => self.late.askers.push((f, work, noes)),
                }
            }
            self.late.on = true;
            let tables = self.late_any_tables(&next);
            let slots = self.late_any_slots(&next);
            let asked = self.late.identities.take();
            let identities = self.late_identities(&asked, &next);
            self.late.identities.borrow_mut().extend(asked);
            let views = self.late_view_maker(&next);
            if stale.is_empty() && !tables && !slots && !identities && !views {
                break;
            }
            self.late.again += stale.len();
            if record::recording() {
                self.late.answers.push(self.boxing.clone());
            }
            for (f, work) in stale {
                self.lower_again(f, &work);
            }
            self.drain(true);
            self.build_iface_glues();
            self.build_fn_tables();
            next = self.close_boxing();
        }
        self.boxing = started;
        next
    }

    /// Asks for std's maker of views (`Cx::view_fn`) once `next` has the first types that may hold
    /// one: how these are held stays for this pass, so no conversion of it makes a view yet, and
    /// the next pass would find what the maker shares. Was it new?
    fn late_view_maker(&mut self, next: &Boxing) -> bool {
        let views = |b: &Boxing| !b.proxy_types.is_empty() || !b.proxy_roots.is_empty();
        let asked = (self.hir.hooks_demanded()).contains(hook_index::view_get);
        if self.late.views || !asked || !views(next) || views(&self.boxing) {
            return false;
        }
        self.late.views = true;
        let Some(maker) = self.view_fn() else {
            return false;
        };
        self.func(Work::Fn(maker, vec![]));
        true
    }

    /// Asks for the `any` tables of the types whose table for an interface was made before `next`
    /// says that a value of it reaches an `any` (`Cx::any_table_entry`). Were there any?
    fn late_any_tables(&mut self, next: &Boxing) -> bool {
        let known = &self.boxing.dyn_to_any;
        let new: BTreeSet<DefId> = (next.dyn_to_any.all(record::between()).copied())
            .filter(|i| !known.contains(i))
            .collect();
        if new.is_empty() {
            return false;
        }
        self.boxing.dyn_to_any.clone_from(&next.dyn_to_any);
        let mut tables: Vec<(StaticId, u32, TyId)> = (self.lay.vtables.iter())
            .filter_map(|(key, table)| match key {
                VtableKey::Impl(index, t) if new.contains(&self.hir.imp(*index).iface) => {
                    Some((*table, *index, *t))
                }
                _ => None,
            })
            .collect();
        tables.sort_by_key(|(table, ..)| table.0);
        for (_, index, t) in tables {
            self.any_table_entry(index, t);
        }
        true
    }

    /// Asks for the slots that the `any` tables made so far have by the answers of `next` and
    /// lacked when they were made: what the slots do is then lowered in this pass. Were there any?
    fn late_any_slots(&mut self, next: &Boxing) -> bool {
        let mut turned = false;
        macro_rules! take {
            ($($flag:ident),*) => {$(
                if self.boxing.$flag != next.$flag {
                    self.boxing.$flag.clone_from(&next.$flag);
                    turned = true;
                }
            )*};
        }
        // What `any_entries` asks, and nothing of how a value is held.
        take!(
            any_members,
            any_writes,
            any_try_writes,
            any_has,
            any_delete,
            any_keys,
            any_reflect,
            any_number
        );
        let Some(any) = self.hir.any_impl().filter(|_| turned) else {
            return false;
        };
        let mut tables: Vec<(StaticId, TyId)> = (self.lay.vtables.iter())
            .filter_map(|(key, table)| match key {
                VtableKey::Impl(index, t) if *index == any => Some((*table, *t)),
                _ => None,
            })
            .collect();
        // In the order they were made, which the numbers of what they bring follow.
        tables.sort_by_key(|(table, _)| table.0);
        for (_, t) in tables {
            self.any_entries(t);
        }
        true
    }

    /// Is this pass, which closed with `next`, the program's but for values of some types that are
    /// borrowed inside a counted object, which it learned as it went (`Boxing::interior`)? Then the
    /// functions that asked about one of them are lowered again, and the pass is complete: gives what
    /// it closes with. `None`: another pass has to be made, as when these functions bring anything
    /// else that is new.
    ///
    /// The set says only whether two references may be to one value (`Cx::unique_refs`): the marks of
    /// params and a constant of std's array methods. Not how a value is held, so a function that
    /// didn't ask is the same with it.
    pub(super) fn kept_but_interior(&mut self, next: &Boxing) -> Option<Boxing> {
        if !self.late.on || self.sketches() || !self.boxing.same_but_interior(next) {
            return None;
        }
        let new = self.boxing.new_interior(next);
        let asked =
            |noes: &[No]| (noes.iter()).any(|no| matches!(no, No::Interior(t) if new.contains(t)));
        let (stale, rest): (Vec<_>, Vec<_>) =
            (std::mem::take(&mut self.late.askers).into_iter()).partition(|(.., noes)| asked(noes));
        let left = |(f, work, _): &(FuncId, Work, Vec<No>)| {
            polls(work) || self.shapes.insts.contains_key(f)
        };
        if let Some((_, work, _)) = stale.iter().find(|a| left(a)) {
            self.late.not_kept = Some(format!("a function of its own kind asked: {work:?}"));
            self.late.askers = rest;
            self.late.askers.extend(stale);
            return None;
        }
        self.late.askers = rest;
        self.boxing.interior.clone_from(&next.interior);
        self.late.again += stale.len();
        for (f, work, _) in stale {
            self.lower_again(f, &work);
        }
        self.drain(true);
        self.build_iface_glues();
        self.build_fn_tables();
        self.shapes_close();
        let now = self.close_boxing();
        if now != self.boxing || self.sketches() {
            let found = self.boxing.changes(&now);
            self.late.not_kept = Some(format!("the functions lowered again found more: {found}"));
            return None;
        }
        Some(now)
    }
}
