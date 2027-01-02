//! What a call of a closure gives (`const get = (i) => g.nodes[i + k]; by.set(1, get(0));`): what its body
//! returns, not all that it captured. Of a closure that captured something from outside the lock a part of the
//! locked value would else count as an outside object too, and a store of it as one across the lock, which
//! makes a copy.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::Span;

use super::facts::{Facts, Plain};
use super::gives::Results;
use super::regions::{reach, reach_by, Key, Regions, GIVEN, LEFT, MIXED, SENT};
use super::stores::{std_def, unshared};
use super::summary::{bits_of, Summaries};
use crate::ctx::Ctx;
use crate::hir::{
    Callee, DefId, Expr, ExprKind as E, FnDef, LocalId, Stmt, StmtKind as S, TyId, TyKind,
};
use crate::visit_ref::{self, Visit};

/// So many calls within one another are followed, and so many for one expression.
const MAX_DEPTH: u32 = 6;
const MAX_CALLS: u32 = 200;

impl Regions {
    /// Notes what the closures among `bodies` return and throw. Not a generator's: what it yields is in what it gives.
    pub(super) fn note_results(&mut self, bodies: &[(DefId, FnDef)]) {
        for (d, f) in bodies {
            let mut thrown = vec![];
            visit_ref::exprs(&f.body.block, &mut |e| {
                if let E::Throw(x) = &e.kind {
                    thrown.push((**x).clone());
                }
            });
            if !thrown.is_empty() {
                self.thrown.insert(*d, thrown.into());
            }
            if !f.is_generator && !f.is_async {
                self.results.insert(*d, super::results(f).into());
            }
        }
    }

    /// Finds the closures that are only called ([`Regions::only_called`]): `const put = (b, n) => { b.it = n; };`,
    /// named nowhere but in calls. Their parameters reach what those give them, and not anything.
    pub(super) fn find_only_called(&mut self, bodies: &[(DefId, FnDef)]) {
        let mut uses = Uses {
            body: self.callback,
            made: FxHashMap::default(),
            closures: vec![],
            called: vec![],
            named: vec![],
        };
        for (d, f) in bodies {
            uses.body = *d;
            visit_ref::block(&f.body.block, &mut uses);
        }
        let mut named: FxHashMap<Key, usize> = FxHashMap::default();
        for k in &uses.named {
            *named.entry(self.key(*k)).or_default() += 1;
        }
        let mut called: FxHashMap<Key, Vec<Span>> = FxHashMap::default();
        for (k, at) in &uses.called {
            called.entry(self.key(*k)).or_default().push(*at);
        }
        let mut found = vec![];
        for (k, n) in &uses.made {
            let once = uses.closures.iter().filter(|c| *c == n).count() == 1;
            let known = |at: &Span| {
                let of = self.closures.get(at).is_some_and(|c| c[..] == [*n]);
                of && self.named.get(at).is_none_or(Vec::is_empty)
            };
            let calls = called.get(k).map_or(&[][..], Vec::as_slice);
            let all = named.get(k).copied().unwrap_or(0) == calls.len() && calls.iter().all(known);
            if once && all && self.results.contains_key(n) {
                found.push(*n);
            }
        }
        for n in found {
            for p in self.params.get(&n).cloned().unwrap_or_default() {
                self.bits.remove(&(n, p));
            }
            self.only_called.insert(n);
        }
    }

    /// Is `place`, which a store goes into, a container or an object literal made in the callback that only its
    /// variables have ([`Regions::own_new`])? It may hold what is of either side: where it or a part of it goes on,
    /// that is asked. Not in a `read` callback, which counts its value's objects in a way of its own.
    pub(super) fn is_own_new(&self, d: DefId, place: &Expr) -> bool {
        let E::Local(l, _) = unshared(place).kind else {
            return false;
        };
        self.read.is_none() && self.own_new.contains(&self.key((d, l)))
    }

