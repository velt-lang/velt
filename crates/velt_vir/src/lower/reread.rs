//! The whole-program answers that keep what each definition says (kept_answers.rs), when a reload
//! edited some: those definitions are read again, and nothing else is.

use std::rc::Rc;

use velt_common::FileId;
use velt_sema::hir::{self, DefId};

#[cfg(debug_assertions)]
use super::super::index_order::AssignedFields;
use super::super::known_calls::KnownCalls;
#[cfg(debug_assertions)]
use super::super::module_state::Reassigned;
use super::super::record::between;
use super::super::whole::Whole;
use super::super::Cx;
use super::About;

/// The definitions of `new` whose code may be another than in `old`, the program before, when the
/// edits are in `files`: those in these files, new ones, and std functions checked only now. A
/// definition the kept check has keeps its number; one numbered after it is made by the passes that
/// follow, and its number may be another's in the next version, also in a file no edit touched: that
/// one has another name or place.
pub(super) fn others(old: &hir::Program, new: &hir::Program, files: &[FileId]) -> Vec<DefId> {
    let edited = |i: usize| match (old.defs.get(i), &new.defs[i]) {
        (Some(hir::Def::Fn(was)), hir::Def::Fn(f)) => {
            files.contains(&f.span.file) || was.span != f.span || was.name != f.name
        }
        (Some(hir::Def::Global(was)), hir::Def::Global(g)) => {
            files.contains(&g.span.file) || was.span != g.span
        }
        (Some(hir::Def::Adt(was)), hir::Def::Adt(a)) => was.name != a.name,
        (Some(was), now) => std::mem::discriminant(was) != std::mem::discriminant(now),
        (None, _) => true,
    };
    let mut all: Vec<DefId> = (0..new.defs.len())
        .filter(|&i| edited(i))
        .map(|i| DefId(i as u32))
        .collect();
    all.extend(old.unchecked.symmetric_difference(&new.unchecked));
    all.sort_unstable();
    all.dedup();
    all
}

/// The numbers of functions of `old` that are other functions' in `new`: made by the passes after the
/// bodies' check, they come after an added closure ([`others`]). Not a closure's, which is lowered again
/// with its function, whatever its name is now.
pub(super) fn moved(old: &hir::Program, new: &hir::Program) -> Vec<DefId> {
    (old.defs.iter().zip(&new.defs).enumerate())
        .filter(|(_, (was, now))| match was {
            hir::Def::Fn(was) => {
                // (One that is gone leaves its number empty: nothing calls it any more.)
                let same = match now {
                    hir::Def::Fn(f) => f.name == was.name,
                    now => matches!(now, hir::Def::Absent),
                };
                !same && !was.name.contains("::{closure#")
            }
            _ => false,
        })
        .map(|(i, _)| DefId(i as u32))
        .collect()
}

impl Cx<'_> {
    /// Makes what is known of the calls that of the program at hand, whose expressions are at other
    /// addresses: first of all, as what can throw asks it.
    pub(super) fn calls_again(&mut self, again: &[DefId]) -> Result<(), String> {
        let hir = self.hir;
        let differs = |what: &str| Err(format!("the edit changes {what}, which callers read"));
        if let Some(r) = self.reassigned_slots.as_mut() {
            if !r.read_again((hir, between()), again) {
                return differs("which module slots code assigns as a whole");
            }
        }
        if let Some(known) = self.known_calls.take() {
            let now = KnownCalls::of(hir, self.reassigned(), between());
            if !now.same_constants(&known) {
                return differs("which function a constant holds");
            }
            self.known_calls = Some(Rc::new(now));
        }
        Ok(())
    }

    /// Makes the answers those of the program at hand, in which the definitions `again` may be
    /// others ([`others`]). `Ok(false)`: a callee does something else by itself, and what callees
    /// store is to be found again from what each does. Not the same answers: which.
    /// `moved`: numbers of other functions now ([`moved`]). `old`: the program before; none where only
    /// values of literals are others.
    pub(super) fn read_again(
        &mut self,
        old: Option<&hir::Program>,
        again: &[DefId],
        moved: &[DefId],
    ) -> Result<bool, String> {
        let hir = self.hir;
        let differs = |what: &str| Err(format!("the edit changes {what}, which callers read"));
        if let Some(a) = self.assigned_fields.as_mut() {
            // Who asked is built again ([`About::Assigned`]).
            self.fields_named = a.read_again((hir, between()), again);
        }
        if let Some(w) = self.fn_writes.as_mut() {
            // Who asked is built again ([`About::Writes`]).
            self.fn_writes_were = w.read_again(old.map(Whole::new), (hir, between()), again);
        }
        if let Some(mut was) = self.field_writes.take() {
            let now = Rc::get_mut(&mut was)
                .and_then(|was| self.field_writes_again(was, again, between()).ok());
            let Some(before) = now else {
                return differs("which fields are written after their object is made");
            };
            // Who asked is built again ([`About::Written`]).
            self.writes_were = before.map(Rc::new);
            self.field_writes = Some(was);
        }
        if let Some(mut was) = self.value_params.take() {
            // Who asked is built again ([`About::Reaches`]).
            let asked = self.readers.keys().filter_map(|about| match about {
                About::Reaches(d, args) => Some((*about, was.of_args(*d, *args as usize))),
                _ => None,
            });
            self.reached_were = asked.collect();
            let Some(params) = Rc::get_mut(&mut was) else {
                return differs("which params may reach a function value");
            };
            params.read_again(hir.program(between()), again, moved);
            self.value_params = Some(was);
        }
        let same_callees = self.scan_callees_again(again);
        #[cfg(debug_assertions)]
        self.assert_read_again();
        Ok(same_callees)
    }

    /// The answers are those one walk over the whole program gives.
    #[cfg(debug_assertions)]
    fn assert_read_again(&mut self) {
        let hir = self.hir;
        if let Some(r) = &self.reassigned_slots {
            assert!(
                *r == Reassigned::of(hir, between()),
                "ICE: reread: assigned slots"
            );
        }
        if let Some(a) = &self.assigned_fields {
            assert!(
                *a == AssignedFields::of(hir, between()),
                "ICE: reread: assigned fields"
            );
        }
        if let Some(w) = &self.fn_writes {
            w.assert_read_again(hir, between());
        }
        if let Some(was) = self.field_writes.clone() {
            assert!(
                *was == self.scan_field_writes(between()),
                "ICE: reread: field writes"
            );
        }
        if let Some(v) = &self.value_params {
            let now = velt_sema::value_params::of_program(hir.program(between()));
            assert!(**v == now, "ICE: reread: value params");
        }
        self.assert_callees();
        // The walks above asked about every file. What is asked from here on is found as in a
        // build without them.
        if self.known_calls.is_some() {
            let known = KnownCalls::of(hir, self.reassigned(), between());
            self.known_calls = Some(Rc::new(known));
        }
    }
}
