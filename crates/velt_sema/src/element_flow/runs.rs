//! Which run of a function a call is ([`Run`]): a helper called with cast rows and with other
//! objects (`each(rows, f); each(own, g)`) is walked once for each call, with the functions that
//! call passes it, so that what the one is given doesn't seem to reach the other. A function given
//! nothing that may be or hold an element, one called again within itself, and any past the limits
//! below has one run for all its calls.

use std::cell::RefCell;

use rustc_hash::{FxHashMap, FxHashSet};

use crate::hir::{DefId, TyKind};
use crate::hir::{Expr, ExprKind as E, FnDef, LocalId};

use super::edges::Edges;

/// A function, or a module variable's or a field's initializer, and which of its walks (0: the one
/// for every call that has none of its own).
pub(super) type Run = (DefId, u32);

/// The most calls within each other that have runs of their own.
const DEPTH: u32 = 5;
/// The most runs besides the shared ones.
const RUNS: usize = 1000;

#[derive(Default)]
pub(super) struct Runs {
    /// The run that made run `i + 1`, and how many are above it.
    made_in: Vec<(Run, u32)>,
    calls: FxHashMap<(*const Expr, Run), Run>,
    closures: FxHashMap<(DefId, Run), Run>,
    /// The function a parameter, a `const` or a capture holds, where that is known.
    bound: FxHashMap<(Run, LocalId), Run>,
    queue: Vec<Run>,
    queued: FxHashSet<Run>,
}

impl Runs {
    pub fn queue(&mut self, r: Run) {
        if self.queued.insert(r) {
            self.queue.push(r);
        }
    }

    pub fn next(&mut self) -> Option<Run> {
        self.queue.pop()
    }

    pub fn bind(&mut self, at: Run, l: LocalId, f: Run) {
        self.bound.insert((at, l), f);
    }

    /// A run of `d` of its own, made in `within`; the shared one past the limits.
    fn add(&mut self, d: DefId, within: Run) -> Run {
        let depth = |s: &Self, r: Run| match r.1 {
            0 => 0,
            i => s.made_in[i as usize - 1].1,
        };
        let above = depth(self, within) + 1;
        let mut up = Some(within);
        while let Some(r) = up {
            if r.0 == d {
                return (d, 0);
            }
            up = r.1.checked_sub(1).map(|i| self.made_in[i as usize].0);
        }
        if above > DEPTH || self.made_in.len() >= RUNS {
            return (d, 0);
        }
        self.made_in.push((within, above));
        (d, self.made_in.len() as u32)
    }
}

/// `e` out of the conversions around a function value.
pub(super) fn peel(mut e: &Expr) -> &Expr {
    while let E::ToDyn { expr: x, .. } | E::Upcast(x) | E::Cast(x) | E::WrapSome(x) = &e.kind {
        e = x;
    }
    e
}

impl<'a> Edges<'a, '_> {
    /// The function `e` is, where that is known.
    pub(super) fn function(&self, e: &Expr) -> Option<Run> {
        let e = peel(e);
        let f = match (&e.kind, self.cx.ty.kind(e.ty)) {
            (E::Closure(d), _) => self.closure(*d),
            (E::FnRef(d, _), _) => (*d, 0),
            (E::Local(l, _), t) => match (self.runs.borrow().bound.get(&(self.f, *l)), t) {
                (Some(&f), _) => f,
                (None, TyKind::Closure(d)) => (*d, 0),
                _ => return None,
            },
            (_, TyKind::Closure(d)) => (*d, 0),
            _ => return None,
        };
        self.fns.contains_key(&f.0).then_some(f)
    }

    /// The closure `d` made in this run: one of its own where the run is.
    pub(super) fn closure(&self, d: DefId) -> Run {
        let mut runs = self.runs.borrow_mut();
        if let Some(&known) = runs.closures.get(&(d, self.f)) {
            return known;
        }
        let r = match self.f.1 {
            0 => (d, 0),
            _ => runs.add(d, self.f),
        };
        runs.closures.insert((d, self.f), r);
        for c in self.fns.get(&d).into_iter().flat_map(|f| &f.captures) {
            if let Some(&f) = runs.bound.get(&(self.f, c.outer)) {
                runs.bind(r, c.inner, f);
            }
        }
        runs.queue(r);
        r
    }

    /// The run of `d` that the call `e` with `args` is.
    pub(super) fn called(&self, e: &Expr, d: DefId, args: &[Expr]) -> Run {
        let key = (e as *const Expr, self.f);
        if let Some(&known) = self.runs.borrow().calls.get(&key) {
            return known;
        }
        let f = self.fns[&d];
        let r = match f.params.iter().any(|p| self.carries(p.ty)) {
            true => self.runs.borrow_mut().add(d, self.f),
            false => (d, 0),
        };
        if r.1 > 0 {
            for (a, l) in arguments(f, args) {
                if let Some(g) = self.function(a) {
                    self.runs.borrow_mut().bind(r, l, g);
                }
            }
        }
        let mut runs = self.runs.borrow_mut();
        runs.calls.insert(key, r);
        runs.queue(r);
        r
    }
}

/// Each argument of a call of `f` with its parameter. A constructor's own first parameter is the
/// new object, which no argument gives.
pub(super) fn arguments<'e>(
    f: &FnDef,
    args: &'e [Expr],
) -> impl Iterator<Item = (&'e Expr, LocalId)> {
    let skip = f.params.len().saturating_sub(args.len());
    let params: Vec<LocalId> = f.params.iter().skip(skip).map(|p| p.local).collect();
    args.iter().zip(params)
}

pub(super) type Table = RefCell<Runs>;
