//! Casts of an object that nothing else sees: a copy says the same as the object there, whatever
//! is written to it, so such a cast needn't refuse what the object can't hold
//! (`view_refusal/tested.rs`).
//!
//! The object is made there (`{ .. } as unknown as T`), or a variable's or a parameter's whose only
//! other uses tell nothing of what is written later (`typeof o`, `o === null`, a field read before, or
//! one that no write to a `T` names, or one of an object within, `o.at.x`, where no write names a field
//! on the way).
//! For a parameter each call of its function must give such an object: `normalize({ x: 1 })`, with
//! `function normalize(o: unknown) { const r = o as Opts; .. }`. Every call is known of a function
//! that is no value, and of a method that no value held as `any` and no interface of std's reaches.
//!
//! What the object holds may be seen by others: a member that the copy has the same is one object
//! there, but one that is copied as well, as its type is another in `T`, must be such an object too
//! where the program writes to one of that type.

use rustc_hash::FxHashMap;
use velt_common::Span;

use super::objects::{Call, Callable, Look, Made, Objects, Var};
use crate::any_iface_sites::{held_types, std_def};
use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::fresh_returns::fresh_functions;
use crate::hir::{Def, DefId, LocalId, TyId, TyKind};
use crate::object_copies::holders::Holders;

/// How many variables, parameters and calls the objects of one cast are followed through.
const STEPS: u32 = 256;

/// The writes of the program: the type written to (`None`: through an interface or an `any`), and
/// the name (empty: any).
pub(crate) type FieldWrites = [(Option<TyId>, String)];

/// The casts to one type: the spans of those of an object that nothing else sees, and whether there
/// is another.
#[derive(Clone, Default)]
pub(crate) struct CastsTo {
    pub unseen: Vec<Span>,
    pub seen: bool,
}

/// What was asked of the program's casts.
#[derive(Default)]
pub(crate) struct UnseenCasts {
    objects: Option<Objects>,
    casts: FxHashMap<TyId, CastsTo>,
    /// The types whose objects the program writes to, or to one within.
    written: Holders,
    /// The types held as `any`, once asked.
    held: Option<Vec<TyId>>,
    steps: u32,
}

impl UnseenCasts {
    /// The types asked about, in order: whether another cast to one is seen, and whether none is unseen.
    pub(crate) fn asked(&self) -> Vec<(TyId, bool, bool)> {
        let mut out: Vec<_> = (self.casts.iter())
            .map(|(t, c)| (*t, c.seen, c.unseen.is_empty()))
            .collect();
        out.sort_unstable();
        out
    }
}

/// Where a value is used: the function, and the span.
type Place = (DefId, Span);

impl Ctx<'_> {
    /// The casts to `to` (module docs).
    pub(crate) fn casts_unseen(
        &mut self,
        to: TyId,
        writes: &FieldWrites,
        known: &mut UnseenCasts,
    ) -> CastsTo {
        if let Some(found) = known.casts.get(&to) {
            return found.clone();
        }
        let objects = (known.objects.take()).unwrap_or_else(|| self.objects());
        let mut found = CastsTo::default();
        for c in objects.casts.iter().filter(|c| c.to == to) {
            known.steps = STEPS;
            let mut q = Query {
                cx: self,
                objects: &objects,
                writes,
                known,
            };
            match q.only_here(c.of.as_ref(), (c.f, c.at), Some(to)) {
                true => found.unseen.push(c.at),
                false => found.seen = true,
            }
        }
        known.objects = Some(objects);
        known.casts.insert(to, found.clone());
        found
    }
}

pub(super) struct Query<'a, 'm> {
    pub cx: &'a mut Ctx<'m>,
    pub objects: &'a Objects,
    writes: &'a FieldWrites,
    known: &'a mut UnseenCasts,
}

