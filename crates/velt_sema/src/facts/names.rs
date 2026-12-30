//! Numbers for the definitions and types of a check, made of names and structure.
//!
//! Two definitions can have one name: types sema makes are called by their text, which leaves out a module
//! (`crate::iface_names`), and two functions may each have a type `Row`. Within a check they stay apart all the
//! same: the second to come by a number gets another, made of its id too ([`Known::one_name`] and
//! [`Known::one_number`] count them). So what is told by these numbers is never less than by the ids; and only
//! where none is shared do they mean the same in another program.
//!
//! Two kinds of numbers are the program's own still, though they stand in a type or an expression: those of
//! `TyKind::Op` (sema's aliases, conversions, forms and error sites) and of implementations. A reload
//! compares both before it goes by a record (`crate::kept_checks`).

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{DefId, Expr, TyId, TyKind};
use crate::interface::Named;
use crate::units::codec::content::{Aside, Contents};

/// The numbers given so far.
#[derive(Default)]
pub(crate) struct Known {
    /// Those a kept check gave, where these are of a save of it, which leaves them as they are.
    under: Option<Rc<Known>>,
    defs: FxHashMap<DefId, u64>,
    tys: FxHashMap<TyId, u64>,
    /// Those that stand for a definition.
    defs_by: FxHashMap<u64, DefId>,
    /// Those that stand for a type.
    tys_by: FxHashSet<u64>,
    /// How many definitions have the name of another.
    pub(crate) one_name: u32,
    /// How many names of definitions, and how many types, had the number of another.
    pub(crate) one_number: u32,
}

impl Known {
    /// None yet but for those `kept`.
    pub(crate) fn over(kept: Rc<Known>) -> Known {
        Known {
            under: Some(kept),
            ..Known::default()
        }
    }

    fn def(&self, d: DefId) -> Option<u64> {
        let under = || self.under.as_ref()?.def(d);
        self.defs.get(&d).copied().or_else(under)
    }

    fn ty(&self, t: TyId) -> Option<u64> {
        let under = || self.under.as_ref()?.ty(t);
        self.tys.get(&t).copied().or_else(under)
    }

    fn def_by(&self, number: u64) -> Option<DefId> {
        let under = || self.under.as_ref()?.def_by(number);
        self.defs_by.get(&number).copied().or_else(under)
    }

    fn is_type(&self, number: u64) -> bool {
        self.tys_by.contains(&number) || self.under.as_ref().is_some_and(|u| u.is_type(number))
    }
}

fn hash_of(x: impl Hash) -> u64 {
    let mut s = DefaultHasher::new();
    x.hash(&mut s);
    s.finish()
}

/// What definition `d` is called, and what kind of definition it is.
fn name<'c>(cx: &'c Ctx, d: DefId) -> (u8, &'c str) {
    match &cx.info[d.0 as usize] {
        DefInfo::Fn(f) => (0, &f.name),
        DefInfo::Global(g) => (1, &g.qual_name),
        DefInfo::Adt(a) => (2, &a.qual_name),
        DefInfo::Enum(e) => (3, &e.qual_name),
        DefInfo::Iface(i) => (4, &i.qual_name),
    }
}

/// The numbers over the context `cx`: those `known`, and what is asked for new.
pub(crate) struct Names<'c, 'm> {
    cx: &'c Ctx<'m>,
    known: &'c mut Known,
    contents: Contents,
}

impl<'c, 'm> Names<'c, 'm> {
    pub(crate) fn new(cx: &'c Ctx<'m>, known: &'c mut Known) -> Self {
        Names {
            cx,
            known,
            contents: Contents::default(),
        }
    }

    pub(crate) fn def(&mut self, d: DefId) -> u64 {
        if let Some(n) = self.known.def(d) {
            return n;
        }
        let name = name(self.cx, d);
        let mut n = hash_of(name);
        if let Some(other) = self.known.def_by(n) {
            match self::name(self.cx, other) == name {
                true => self.known.one_name += 1,
                false => self.known.one_number += 1,
            }
        }
        while self.known.def_by(n).is_some() {
            n = hash_of((n, d.0));
        }
        self.known.defs_by.insert(n, d);
        self.known.defs.insert(d, n);
        n
    }

    pub(crate) fn tys(&mut self, ts: &[TyId]) -> Vec<u64> {
        ts.iter().map(|&t| self.ty(t)).collect()
    }

    /// The code of `e`, without its places. The locals in it are the function's own numbers.
    pub(crate) fn code(&mut self, e: &Expr) -> u64 {
        let mut contents = std::mem::take(&mut self.contents);
        let (bytes, asides) = contents.of_expr_anywhere(e);
        let mut s = DefaultHasher::new();
        bytes.hash(&mut s);
        for aside in asides {
            match *aside {
                Aside::Def(d) => (0u8, self.def(d)).hash(&mut s),
                Aside::Ty(t) => (1u8, self.ty(t)).hash(&mut s),
                Aside::Impl(n) => (2u8, n).hash(&mut s),
                Aside::Export(n) => (3u8, n).hash(&mut s),
                Aside::Slot(n) => (4u8, n).hash(&mut s),
                // No place is written.
                Aside::File(_) | Aside::At(_) => {}
            }
        }
        self.contents = contents;
        s.finish()
    }
}

impl<'c> Named<'c> for Names<'c, '_> {
    fn kind(&self, t: TyId) -> &'c TyKind {
        self.cx.ty.kind(t)
    }

    fn def_into(&mut self, d: DefId, s: &mut DefaultHasher) {
        self.def(d).hash(s);
    }

    fn known(&self, t: TyId) -> Option<u64> {
        self.known.ty(t)
    }

    fn keep(&mut self, t: TyId, mut n: u64) -> u64 {
        self.known.one_number += u32::from(self.known.is_type(n));
        while self.known.is_type(n) {
            n = hash_of((n, t.0));
        }
        self.known.tys_by.insert(n);
        self.known.tys.insert(t, n);
        n
    }
}
