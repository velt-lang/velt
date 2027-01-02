//! What a store reaches beyond the variable it names (`super::super::links`), and the walks that
//! find it.

use velt_common::Span;

use super::super::links::{link_of, sources, Link};
use super::super::regions::{pat_locals, Regions};
use super::super::summary::Summaries;
use super::{unshared, Stores};
use crate::body::places::{is_place, place_root};
use crate::ctx::Ctx;
use crate::hir::{Callee, DefId, Expr, ExprKind as E, FnDef, LocalId, Pat};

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
            }
        }
    }

    /// Bind the locals of `p` to parts of `of`, which reaches `b`.
    pub(super) fn bind(&mut self, p: &Pat, b: u8, of: &Expr) {
        let mut ls = vec![];
        pat_locals(p, &mut ls);
        let to = self.sources(of);
        for l in ls {
            self.r.add(self.def, l, b);
            self.r.relate(self.def, l, Link::Part, self.def, &to);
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