impl<'a> Query<'a, '_> {
    /// Does nothing else have what `made`, used at `at`, is, nor what it holds where a copy as `to`
    /// copies that too (`None`: whatever it holds)?
    fn only_here(&mut self, made: Option<&Made>, at: Place, to: Option<TyId>) -> bool {
        let Some(made) = made.filter(|_| self.step()) else {
            return false;
        };
        if !self.makers_keep_none(made, to) {
            return false;
        }
        for &l in &made.vars {
            if !self.sources(l, at, to, &mut |q, m, at| q.only_here(m, at, to)) {
                return false;
            }
        }
        for (l, name) in &made.members_of {
            if !self.sources(*l, at, to, &mut |q, m, at| q.member(m, name, at, to)) {
                return false;
            }
        }
        for (name, ty, given) in &made.members {
            if let Some(as_) = self.copied_as(*ty, name, to) {
                if !self.only_here(given.as_ref(), at, as_) {
                    return false;
                }
            }
        }
        // Which member these are in isn't known.
        let copied = to.is_none_or(|t| self.copies_members(t));
        let held = made.held.iter().filter(|_| copied);
        for (ty, given) in held {
            if !self.cx.plain_value(*ty) && !self.only_here(given.as_ref(), at, None) {
                return false;
            }
        }
        true
    }

    fn step(&mut self) -> bool {
        self.known.steps = self.known.steps.saturating_sub(1);
        self.known.steps > 0
    }

    /// Do the classes and functions that make `made` keep it to themselves, and does no code of the
    /// object's own tell a copy as `to` from it (own_code.rs)?
    fn makers_keep_none(&mut self, made: &Made, to: Option<TyId>) -> bool {
        let mut by = made.by.clone();
        for c in &made.called {
            let Some(d) = self.function(c) else {
                return false;
            };
            by.push(d);
        }
        let fresh = fresh_functions(self.cx, by.iter().copied());
        let mut classes = fresh.iter().filter(|&&d| self.cx.adt(d).is_some());
        let classes: Vec<DefId> = classes.by_ref().copied().collect();
        fresh.iter().all(|&d| !self.converts_result(d))
            && by.iter().all(|d| fresh.contains(d))
            && classes.into_iter().all(|d| self.leaves_alone(d, to))
    }

    /// Does the function or the constructor of the class `d` give what it returns, or makes, to
    /// others as an object of another type? The conversion copies its fields, so
    /// `fresh_functions` takes it for a read of them.
    fn converts_result(&self, d: DefId) -> bool {
        let o = self.objects;
        match self.cx.adt(d) {
            Some(a) => a
                .ctor
                .is_some_and(|c| o.converted.contains(&(c, LocalId(0)))),
            None => (o.converted.iter()).any(|v| v.0 == d && o.returned.contains(v)),
        }
    }

    /// Is `name` of `made` such an object?
    fn member(&mut self, made: Option<&Made>, name: &str, at: Place, to: Option<TyId>) -> bool {
        let Some(made) = made.filter(|_| self.step()) else {
            return false;
        };
        if !made.by.is_empty() || !made.called.is_empty() || !made.members_of.is_empty() {
            return false;
        }
        for &l in &made.vars {
            if !self.sources(l, at, to, &mut |q, m, at| q.member(m, name, at, to)) {
                return false;
            }
        }
        let mut members = made.members.iter().filter(|m| m.0 == name);
        members.all(|(_, _, given)| self.only_here(given.as_ref(), at, to))
    }

    /// Is `l`, used at `at`, a variable whose object nothing else has, and does `is` say so of each
    /// value it may be?
    fn sources(
        &mut self,
        l: LocalId,
        at: Place,
        to: Option<TyId>,
        is: &mut dyn FnMut(&mut Self, Option<&Made>, Place) -> bool,
    ) -> bool {
        let o = self.objects;
        let v: Var = (at.0, l);
        let given = o.given.get(&v);
        // Not in a loop that it is declared outside of: the next turn sees what this one wrote.
        let around =
            |&(f, l): &Place| f == v.0 && within(l, at.1) && given.is_none_or(|g| !within(l, g.0));
        if o.loops.iter().any(around) {
            return false;
        }
        let passing = o.passing.get(&v).map_or(&[][..], Vec::as_slice);
        let mut silent = 0;
        for (used, look) in passing {
            let before = used.file == at.1.file && used.hi <= at.1.lo;
            silent += usize::from(match look {
                Look::Nothing => true,
                Look::Then => before,
                Look::Field(name) => before || !self.names(to, name),
                // (Of whatever type: the objects on the way are none of `to`.)
                Look::Path(names) => {
                    let named = |w: &str| w.is_empty() || names.iter().any(|n| n == w);
                    before || !self.writes.iter().any(|(_, w)| named(w))
                }
            });
        }
        let uses = o.named.get(&v).copied().unwrap_or(0) - silent;
        if uses != 1 + usize::from(given.is_some()) {
            return false;
        }
        if let Some((declared, made)) = given {
            return is(self, made.as_ref(), (v.0, *declared));
        }
        // A parameter: the captures of a closure come before its own.
        let Some(Some(Def::Fn(f))) = self.cx.defs.get(v.0 .0 as usize) else {
            return false;
        };
        let param = (l.0 as usize) < f.params.len();
        let index = (l.0 as usize).checked_sub(f.captures.len());
        let Some(i) = index.filter(|_| param) else {
            return false;
        };
        let Some(calls) = self.calls(v.0) else {
            return false;
        };
        !calls.is_empty()
            && (calls.iter()).all(|c| {
                let arg = c.args.get(i).and_then(Option::as_ref);
                is(self, arg, (c.f, c.at))
            })
    }

    /// May a write to a value of type `to` (`None`: not known) change the field `name`? One through an
    /// `any` or an interface may name what `to` hasn't.
    fn names(&mut self, to: Option<TyId>, name: &str) -> bool {
        let Some(to) = to else {
            return true;
        };
        let writes = self.writes;
        (writes.iter()).any(|(at, n)| {
            (n.is_empty() || n == name) && (at.is_none() || self.cx.written_at(to, *at, n))
        })
    }

    /// Every call of function `d`, where they are known.
    fn calls(&mut self, d: DefId) -> Option<Vec<&'a Call>> {
        let o = self.objects;
        let mut out: Vec<&Call> = vec![];
        for (to, calls) in &o.calls {
            if self.function(to) == Some(d) {
                out.extend(calls);
            }
        }
        if o.values.iter().any(|v| self.function(v) == Some(d)) {
            return None;
        }
        let Some(DefInfo::Fn(info)) = self.cx.info.get(d.0 as usize) else {
            return None;
        };
        let Some(class) = info.owner else {
            return Some(out);
        };
        let own = info.name.rsplit('.').next().unwrap_or_default();
        let name = own.to_string();
        if name == "constructor" {
            return Some(out);
        }
        if self.called_elsewhere(class, &name) {
            return None;
        }
        out.extend(o.calls.get(&Callable::Method(name)).into_iter().flatten());
        Some(out)
    }

    /// May the method `name` of `class` be called through a value held as `any`, or by std through an
    /// interface of its own?
    fn called_elsewhere(&mut self, class: DefId, name: &str) -> bool {
        let of_std = self.cx.adt(class).is_some_and(|a| {
            a.implements.iter().any(|b| {
                let methods = self.cx.iface(b.iface).map(|i| &i.methods);
                std_def(self.cx, b.iface)
                    && methods.is_some_and(|m| m.iter().any(|m| m.name == name))
            })
        });
        let names = &self.objects.any_names;
        if of_std || !(names.contains(&None) || names.contains(&Some(name.to_string()))) {
            return of_std;
        }
        if self.known.held.is_none() {
            self.known.held = Some(held_types(self.cx));
        }
        let held = self.known.held.clone().unwrap_or_default();
        held.into_iter()
            .any(|t| self.cx.view_class(t) && self.cx.class_members(t).iter().any(|m| m.0 == name))
    }

    fn function(&self, c: &Callable) -> Option<DefId> {
        let o = self.objects;
        match c {
            Callable::Fn(d) => Some(*d),
            Callable::Local(v) => {
                let mut v = *v;
                // A closure's capture of it, or a closure's of that one: each is in another function.
                while let Some(&outer) = o.captured.get(&v) {
                    v = outer;
                }
                o.closures.get(&Callable::Local(v)).copied()
            }
            Callable::Global(_) => o.closures.get(c).copied(),
            Callable::Method(_) => None,
        }
    }

    /// The type a copy as `to` copies the member `name` of type `ty` as, where that tells: as another
    /// type, whose objects the program writes to. `None`: it holds the member's object itself, or no
    /// write tells.
    pub(super) fn copied_as(
        &mut self,
        ty: TyId,
        name: &str,
        to: Option<TyId>,
    ) -> Option<Option<TyId>> {
        if self.cx.plain_value(ty) {
            return None;
        }
        let Some(to) = to else {
            return Some(None);
        };
        let fields = self.cx.view_fields(to).unwrap_or_default();
        let as_ = fields.into_iter().find(|f| f.0 == name)?.1;
        if self.cx.one_type(ty, as_) || !self.written(as_) {
            return None;
        }
        Some(Some(self.cx.present(as_)))
    }

    /// May a copy as `to` copy a member where that tells ([`Self::copied_as`])?
    fn copies_members(&mut self, to: TyId) -> bool {
        let fields = self.cx.view_fields(to).unwrap_or_default();
        (fields.into_iter()).any(|f| !self.cx.plain_value(f.1) && self.written(f.1))
    }

    /// Does the program write to an object or an array of type `t`, or to one within?
    fn written(&mut self, t: TyId) -> bool {
        let t = self.cx.present(t);
        // The writes to an array (`xs.push(x)`) aren't listed.
        let list = matches!(self.cx.ty.kind(t), TyKind::Array(_) | TyKind::Tuple(_));
        let (writes, told) = (self.writes, &mut self.known.written);
        list || self.cx.holds_written(t, writes, told)
    }
}

/// Is `part` within `whole`?
fn within(whole: Span, part: Span) -> bool {
    super::unseen::holds(whole, part)
}
