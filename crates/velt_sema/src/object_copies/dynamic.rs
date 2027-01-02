//! The program's conversions of a value to a dynamic type, and which copies they may see.

use std::cell::RefCell;

use rustc_hash::FxHashMap;

use velt_common::Span;

use super::held_by::HeldBy;
use super::{holders, Copy, Seen};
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
    /// The types of the conversions in `seen` to and from a dynamic type, each once.
    pub(super) dynamic_types: Vec<TyId>,
    /// What the type walks below found, as each copy asks them of each look at a type: which
    /// types can hold one of a copy's types, whether a type can hold a dynamic value, and [`dynamic_holds`] of each copy, by its number, or of a generic one, by its type,
    /// on which alone it depends.
    pub(super) held: RefCell<HeldBy>,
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
    /// holds is walked once, however many looks and copies ask.
    pub(super) fn holds(&self, cx: &mut Ctx, t: TyId, target: TyId) -> bool {
        self.held.borrow_mut().holds(cx, t, target)
    }

    /// May a value that is converted to or from a dynamic type hold a `target`?
    fn converts(&self, cx: &mut Ctx, target: TyId) -> bool {
        let mut held = self.held.borrow_mut();
        held.any_may_hold(cx, &self.dynamic_types, target)
    }

    /// Can a value of type `t` hold a dynamic value (`any`, `unknown`, `object`)? Remembered.
    pub(super) fn holds_dynamic(&self, cx: &mut Ctx, t: TyId) -> bool {
        let is = &mut |cx: &mut Ctx, x| cx.dynamic(x).is_some();
        self.dynamic.borrow_mut().holds(cx, t, is)
    }
}

/// [`Dynamic::dynamic_types`] of `seen`.
pub(super) fn types(seen: &[(TyId, Span, Seen)]) -> Vec<TyId> {
    let converted = |how| matches!(how, Seen::Dynamic(_) | Seen::FromDynamic);
    let mut types: Vec<TyId> = (seen.iter().filter(|s| converted(s.2)))
        .map(|s| s.0)
        .collect();
    types.sort_unstable();
    types.dedup();
    types
}

/// Does the program convert a value that may be (or hold) the copy `c` (number `ci`) made to a
/// dynamic type?
pub(super) fn dynamic_holds(cx: &mut Ctx, c: &Copy, ci: usize, looks: &Dynamic) -> bool {
    let key = ((!c.generic).then_some(ci), c.to);
    if let Some(&h) = looks.reaches.borrow().get(&key) {
        return h;
    }
    let h = looks.converts(cx, c.to)
        && looks
            .seen
            .iter()
            .any(|&s| makes_dynamic(cx, (c, ci), s, looks));
    looks.reaches.borrow_mut().insert(key, h);
    h
}

/// Does `seen` convert a value that may be (or hold) the copy `c` (number `ci`) made to a dynamic type?
fn makes_dynamic(
    cx: &mut Ctx,
    (c, ci): (&Copy, usize),
    (t, _, how): (TyId, Span, Seen),
    looks: &Dynamic,
) -> bool {
    let Seen::Dynamic(i) = how else {
        return false;
    };
    looks.holds(cx, t, c.to)
        && (c.generic || (looks.flow.get(cx)).carries(ci, &looks.sources[i as usize]))
}

/// Where the copy `c`, one of `copies`, is made dynamic, when the look at a `t` (`how`) tells it from its
/// source only as a dynamic value: for the report. The first place in the program's text.
pub(super) fn made_dynamic(
    cx: &mut Ctx,
    (copies, c): (&[Copy], &Copy),
    (t, how): (TyId, Seen),
    looks: &Dynamic,
) -> Option<Span> {
    if !matches!(how, Seen::Identity | Seen::Key) {
        return None;
    }
    let members = super::compared(cx, t, &mut Default::default());
    if members.into_iter().any(|m| super::related(cx, m, c.to)) {
        return None;
    }
    let ci = copies.iter().position(|x| std::ptr::eq(x, c))?;
    let mut at: Vec<Span> = vec![];
    for &s in looks.seen {
        if s.1 != Span::DUMMY && makes_dynamic(cx, (c, ci), s, looks) {
            at.push(s.1);
        }
    }
    at.into_iter().min_by_key(|s| (s.file.0, s.lo))
}

/// Does the program convert the copy `c` (number `ci`), or a value that may hold its source, to
/// a dynamic type, or a dynamic value to a type that may hold its source? Only then can a write
/// through `any` reach either object.
pub(super) fn dynamic_reaches(cx: &mut Ctx, (c, ci): (&Copy, usize), looks: &Dynamic) -> bool {
    dynamic_holds(cx, c, ci, looks)
        || looks.converts(cx, c.from)
            && looks.seen.iter().any(|&(t, _, how)| {
                matches!(how, Seen::Dynamic(_) | Seen::FromDynamic) && looks.holds(cx, t, c.from)
            })
}
