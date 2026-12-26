//! The program's conversions of a value to a dynamic type, and which copies they may see.

use std::cell::RefCell;

use rustc_hash::FxHashMap;

use velt_common::Span;

use super::{holders, related, Copy, Seen};
use crate::copy_flow::{CopyFlow, Store};
use crate::ctx::Ctx;
use crate::hir::TyId;

/// Where the copies can go, found when a look first asks it: it goes through every body the
/// program has, and in most programs no value made dynamic is of a type that can hold a copy.
pub(super) struct Flow {
    copies: Vec<(Span, TyId)>,
    found: std::cell::OnceCell<CopyFlow>,
}

impl Flow {
    /// The flow of the copies at `copies` (as [`CopyFlow::new`] takes them).
    pub(super) fn of(copies: Vec<(Span, TyId)>) -> Flow {
        Flow {
            copies,
            found: Default::default(),
        }
    }

    /// [`CopyFlow::none`].
    pub(super) fn none() -> Flow {
        Flow {
            copies: vec![],
            found: CopyFlow::none().into(),
        }
    }

    pub(super) fn get(&self, cx: &Ctx) -> &CopyFlow {
        (self.found).get_or_init(|| CopyFlow::new(cx, &self.copies))
    }
}

/// The dynamic conversions of a program and where their values come from.
pub(super) struct Dynamic<'a> {
    pub(super) seen: &'a [(TyId, Span, Seen)],
    /// The types of the object literals copies were spread into ([`derived_targets`]): a value of
    /// one may lack fields Node's object has.
    pub(super) derived: Vec<TyId>,
    pub(super) sources: &'a [Vec<Store>],
    /// `Copies::dyn_looks`.
    pub(super) at: &'a [(Span, u32)],
    pub(super) flow: &'a Flow,
    /// What the type walks below found, as each copy asks them of each look at a type: which
    /// types can hold one of a copy's types, by that type, whether a type can hold a dynamic
    /// value, and [`dynamic_holds`] of each copy, by its number, or of a generic one, by its type,
    /// on which alone it depends.
    pub(super) held: RefCell<FxHashMap<TyId, holders::Holders>>,
    pub(super) dynamic: RefCell<holders::Holders>,
    pub(super) reaches: RefCell<FxHashMap<(Option<usize>, TyId), bool>>,
}

impl Dynamic<'_> {
    /// May the look at `span` see copy `ci`? Only when the dynamic value it looks at may be the
    /// copy, if it is such a look (`Copies::dyn_looks`).
    pub(super) fn may_see(&self, cx: &Ctx, ci: usize, span: Span) -> bool {
        let mut at = (self.at.iter()).filter(|(s, _)| *s == span).peekable();
        let carries = |i: u32| (self.flow.get(cx)).carries(ci, &self.sources[i as usize]);
        at.peek().is_none() || at.any(|&(_, i)| carries(i))
    }

    /// Can a value of type `t` hold a `target` (itself, an element, a field, …)? What each type
    /// holds is walked once per target, however many looks and copies ask.
    pub(super) fn holds(&self, cx: &mut Ctx, t: TyId, target: TyId) -> bool {
        let is = &mut |cx: &mut Ctx, x| related(cx, x, target);
        let mut held = self.held.borrow_mut();
        held.entry(target).or_default().holds(cx, t, is)
    }

    /// Can a value of type `t` hold a dynamic value (`any`, `unknown`, `object`)? Remembered.
    pub(super) fn holds_dynamic(&self, cx: &mut Ctx, t: TyId) -> bool {
        let is = &mut |cx: &mut Ctx, x| cx.dynamic(x).is_some();
        self.dynamic.borrow_mut().holds(cx, t, is)
    }
}

/// Does the program convert a value that may be (or hold) the copy `c` (number `ci`) made to a
/// dynamic type?
pub(super) fn dynamic_holds(cx: &mut Ctx, c: &Copy, ci: usize, looks: &Dynamic) -> bool {
    let key = ((!c.generic).then_some(ci), c.to);
    if let Some(&h) = looks.reaches.borrow().get(&key) {
        return h;
    }
    let h = looks.seen.iter().any(|&(t, _, how)| match how {
        Seen::Dynamic(i) => {
            looks.holds(cx, t, c.to)
                && (c.generic || (looks.flow.get(cx)).carries(ci, &looks.sources[i as usize]))
        }
        _ => false,
    });
    looks.reaches.borrow_mut().insert(key, h);
    h
}

/// Does the program convert the copy `c` (number `ci`), or a value that may hold its source, to
/// a dynamic type, or a dynamic value to a type that may hold its source? Only then can a write
/// through `any` reach either object.
pub(super) fn dynamic_reaches(cx: &mut Ctx, (c, ci): (&Copy, usize), looks: &Dynamic) -> bool {
    dynamic_holds(cx, c, ci, looks)
        || looks.seen.iter().any(|&(t, _, how)| {
            matches!(how, Seen::Dynamic(_) | Seen::FromDynamic) && looks.holds(cx, t, c.from)
        })
}
