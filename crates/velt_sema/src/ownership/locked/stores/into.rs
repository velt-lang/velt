//! What a store reaches beyond the variable it names (`super::super::links`), and the walks that
//! find it.

use velt_common::Span;

use super::super::facts::Facts;
use super::super::later::Stored;
use super::super::links::{link_of, sources, Link};
use super::super::regions::{pat_locals, Key, Regions, GIVEN, IN, LEFT, MIXED, MOVED, OUT, SENT};
use super::super::summary::Summaries;
use super::proved::{Origins, Went};
use super::{holds_shared, is_handle, unshared, Stores};
use crate::body::places::{is_place, place_root};
use crate::ctx::Ctx;
use crate::hir::{Callee, DefId, Expr, ExprKind as E, FnDef, LocalId, Pat, TyKind};

/// Walks `bodies` until the sets of `r` no longer grow: first what the variables reach by
/// themselves, then what is stored into them through others.
pub(in super::super) fn grow(
    cx: &mut Ctx,
    r: &mut Regions,
    s: &Summaries,
    bodies: &mut [(DefId, FnDef)],
) {
    loop {
        r.changed = false;
        if r.some_given && r.origins.is_none() {
            r.origins = Some(Origins::of(cx, r, s, bodies).into());
            r.main = Some(r.by_plain_rule(cx, s, bodies).into());
        }
        for (d, f) in bodies.iter_mut() {
            super::visit(cx, r, s, *d, f, false);
        }
        if !r.changed {
            if r.follow {
                return;
            }
            r.follow = true;
        }
    }
}

impl Stores<'_, '_, '_, '_> {
    /// Is `place`, which a store goes into and whose root reaches one of `side`, of that side: not only an object
    /// of the callback's own that holds something of it? `itself`: into the object at `place`, not a part of it.
    fn is_of(&self, place: &Expr, itself: bool, side: u8) -> bool {
        let object = match &unshared(place).kind {
            E::Local(l, _) => Some(*l),
            E::Field { base, .. } | E::Index { base, .. } => match unshared(base).kind {
                E::Local(l, _) => Some(l),
                _ => None,
            },
            _ => None,
        };
        // (A new object holds what it is made of, and is of neither side.)
        let new = matches!(
            unshared(place).kind,
            E::New { .. } | E::AdtLit { .. } | E::ArrayLit(_) | E::Tuple(_)
        );
        let Some(l) = object.filter(|_| itself) else {
            return !(itself && new);
        };
        let home = |k: Key| self.r.homes.contains(&k) && self.r.get(k.0, k.1) & side != 0;
        self.r.links.part_of(self.r.key((self.def, l)), home)
    }

    pub(super) fn callee_name(&self, callee: &Callee) -> Option<String> {
        match callee {
            Callee::Def(g, _) => crate::ownership::locked::short_name(self.cx, *g),
            _ => None,
        }
    }

    /// Does a store into `place`, which reaches `dest`, put something that may be in the locked value too into the
    /// outside state ([`GIVEN`])?
    pub(super) fn may_go_out(&self, place: &Expr, itself: bool, (dest, b): (u8, u8)) -> bool {
        let both = b & GIVEN != 0 && dest & OUT != 0 && self.r.read.is_none();
        both && self.is_of(place, itself, OUT)
    }

    /// Does a store of `value` into `place`, which reaches `dest`, put something that surely is in the locked value too
    /// into the outside state ([`GIVEN`])?
    pub(super) fn given_goes_out(
        &self,
        place: &Expr,
        itself: bool,
        value: &Expr,
        (dest, b): (u8, u8),
    ) -> bool {
        self.may_go_out(place, itself, (dest, b)) && {
            let at = (self.def, value.clone());
            let of = self.r.origins.as_ref();
            of.is_some_and(|o| o.shares(self.r, &self.r.went_in, &at))
        }
    }

