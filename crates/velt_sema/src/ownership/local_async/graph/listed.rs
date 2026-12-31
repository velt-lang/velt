//! What finding the functions to walk (`build::Bodies`) reads of each body: the closures it makes, and whom it names.
//! That is every body there is, for a few functions that are left out, so what the libraries' say is kept with their
//! graph ([`super::build::Libraries`]), and a save reads the bodies of the program's own functions alone.

use std::cell::RefCell;
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use super::super::rest_branches;
use crate::ctx::Ctx;
use crate::hir::{Callee, Def, DefId, Expr, ExprKind as E};
use crate::visit_ref;

/// What one body says.
#[derive(Debug, Default, PartialEq, Eq)]
pub(in crate::ownership::local_async) struct Said {
    pub calls: Box<[DefId]>,
    pub values: Box<[DefId]>,
    /// The closures it makes, and those of them made only for a function that hides parameters.
    pub makes: Box<[DefId]>,
    pub dead: Box<[DefId]>,
}

pub(super) type Kept = FxHashMap<DefId, Rc<Said>>;

/// What the bodies say, each read once.
pub(in crate::ownership::local_async) struct Listed<'a, 'm> {
    cx: &'a Ctx<'m>,
    /// What is kept, and the definitions that are others now.
    kept: Option<(&'a Kept, FxHashSet<DefId>)>,
    read: RefCell<Kept>,
}

impl<'a, 'm> Listed<'a, 'm> {
    pub(super) fn new(
        cx: &'a Ctx<'m>,
        kept: Option<(&'a Kept, FxHashSet<DefId>)>,
    ) -> Listed<'a, 'm> {
        let read = Default::default();
        Listed { cx, kept, read }
    }

    /// What the body of `d` says; `None`: it is no function.
    pub(in crate::ownership::local_async) fn of(&self, d: DefId) -> Option<Rc<Said>> {
        if let Some((kept, others)) = &self.kept {
            // (A number after the kept context's may be another function's in each save.)
            let same = (d.0 as usize) < self.cx.defs.shared_len() && !others.contains(&d);
            if let Some(said) = kept.get(&d).filter(|_| same) {
                return Some(said.clone());
            }
        }
        if let Some(said) = self.read.borrow().get(&d) {
            return Some(said.clone());
        }
        let Some(Def::Fn(f)) = &self.cx.defs[d.0 as usize] else {
            return None;
        };
        let (mut calls, mut values, mut makes) = (vec![], vec![], vec![]);
        visit_ref::exprs(&f.body.block, &mut |e: &Expr| match &e.kind {
            E::FnRef(d, _) => values.push(*d),
            E::Closure(c) => makes.push(*c),
            E::Call {
                callee: Callee::Def(d, _),
                ..
            } => calls.push(*d),
            _ => {}
        });
        for named in [&mut calls, &mut values, &mut makes] {
            named.sort_unstable();
            named.dedup();
        }
        let dead = rest_branches::closures(&f.body.block);
        let said = Rc::new(Said {
            calls: calls.into(),
            values: values.into(),
            makes: makes.into(),
            dead: dead.into(),
        });
        self.read.borrow_mut().insert(d, said.clone());
        Some(said)
    }

    /// What the bodies `of` say, for the next check.
    pub(super) fn keep(self, of: impl Fn(DefId) -> bool) -> Kept {
        let mut read = self.read.into_inner();
        read.retain(|d, _| of(*d));
        read
    }
}
