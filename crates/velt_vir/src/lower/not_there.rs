//! What lowering asked the program for and was told isn't there: a function of std nobody reached or whose
//! module isn't loaded. In a program that is kept a save can be the first to reach it. Code that was told
//! no, and does without, isn't what lowering the program anew would give then. Nor is code that was told a function
//! has code, and calls it, where a save takes away the last that reached it.

use std::cell::RefCell;
use std::collections::BTreeSet;

use rustc_hash::FxHashSet;
use velt_sema::hir::{self, DefId};

use crate::lower::record::{between, Overview};
use crate::lower::whole::Whole;
use crate::lower::Cx;

/// How it was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(in crate::lower) enum By {
    /// `Cx::prelude_def`: a function or class that is loaded.
    Name,
    /// `Cx::std_module_loaded`, by a name in the module.
    Module,
    /// `Cx::method_named`.
    Method,
    /// `Cx::fn_named`.
    Function,
    /// `Cx::class_named`: loaded or not.
    Class,
    /// `Cx::has_code`: a definition that is there, without its code.
    Code,
}

/// What sema found the program's code to do with the objects of a type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(in crate::lower) enum Mark {
    /// `Program::assigned_objects`.
    Assigned,
    /// `Program::freezable`.
    Freezable,
    /// `Program::code_written`.
    CodeWritten,
}

impl Mark {
    fn has(self, hir: Whole<'_>, d: DefId) -> bool {
        match self {
            Mark::Assigned => hir.assigned_objects().contains(&d),
            Mark::Freezable => hir.freezable().contains(&d),
            Mark::CodeWritten => hir.code_written().contains(&d),
        }
    }
}

/// What was asked for in vain; and what else code newly reached in std may answer otherwise, whatever the
/// answer was: the hooks the program needs, by index, and the [`Mark`]s of types.
#[derive(Default)]
pub(in crate::lower) struct NotThere {
    names: RefCell<FxHashSet<(By, String)>>,
    hooks: RefCell<FxHashSet<usize>>,
    marks: RefCell<FxHashSet<(Mark, DefId)>>,
    /// The functions of std that were asked for and have code.
    had: RefCell<FxHashSet<DefId>>,
}

impl Cx<'_> {
    /// Notes that `name` isn't there, for a reload that brings it.
    pub(in crate::lower) fn note_not_there(&self, by: By, name: &str) {
        if self.glue_slots.keep_all {
            let mut asked = self.not_there.names.borrow_mut();
            asked.insert((by, name.into()));
        }
    }

    /// Does the program need the hook `index` of std (velt_common `std_hooks::hook_index`)?
    pub(in crate::lower) fn demands(&self, index: usize) -> bool {
        if self.glue_slots.keep_all {
            self.not_there.hooks.borrow_mut().insert(index);
        }
        self.hir.hooks_demanded().contains(index)
    }

    /// Has the type `d` the mark `mark`?
    pub(in crate::lower) fn marked(&self, mark: Mark, d: DefId) -> bool {
        if self.glue_slots.keep_all {
            self.not_there.marks.borrow_mut().insert((mark, d));
        }
        mark.has(self.hir, d)
    }

    /// Does the program have the code of `d`, a definition of std's? Sema leaves out what no live code
    /// reaches (`hir::Program::unchecked`).
    pub(in crate::lower) fn has_code(&self, d: DefId) -> bool {
        let has = !self.hir.unchecked().contains(&d);
        if !has {
            self.note_not_there(By::Code, self.name_of(d));
        } else if self.glue_slots.keep_all {
            self.not_there.had.borrow_mut().insert(d);
        }
        has
    }

    fn name_of(&self, d: DefId) -> &str {
        match self.hir.def(d) {
            hir::Def::Fn(f) => &f.name,
            hir::Def::Adt(a) => &a.name,
            hir::Def::Global(g) => &g.name,
            hir::Def::Enum(e) => &e.name,
            _ => "",
        }
    }

    /// What was asked for and has another answer now, in a reload's program, whose last one is `old`.
    pub(in crate::lower) fn there_now(&self, old: &hir::Program) -> Vec<String> {
        let (old, o) = (Whole::new(old), between());
        let new = self.hir;
        let mut found: BTreeSet<String> = self.names_there_now(o).into_iter().collect();
        for &index in self.not_there.hooks.borrow().iter() {
            if old.hooks_demanded().contains(index) != new.hooks_demanded().contains(index) {
                let hook = velt_common::std_hooks::HOOKS.get(index);
                found.insert(hook.map_or(String::new(), |h| h.name.to_string()));
            }
        }
        for &(mark, d) in self.not_there.marks.borrow().iter() {
            if mark.has(old, d) != mark.has(new, d) {
                found.insert(format!("{mark:?} {}", self.name_of(d)));
            }
        }
        // (One whose module the program no longer loads has left its place empty, `velt_sema` `kept_numbers`.)
        let gone =
            |d: DefId| new.unchecked().contains(&d) || matches!(new.def(d), hir::Def::Absent);
        for &d in self.not_there.had.borrow().iter() {
            if gone(d) {
                found.insert(self.name_of(d).to_string());
            }
        }
        // Asked of all of them at once.
        let empty = |hir: Whole<'_>| {
            [
                hir.assigned_objects().is_empty(),
                hir.freezable().is_empty(),
                hir.code_written().is_empty(),
                hir.disposed_explicitly().is_empty(),
            ]
        };
        let unset = |hir: Whole<'_>| hir.unset_fields().all(o).copied().collect::<FxHashSet<_>>();
        if empty(old) != empty(new) || unset(old) != unset(new) {
            found.insert("the first of its kind".into());
        }
        // A type that lowering made a stand-in for.
        let own = |of: &Self| {
            let object = |(key, d): (&Vec<_>, &DefId)| of.anon.stands_for(key).then_some(*d);
            let union = |(key, d): (&Vec<_>, &DefId)| {
                (of.anon.union_reps.contains_key(key) && !old.union_shapes().has(key)).then_some(*d)
            };
            (new.anon_shapes()
                .all(o)
                .filter(|(key, _)| !old.anon_shapes().has(key)))
            .find_map(object)
            .or_else(|| new.union_shapes().all(o).find_map(union))
        };
        found.extend(own(self).map(|d| self.name_of(d).to_string()));
        found.into_iter().collect()
    }

    fn names_there_now(&self, o: Overview<'_>) -> Vec<String> {
        let asked = self.not_there.names.borrow();
        if asked.is_empty() {
            return vec![];
        }
        let (mut with_code, mut any): (FxHashSet<&str>, FxHashSet<&str>) = Default::default();
        for (i, d) in self.hir.all_defs(o).iter().enumerate() {
            let name = match d {
                hir::Def::Fn(f) => &f.name,
                hir::Def::Adt(a) => &a.name,
                hir::Def::Global(g) => &g.name,
                _ => continue,
            };
            any.insert(name);
            if !self.hir.unchecked().contains(&DefId(i as u32)) {
                with_code.insert(name);
            }
        }
        let there = |(by, name): &(By, String)| match by {
            By::Name => self.std_defs(o).has(self.hir.all_defs(o), name),
            By::Module => self.std_defs(o).has_module(name),
            By::Method | By::Function | By::Class => any.contains(name.as_str()),
            By::Code => with_code.contains(name.as_str()),
        };
        (asked.iter().filter(|a| there(a)))
            .map(|(_, name)| name.clone())
            .collect()
    }
}