    /// May a store of `value` into `place`, which reaches `dest`, share an object of the callback's own between the two
    /// sides, without that it is proved? Then the plain rule decides ([`Regions::main`]), but where the objects are known
    /// to be two.
    pub(super) fn may_share(
        &mut self,
        place: &Expr,
        itself: bool,
        value: &Expr,
        (dest, b): (u8, u8),
    ) -> bool {
        let inside = IN | MOVED;
        let out = b & GIVEN != 0 && dest & OUT != 0;
        let within = b & SENT != 0 && dest & inside != 0;
        if !out && !within || self.r.read.is_some() {
            return false;
        }
        let side = if out { OUT } else { inside };
        if !self.is_of(place, itself, side) {
            return false;
        }
        let at = (self.def, value.clone());
        let others = [(out, &self.r.went_in), (within, &self.r.was_sent)];
        let meets = self.r.origins.as_ref().is_some_and(|o| {
            let mut stores = others.iter().filter(|x| x.0).flat_map(|x| x.1);
            stores.any(|s| o.may_meet(self.r, &at, s))
        });
        let Some(main) = self.r.main.as_ref().filter(|_| meets) else {
            return false;
        };
        let to = match place_root(place) {
            Some(l) => main.get(self.def, l),
            None => main.mentions(self.cx, self.def, place),
        };
        super::crosses(to, main.mentions(self.cx, self.def, value))
    }

    /// `value` is stored into `place`, which reaches `dest`: where that is outside, what is reached from it is so now
    /// ([`SENT`]).
    pub(super) fn sent(&mut self, place: &Expr, itself: bool, value: &Expr, dest: u8) {
        if self.rewrite || self.r.plain || dest & OUT == 0 || self.r.read.is_some() {
            return;
        }
        if self.cx.inert(value.ty) || !self.is_of(place, itself, OUT) {
            return;
        }
        for k in self.own_reached(value) {
            self.r.some_given = true;
            self.r.add(k.0, k.1, SENT);
        }
        self.went(value, true, |r| &mut r.was_sent);
    }

    /// Does a store of `value` into `place`, which reaches `dest`, put something into the locked value that a call
    /// surely put outside as it is ([`LEFT`])?
    pub(super) fn left_comes_in(
        &self,
        place: &Expr,
        itself: bool,
        value: &Expr,
        (dest, b): (u8, u8),
    ) -> bool {
        let inside = IN | MOVED;
        if b & LEFT == 0 || dest & inside == 0 || self.r.read.is_some() {
            return false;
        }
        let at = (self.def, value.clone());
        let of = self.r.origins.as_ref();
        of.is_some_and(|o| o.holds_left(self.r, &self.r.went_out, &at))
            && self.is_of(place, itself, inside)
    }

    /// A call puts a part of `value`, an object of the callback's own, outside, and gets it as it is.
    pub(super) fn leaves(&mut self, value: &Expr) {
        if self.r.plain {
            return;
        }
        for k in self.own_reached(value) {
            self.r.some_given = true;
            self.r.add(k.0, k.1, LEFT);
        }
        self.went(value, true, |r| &mut r.went_out);
    }

    /// Notes that `value` went somewhere.
    fn went(&mut self, value: &Expr, whole: bool, to: fn(&mut Regions) -> &mut Vec<Went>) {
        let d = self.def;
        let all = to(self.r);
        if all
            .iter()
            .any(|w| w.value.0 == d && w.value.1.span == value.span)
        {
            return;
        }
        let value = (d, value.clone());
        all.push(Went { value, whole });
        self.r.changed = true;
    }

    /// The variables that are no homes among those that `value` may be, be a part of or hold, and that those may be in.
    fn own_reached(&mut self, value: &Expr) -> Vec<Key> {
        let mut held = vec![];
        self.held_by(self.def, value, &mut vec![], &mut held);
        let all = held.into_iter().flat_map(|k| self.r.links.reached(k));
        all.filter(|k| !self.r.homes.contains(k)).collect()
    }

    /// Does the call at `span` put one object into the locked value and outside it: into which argument outside, and
    /// whether that is sure? It gets the arguments as they are, so no copy of one helps.
    pub(super) fn puts_on_both(
        &self,
        callee: &Callee,
        span: Span,
        args: &[Expr],
        bits: &[u8],
    ) -> Option<(usize, bool)> {
        // (A `read` callback puts nothing into the value.)
        if self.r.read.is_some() {
            return None;
        }
        let inside = IN | MOVED;
        let of = |i: usize, side: u8, others: u8| {
            let b = bits.get(i).copied().unwrap_or(0);
            let is = b & side != 0 && args.get(i).is_some_and(|a| self.is_of(a, true, side));
            is.then_some(b & (others | MIXED) == 0)
        };
        let mut found = None;
        for (_, i, j, sure) in self.s.both(callee, span) {
            for (i, j) in [(i, j), (j, i)] {
                let (Some(a), Some(b)) = (of(i, inside, OUT), of(j, OUT, inside)) else {
                    continue;
                };
                if sure && a && b {
                    return Some((j, true));
                }
                found = Some((j, false));
            }
        }
        found
    }

