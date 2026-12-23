//! Which types are proxiable (proxy_typed.rs): the closure of a pass's facts under the rules of
//! #823's design, computed once after the pass. Rule 1: the class and object types an `any` is
//! converted to, and what the fields read on them hold; rule 2: what those are upcast to;
//! rule 3: a class's whole hierarchy.

use rustc_hash::FxHashSet;

use velt_sema::hir::{self, AdtKind, DefId, TyId, TyKind};

use super::any_proxy::PRELUDE_PROXY;
use super::boxing::Boxing;
use super::Cx;

impl Cx<'_> {
    /// Record a read of the value of field `index` of a `bty` value, in a program that makes
    /// proxies: on a proxiable `bty` it converts the `get` trap's answer to the field's type,
    /// which `close_proxies` closes over. A private name (`#f`) is never asked of a trap.
    pub(super) fn note_proxy_read(&mut self, bty: TyId, index: u32) {
        if !self.boxing.proxies_anywhere {
            return;
        }
        let TyKind::Adt(d, _) = self.kind(bty) else {
            return;
        };
        let hir::Def::Adt(a) = self.hir.def(d) else {
            return;
        };
        if a.fields
            .get(index as usize)
            .is_none_or(|f| f.name.starts_with('#'))
        {
            return;
        }
        let fty = self.member_ty(bty, index);
        self.facts.proxy_reads.insert((bty, fty));
    }

    /// The proxiable types implied by this pass's facts (rules 1 to 3 of #823's design), and
    /// the counts they need.
    pub(super) fn close_proxies(&mut self, next: &mut Boxing) {
        // The pairs of `Program::object_views` make their types hold a view; any conversion does
        // where the program makes proxies of its own.
        let anywhere = self.facts.proxy_new || self.hir.nothing_slots;
        let views = self.object_view_pairs();
        if !anywhere && views.is_empty() {
            return;
        }
        next.proxies_anywhere |= anywhere;
        if next.proxy_class.is_none() {
            next.proxy_class = (0..self.hir.defs.len() as u32)
                .map(DefId)
                .find(|d| matches!(self.hir.def(*d), hir::Def::Adt(a) if a.name == PRELUDE_PROXY));
        }
        let Some(proxy) = next.proxy_class else {
            return;
        };
        let mut targets: Vec<TyId> = views.into_iter().map(|p| p.1).collect();
        if next.proxies_anywhere {
            targets.extend(self.facts.proxy_targets.iter().copied());
        }
        // A proxy held as a record is a record view of it (record_view.rs), no tagged pointer.
        targets.retain(|t| !next.record_views.contains(t));
        for &t in &targets {
            self.add_proxiable(next, t, proxy);
        }
        // To a fixed point: rule 2, what a proxiable value is upcast to; and rule 1 closed
        // here rather than one layer per pass: a field read on a proxiable value converts the
        // `get` trap's answer to the field's type (`Glue::ProxyGet`), so the classes and object
        // types that field holds may hold a proxy too.
        let casts: Vec<(TyId, TyId)> = self.facts.proxy_casts.iter().copied().collect();
        let mut reads: Vec<(TyId, TyId)> = match next.proxies_anywhere {
            true => self.facts.proxy_reads.iter().copied().collect(),
            false => vec![],
        };
        let mut seen = FxHashSet::default();
        let mut tried: FxHashSet<TyId> = targets.iter().copied().collect();
        let mut walked = FxHashSet::default();
        loop {
            let mut changed = false;
            for &(from, to) in &casts {
                if !seen.contains(&(from, to)) && self.proxiable_in(next, from) {
                    seen.insert((from, to));
                    self.add_proxiable(next, to, proxy);
                    changed = true;
                }
            }
            let mut held = vec![];
            reads.retain(|&(base, field)| {
                let read = self.proxiable_in(next, base);
                if read {
                    held.push(field);
                }
                !read
            });
            let mut found = vec![];
            for f in held {
                self.proxy_held(f, &mut found, &mut walked);
            }
            for t in found {
                if !next.record_views.contains(&t) && tried.insert(t) {
                    self.add_proxiable(next, t, proxy);
                    targets.push(t);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        self.close_nothings(next, &casts);
        let traced = targets.into_iter().filter(|&t| match self.raw_kind(t) {
            TyKind::Adt(_, args) if self.is_class(t) => args.is_empty(),
            _ => next.proxy_types.contains(&t),
        });
        next.proxy_traced.extend(traced.collect::<Vec<_>>());
        let pty = self.intern(TyKind::Adt(proxy, vec![]));
        next.proxy_traced.insert(pty);
    }

    /// The proxiable types whose values may be a view of a nothing the program writes: those a
    /// literal one is converted to (a class: its whole hierarchy), and what they are upcast to.
    fn close_nothings(&mut self, next: &mut Boxing, casts: &[(TyId, TyId)]) {
        let mut work: Vec<TyId> = self.facts.nothing_targets.iter().copied().collect();
        while let Some(t) = work.pop() {
            if !self.proxiable_in(next, t) || self.nothing_in(next, t) {
                continue;
            }
            match self.raw_kind(t) {
                TyKind::Adt(d, _) if self.is_class(t) => {
                    next.nothing_roots.insert(self.class_root(*d));
                }
                _ => {
                    next.nothing_types.insert(t);
                }
            }
            let of = |from: TyId| self.nothing_in(next, from);
            work.extend(casts.iter().filter(|c| of(c.0)).map(|c| c.1));
        }
    }

    /// Into `out`: the class and object types a value of type `t` converted out of an `any`
    /// may be (`any_unbox`), through options, arrays, unions and shared cells. `walked`: the
    /// types looked through already (a union may hold arrays of itself).
    fn proxy_held(&mut self, t: TyId, out: &mut Vec<TyId>, walked: &mut FxHashSet<TyId>) {
        if !walked.insert(t) {
            return;
        }
        match self.kind(t) {
            TyKind::Adt(d, _) => match self.hir.def(d) {
                hir::Def::Adt(_) => out.push(t),
                hir::Def::Enum(_) => {
                    for p in self.part_types(t) {
                        self.proxy_held(p, out, walked);
                    }
                }
                _ => {}
            },
            TyKind::Option(e, _) | TyKind::Array(e) | TyKind::Shared(e) => {
                self.proxy_held(e, out, walked)
            }
            _ => {}
        }
    }

    /// Make `t` proxiable in `next` when it is a class (rule 3: its whole hierarchy) or an
    /// object type; either is counted.
    fn add_proxiable(&mut self, next: &mut Boxing, t: TyId, proxy: DefId) {
        match self.raw_kind(t) {
            TyKind::Adt(d, _) if self.is_class(t) => {
                if *d == proxy {
                    return;
                }
                let root = self.class_root(*d);
                next.proxy_roots.insert(root);
                next.roots.insert(root);
            }
            TyKind::Adt(d, _) => {
                // A function with properties (`#call`, a class value `#new`) is called, which
                // a proxy of it can't be yet: its conversions stay the function itself.
                if self.is_function_object(t) {
                    return;
                }
                if matches!(self.hir.def(*d), hir::Def::Adt(a) if a.kind == AdtKind::Anon) {
                    next.proxy_types.insert(t);
                    next.boxes.insert(t);
                }
            }
            _ => {}
        }
    }

    /// Is `t` one of [`Self::close_nothings`]'s types in `b`?
    pub(super) fn nothing_in(&self, b: &Boxing, t: TyId) -> bool {
        match self.raw_kind(t) {
            TyKind::Adt(d, _) if self.is_class(t) => b.nothing_roots.contains(&self.class_root(*d)),
            _ => b.nothing_types.contains(&t),
        }
    }

    pub(super) fn proxiable_in(&self, b: &Boxing, t: TyId) -> bool {
        match self.raw_kind(t) {
            TyKind::Adt(d, _) if self.is_class(t) => {
                b.proxy_roots.contains(&self.class_root(*d)) && !b.record_views.contains(&t)
            }
            _ => b.proxy_types.contains(&t),
        }
    }
}