    /// Finds the variables of [`Regions::own_new`]: declared with a new array, `Map` or `Set`, an object literal or a
    /// `new` that is given nothing counted (a constructor may put the object into what it is given), or as another
    /// name of such a one, and never assigned.
    pub(super) fn find_own_new(&mut self, cx: &mut Ctx, bodies: &[(DefId, FnDef)]) {
        let mut assigned = FxHashSet::default();
        let mut named = vec![];
        for (d, f) in bodies {
            let mut made = Made::default();
            visit_ref::block(&f.body.block, &mut made);
            for (l, ty, args) in made.new {
                if container(cx, ty) || args.iter().all(|t| cx.inert(*t)) {
                    self.own_new.insert((*d, l));
                }
            }
            assigned.extend(made.assigned.into_iter().map(|l| self.key((*d, l))));
            let names = made.names.into_iter();
            named.extend(names.map(|(l, of)| ((*d, l), self.key((*d, of)))));
        }
        self.own_new.retain(|k| !assigned.contains(k));
        loop {
            let more = named.iter().filter(|(l, of)| {
                self.own_new.contains(of) && !self.own_new.contains(l) && !assigned.contains(l)
            });
            let more: Vec<Key> = more.map(|x| x.0).collect();
            if more.is_empty() {
                return;
            }
            self.own_new.extend(more);
        }
    }

    /// The sets by the plain rule ([`Regions::main`]).
    pub(super) fn by_plain_rule(
        &self,
        cx: &mut Ctx,
        s: &Summaries,
        bodies: &mut [(DefId, FnDef)],
    ) -> Regions {
        let mut m = Regions::new(self.callback, bodies, &self.moved);
        m.plain = true;
        m.sums = self.sums.clone();
        if !s.firm.is_empty() {
            let all = std::rc::Rc::make_mut(&mut m.sums);
            all.extend(s.firm.iter().map(|(g, x)| (*g, x.clone())));
        }
        (m.read, m.lock_opaque) = (self.read, self.lock_opaque);
        m.lock_tys = self.lock_tys.clone();
        m.resolved = self.resolved.clone();
        (m.named, m.closures) = (self.named.clone(), self.closures.clone());
        super::stores::grow(cx, &mut m, s, bodies);
        m
    }

    /// Is `l` a parameter of a closure that is only called?
    pub(super) fn called_with(&self, (n, l): Key) -> bool {
        self.only_called.contains(&n) && self.params.get(&n).is_some_and(|ps| ps.contains(&l))
    }

    /// Did something go into a container of both sides?
    pub(super) fn any_mixed(&self) -> bool {
        self.bits.values().any(|b| b & MIXED != 0)
    }

    /// The regions a value of `e` (in body `d`) may reach.
    pub(super) fn mentions(&self, cx: &mut Ctx, d: DefId, e: &Expr) -> u8 {
        if self.plain {
            let local = |l: LocalId| u64::from(self.get(d, l));
            let mut facts = Plain(cx);
            return reach(&mut facts, &self.sums, e, &local, &|n| self.captures(n)) as u8;
        }
        self.calls_followed.set(0);
        self.mentions_at(cx, d, e, 0)
    }

    fn mentions_at(&self, cx: &mut Ctx, d: DefId, e: &Expr, depth: u32) -> u8 {
        let local = |l: LocalId| u64::from(self.get(d, l));
        let captured = |n: DefId| self.captures(n);
        let mut call = |cx: &mut Ctx, f: &Expr, args: &[Expr]| {
            self.call_gives(cx, d, (f, args), depth).map(u64::from)
        };
        let b = reach_by(cx, &self.sums, e, &local, &captured, &mut call) as u8;
        // What a closure makes, puts into the locked value and gives back is of no variable here.
        if !self.some_given || b & GIVEN != 0 || depth >= MAX_DEPTH || cx.inert(e.ty) {
            return b;
        }
        let mut given = 0;
        for n in self.closures_in(e) {
            for x in self.results.get(&n).iter().flat_map(|r| r.iter()) {
                given |= self.mentions_at(cx, n, x, depth + 1) & (GIVEN | LEFT | SENT);
            }
        }
        b | given
    }