    /// The call at `span` puts one object into the locked value and into something of the callback's own: what that
    /// holds is of the value too ([`GIVEN`]).
    pub(super) fn given_beside(&mut self, callee: &Callee, span: Span, args: &[Expr], bits: &[u8]) {
        let inside = IN | MOVED;
        if self.r.plain {
            return;
        }
        for (_, i, j, _) in self.s.both(callee, span) {
            for (i, j) in [(i, j), (j, i)] {
                let (Some(a), Some(b)) = (args.get(i), args.get(j)) else {
                    continue;
                };
                // Or outside it: that goes into the value as a copy ([`LEFT`]).
                if bits[i] & OUT != 0 && self.r.read.is_none() && self.is_of(a, true, OUT) {
                    self.leaves(b);
                }
                if bits[i] & inside == 0 || !self.is_of(a, true, inside) {
                    continue;
                }
                self.went(b, false, |r| &mut r.went_in);
                for l in self.sources(b) {
                    if !self.r.is_home(self.def, l) {
                        self.r.some_given = true;
                        self.r.add(self.def, l, GIVEN);
                    }
                }
            }
        }
    }

    /// `value` is stored into `place`, which reaches `dest`: where that is of the locked value, all that is
    /// reached from it is so now ([`GIVEN`]).
    pub(super) fn goes_in(&mut self, place: &Expr, itself: bool, value: &Expr, dest: u8) {
        let inside = IN | MOVED;
        if self.rewrite || self.r.plain || dest & inside == 0 || self.r.read.is_some() {
            return;
        }
        if self.cx.inert(value.ty) || !self.is_of(place, itself, inside) {
            return;
        }
        for k in self.own_reached(value) {
            self.r.some_given = true;
            self.r.add(k.0, k.1, GIVEN);
        }
        self.went(value, true, |r| &mut r.went_in);
    }

    /// Is `place` an object that a call made, stored into the locked value and gave back, or a part of it?
    pub(super) fn is_given_back(&mut self, place: &Expr) -> bool {
        if let Some(l) = place_root(place) {
            return self.r.given_back.contains(&self.r.key((self.def, l)));
        }
        let mut x = unshared(place);
        while let E::Field { base, .. } | E::Index { base, .. } = &x.kind {
            x = unshared(base);
        }
        let (r, cx, d) = (&*self.r, &mut *self.cx, self.def);
        self.s.gives_made(x, |a| r.mentions(cx, d, a))
    }

    /// An outside variable the callback captured, stored into the value as a copy (or, `itself`,
    /// as the same object): a later use of the variable would not see the value's copy, or
    /// would share it with other threads (reported by `super::later`).
    pub(super) fn note_inward(&mut self, e: &Expr, dest: u8, itself: bool) {
        if dest & IN == 0 {
            return;
        }
        // An explicit `.clone()` is a fresh object: nothing to report. A variable stored into
        // an optional or wider place (`v.r = r`, `r: R` into `R | null`) is still the variable.
        let mut x = unshared(e);
        while let E::Upcast(inner) | E::WrapSome(inner) = &x.kind {
            x = unshared(inner);
        }
        // A struct of plain fields (a handle) behaves the same as its copy here, and so does
        // one that also holds `shared` values: its copy reaches the same shared objects.
        // A record with named members is a brand of its record.
        let ty = self.cx.brand_base(x.ty).unwrap_or(x.ty);
        let identity = self.cx.class_of(ty).is_some()
            || matches!(self.cx.ty.kind(ty), TyKind::Array(_))
            || (holds_shared(self.cx, ty) && !is_handle(self.cx, self.s, ty, 0));
        let outer = place_root(x).and_then(|l| self.r.captured_var(self.def, l));
        if let (Some(outer), true) = (outer, identity) {
            match itself {
                false if dest & MIXED != 0 => self.r.mixed.push((outer, e.span, Stored::Perhaps)),
                false if self.into_given => self.r.mixed.push((outer, e.span, Stored::HandedBack)),
                _ => self.inward.push((outer, e.span, itself)),
            }
        } else if let (false, true, true) = (itself, identity, !matches!(x.kind, E::Local(..))) {
            let (vars, how) = self.r.handed_back(self.cx, self.def, x);
            let how = match dest & MIXED != 0 {
                true => Stored::Perhaps,
                false => how,
            };
            let vars = vars.into_iter().map(|l| (l, e.span, how));
            self.r.mixed.extend(vars);
        }
    }

