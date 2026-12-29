//! What lowering asked the program for and was told isn't there: a function of std nobody reached or whose
//! module isn't loaded. In a program that is kept a save can be the first to reach it. Code that was told
//! no, and does without, isn't what lowering the program anew would give then.

use std::collections::BTreeSet;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_sema::hir::{self, DefId};

use super::record::between;
use super::Cx;
use crate::vir::FuncId;

/// How it was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) enum By {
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

/// What was asked for, with the functions that asked; `None`: any may have.
#[derive(Default)]
pub(super) struct NotThere(std::cell::RefCell<Asked>);

type Asked = FxHashMap<(By, String), FxHashSet<Option<FuncId>>>;

impl Cx<'_> {
    /// Notes that `name` isn't there, for a reload that brings it.
    pub(super) fn note_not_there(&self, by: By, name: &str) {
        if self.glue_slots.keep_all {
            let reader = self.glue_slots.being_built();
            let mut asked = self.not_there.0.borrow_mut();
            asked.entry((by, name.into())).or_default().insert(reader);
        }
    }

    /// Does the program have the code of `d`, a definition of std's? Sema leaves out what no live code
    /// reaches (`hir::Program::unchecked`).
    pub(super) fn has_code(&self, d: DefId) -> bool {
        let has = !self.hir.unchecked().contains(&d);
        if !has {
            self.note_not_there(By::Code, self.name_of(d));
        }
        has
    }

    fn name_of(&self, d: DefId) -> &str {
        match self.hir.def(d) {
            hir::Def::Fn(f) => &f.name,
            hir::Def::Adt(a) => &a.name,
            hir::Def::Global(g) => &g.name,
            _ => "",
        }
    }

    /// The names that were asked for in vain and are there now, in a reload's program.
    pub(super) fn there_now(&self) -> Vec<String> {
        let asked = self.not_there.0.borrow();
        if asked.is_empty() {
            return vec![];
        }
        let o = between();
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
            By::Name => self.std_defs(o).has(name),
            By::Module => self.std_defs(o).has_module(name),
            By::Method | By::Function | By::Class => any.contains(name.as_str()),
            By::Code => with_code.contains(name.as_str()),
        };
        let found: BTreeSet<String> = (asked.keys().filter(|a| there(a)))
            .map(|(_, name)| name.clone())
            .collect();
        found.into_iter().collect()
    }
}