    /// The closures whose results what `e` gives may hold: made in it, given to a call there, or called.
    pub(super) fn closures_in(&self, e: &Expr) -> Vec<DefId> {
        let mut out = vec![];
        visit_ref::exprs_in(e, &mut |x| match &x.kind {
            E::Closure(n) => out.push(*n),
            E::Local(..) => out.extend(self.closures.get(&x.span).into_iter().flatten()),
            E::Call {
                callee: Callee::Indirect(f),
                ..
            } => out.extend(self.closures.get(&f.span).into_iter().flatten()),
            _ => {}
        });
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The regions the call `f(args)` of a function value in body `d` may give, by what the functions it may be
    /// return; `None`: that isn't known. What a parameter reaches, what is stored into it too, is in the sets.
    fn call_gives(
        &self,
        cx: &mut Ctx,
        d: DefId,
        (f, args): (&Expr, &[Expr]),
        depth: u32,
    ) -> Option<u8> {
        let followed = self.calls_followed.get();
        if depth >= MAX_DEPTH || followed >= MAX_CALLS || !self.resolved.contains(&f.span) {
            return None;
        }
        self.calls_followed.set(followed + 1);
        let mut out = 0;
        for n in self.closures.get(&f.span)? {
            for e in self.results.get(n)?.iter() {
                out |= self.mentions_at(cx, *n, e, depth + 1);
            }
        }
        for g in self.named.get(&f.span)? {
            let Results::Body = cx.results(*g) else {
                return None;
            };
            for i in bits_of(self.sums.get(g)?.returned()) {
                out |= self.mentions_at(cx, d, args.get(i)?, depth + 1);
            }
        }
        Some(out)
    }
}

/// Is `ty` an array, or the library's `Map` or `Set`?
fn container(cx: &Ctx, ty: TyId) -> bool {
    match cx.ty.kind(ty) {
        TyKind::Array(_) | TyKind::Map(..) => true,
        TyKind::Adt(c, _) => {
            let name = cx.adt(*c).map(|a| a.name.as_str());
            std_def(cx, *c) && name.is_some_and(|n| matches!(n, "Map" | "Set"))
        }
        _ => false,
    }
}

/// How the variables that closures are declared with are used in some bodies.
struct Uses {
    body: DefId,
    made: FxHashMap<Key, DefId>,
    closures: Vec<DefId>,
    /// Where one is called, and where one is named, in a call too.
    called: Vec<(Key, Span)>,
    named: Vec<Key>,
}

impl Visit for Uses {
    fn stmt(&mut self, s: &Stmt) {
        if let S::Let {
            local,
            init: Some(init),
        } = &s.kind
        {
            if let E::Closure(n) = unshared(init).kind {
                self.made.insert((self.body, *local), n);
            }
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            E::Local(l, _) => self.named.push((self.body, *l)),
            E::Closure(n) => self.closures.push(*n),
            E::Call {
                callee: Callee::Indirect(f),
                ..
            } => {
                if let E::Local(l, _) = f.kind {
                    self.called.push(((self.body, l), f.span));
                }
            }
            _ => {}
        }
    }
}

/// The variables a body declares with a new object, each with its type and those of its constructor's arguments;
/// those declared as another's value; and those it assigns.
#[derive(Default)]
struct Made {
    new: Vec<(LocalId, TyId, Vec<TyId>)>,
    names: Vec<(LocalId, LocalId)>,
    assigned: Vec<LocalId>,
}

impl Visit for Made {
    fn stmt(&mut self, s: &Stmt) {
        let S::Let {
            local,
            init: Some(init),
        } = &s.kind
        else {
            return;
        };
        let x = unshared(init);
        match &x.kind {
            E::New { args, .. } => {
                let args = args.iter().map(|a| a.ty).collect();
                self.new.push((*local, x.ty, args));
            }
            E::ArrayLit(_) | E::AdtLit { .. } => self.new.push((*local, x.ty, vec![])),
            E::Local(l, _) => self.names.push((*local, *l)),
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        if let E::Assign { place, .. } = &e.kind {
            if let E::Local(l, _) = place.kind {
                self.assigned.push(l);
            }
        }
    }
}