    /// The variables that `e`, in body `d`, may be, be a part of or hold: those of a closure that gives it too.
    /// `seen`: the closures looked at.
    pub(super) fn held_by(
        &mut self,
        d: DefId,
        e: &Expr,
        seen: &mut Vec<DefId>,
        out: &mut Vec<Key>,
    ) {
        let mut of = vec![];
        {
            let r = &*self.r;
            sources(self.cx, &r.sums, e, &|n| r.captures(n), &mut of);
        }
        out.extend(of.into_iter().map(|l| self.r.key((d, l))));
        for n in self.r.closures_in(e) {
            if seen.contains(&n) {
                continue;
            }
            seen.push(n);
            for x in self
                .r
                .results
                .get(&n)
                .cloned()
                .iter()
                .flat_map(|r| r.iter())
            {
                self.held_by(n, x, seen, out);
            }
        }
    }

    /// The closures that are called at `at` get `args`, which reach `bits`, where that is all their
    /// parameters get ([`Regions::only_called`]).
    pub(super) fn given_to(&mut self, at: Span, args: &[Expr], bits: &[u8]) {
        for n in self.r.closures.get(&at).cloned().unwrap_or_default() {
            if !self.r.only_called.contains(&n) {
                continue;
            }
            let params = self.r.params.get(&n).cloned().unwrap_or_default();
            for (p, (a, b)) in params.into_iter().zip(args.iter().zip(bits)) {
                let x = unshared(a);
                self.r.add(n, p, *b);
                if let (true, Some(root)) = (is_place(x), place_root(x)) {
                    self.r.link(n, p, (self.def, root));
                }
                let to = self.sources(x);
                self.r.relate(n, p, link_of(x), self.def, &to);
                self.relate_made((n, p), Link::Part, x);
            }
        }
    }

    /// Bind the locals of `p` to parts of `of`, which reaches `b`.
    pub(super) fn bind(&mut self, p: &Pat, b: u8, of: &Expr) {
        let mut ls = vec![];
        pat_locals(p, &mut ls);
        let to = self.sources(of);
        self.relate_twice(&ls, of);
        for l in ls {
            self.r.add(self.def, l, b);
            self.r.relate(self.def, l, Link::Part, self.def, &to);
            self.relate_made((self.def, l), Link::Part, of);
        }
    }

    /// Variable `k` is `link` of what the closures that `e` calls, or gives to a call, made and gave back.
    pub(super) fn relate_made(&mut self, k: Key, link: Link, e: &Expr) {
        if self.r.closures_in(e).is_empty() {
            return;
        }
        let mut made = vec![];
        self.held_by(self.def, e, &mut vec![], &mut made);
        for (d, l) in made {
            if d != self.def {
                self.r.relate(k.0, k.1, link, d, &[l]);
            }
        }
    }

    /// The variables `e`'s value may be, be a part of or hold (`super::links`).
    pub(super) fn sources(&mut self, e: &Expr) -> Vec<LocalId> {
        let mut out = vec![];
        let r = &*self.r;
        sources(self.cx, &r.sums, e, &|n| r.captures(n), &mut out);
        out
    }

    /// `value`, which reaches `b`, is stored into `place`: so do the variables whose objects that
    /// may change. `whole`: into the object at `place` itself, not a part of it.
    pub(super) fn stored(&mut self, place: &Expr, whole: bool, value: &Expr, b: u8) {
        if !self.r.follow {
            return;
        }
        let part = !(whole && matches!(place.kind, E::Local(..)));
        let held = self.sources(value);
        let into = place_root(place).map_or_else(|| self.sources(place), |l| vec![l]);
        for l in into {
            self.r.stored(self.def, l, b, part);
            if !self.r.is_home(self.def, l) {
                self.r.relate(self.def, l, Link::Holds, self.def, &held);
                self.relate_made((self.def, l), Link::Holds, value);
            }
        }
    }

    /// `value`, which reaches the bits beside it, is given to the function value `f`, or to the
    /// one `callee` calls: it may keep it in what it captured, which it was got from
    /// (`const add = b.adder; add(v.p)`).
    pub(super) fn kept_by(&mut self, f: Option<&Expr>, callee: &Callee, (value, b): (&Expr, u8)) {
        let f = match (f, callee) {
            (Some(f), _) => f,
            (None, Callee::Indirect(c)) => c,
            _ => return,
        };
        self.stored(f, false, value, b);
    }
}
