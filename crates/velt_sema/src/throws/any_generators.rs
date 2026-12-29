//! May the program hold a generator as `any` (#4466)? An array pattern on an `any` then takes a
//! generator's values one at a time through std's `AnyTake` and closes it, as JavaScript's
//! destructuring does (`body/any_take.rs`); in a program that holds none, the pattern reads by
//! index, as it reads an array, and costs what it did before generators could be held as `any`.
//!
//! The types converted to `any` are known in full only after inference: a pattern checked before
//! the conversion that makes it a generator's is read by index, and the program is checked again
//! with the hook (`FnTypeSeeds::any_generators`), as other seeds are found.

use rustc_hash::FxHashSet;
use velt_common::Span;

use super::any_calls::{larger_than, std_class, subst, MAX_NESTING, MAX_TYPES, MAX_TYPE_SIZE};
use crate::ctx::Ctx;
use crate::defs::IfaceMethod;
use crate::hir::{DefId, TyId, TyKind};

impl Ctx<'_> {
    /// An `any` is converted to `to`, which is or holds the generator types `gens`: a generator it
    /// holds may throw anything, so a type written without an error type takes `any`'s errors as
    /// for a promise ([`Self::seed_any_promise`]). `cast`: the type of the assertion that converts
    /// it, whose own sites take them.
    pub(crate) fn seed_any_generators(&mut self, to: TyId, gens: &[TyId], cast: Option<Span>) {
        let Some(any) = self.any_error() else {
            return;
        };
        self.fn_sites.any_promises = true;
        if !self.any_calls_now() {
            return;
        }
        let whole = self.promise_part(to);
        for &g in gens {
            let had = self.rejection_error(g);
            if self.error_outside(had, Some(any)).is_none() {
                continue;
            }
            // Each one written in the assertion (`{ a: Generator<T>; b: Generator<T>[] }`).
            let sites = cast.map_or(vec![], |c| self.promise_sites_in(c, g));
            if !sites.is_empty() {
                for s in sites {
                    self.seed_site_with(s, any);
                }
                continue;
            }
            let from = self.with_rejection_error(g, any);
            if whole != Some(g) || !self.seed_promise_site(from, g) {
                let closure = self.fn_sites.closure_return;
                self.fn_sites.any_loose.push((closure, g));
            }
        }
    }

    /// Does generator type `g` say that it throws?
    pub(crate) fn generator_takes_errors(&self, g: TyId) -> bool {
        self.rejection_error(g).is_some_and(|e| e != self.ty.never)
    }

    /// May the function of type `f`, a member of an object literal held as `any`, fill method `m`
    /// of an interface, both returning a generator? What the literal's throws goes to the
    /// generator type the interface's method is written with, as where the literal is stored as
    /// the interface, and the program is checked again. Not where that gave errors
    /// (`Ctx::without_any_calls`): the conversion then stops when it runs.
    pub(crate) fn seed_slot_generator(&mut self, f: TyId, m: &IfaceMethod, full: &[TyId]) {
        let TyKind::FnPtr { ret, .. } = *self.ty.kind(f) else {
            return;
        };
        let want = self.subst(m.ret, full);
        if !self.is_generator_type(ret) || !self.is_generator_type(want) {
            return;
        }
        let (allowed, throws) = (self.rejection_error(want), self.rejection_error(ret));
        if self.error_outside(allowed, throws).is_none() || self.fn_sites.seeds.any_loose_off {
            return;
        }
        if let (Some(site), Some(e)) = (self.written_promise_site(m.span, m.ret), throws) {
            if self.seed_site_with(site, e) {
                self.fn_sites.found.any_loose = true;
            }
        }
    }

    /// Is each generator of type `from` one of type `to`, which takes `any`'s errors: of the same
    /// class and values, given and taken (velt_vir `async_fn/gen_error.rs`)?
    pub(crate) fn one_generator(&mut self, from: TyId, to: TyId) -> bool {
        let (TyKind::Adt(d, xs), TyKind::Adt(e, ys)) =
            (self.ty.kind(from).clone(), self.ty.kind(to).clone())
        else {
            return false;
        };
        d == e
            && self.any_generator_casts
            && self.is_generator_class(d)
            && ys.get(1).copied() == self.any_error()
            && (xs.iter().zip(&ys).enumerate()).all(|(i, (x, y))| i == 1 || self.one_type(*x, *y))
    }

    fn is_generator_type(&self, t: TyId) -> bool {
        matches!(self.ty.kind(t), TyKind::Adt(d, _) if self.is_generator_class(*d))
    }

    /// Is `d` the async generator class, in a program that takes a generator out of an `any`?
    pub(super) fn casts_async_generators(&self, d: DefId) -> bool {
        self.any_generator_casts && self.async_generator_class() == Some(d)
    }

    /// May a value the program converts to `any` hold a generator (`Program::any_generators`)?
    /// Only a program that destructures or spreads an `any` asks.
    pub(crate) fn any_generators(&mut self) -> bool {
        if !self.method_facts.any_iterated {
            return false;
        }
        let held = crate::any_iface_sites::held_types(self);
        self.may_hold_generator(held)
    }

    /// Does an array pattern on an `any` take a generator's values through the hook: the seeds
    /// say a generator is held as `any`, a type converted to `any` so far may hold one, or the
    /// program is not checked again? Otherwise the pattern reads by index, and this check notes
    /// it ([`Self::note_any_generators`]).
    pub(crate) fn any_patterns_take(&mut self) -> bool {
        let s = &self.fn_sites;
        if s.seeds.any_generators || s.is_last() {
            return true;
        }
        let held = s.any_now.held.clone();
        let take = self.may_hold_generator(held);
        self.fn_sites.any_patterns |= !take;
        take
    }

    /// After inference: a check that read an array pattern on an `any` by index, of a program
    /// found to hold a generator as `any`, is checked again with the hook.
    pub(crate) fn note_any_generators(&mut self) {
        if !self.fn_sites.any_patterns || self.fn_sites.seeds.any_generators {
            return;
        }
        if self.any_generators() {
            self.fn_sites.found.any_generators = true;
            crate::units::at::grew(line!(), file!(), "");
            self.fn_sites.grew = true;
        }
    }

    /// May a value of one of the types `held` hold a generator: itself, its fields, elements,
    /// type arguments and union members, what its methods and accessors return, the
    /// implementations of an interface it is held as?
    fn may_hold_generator(&mut self, held: Vec<TyId>) -> bool {
        (self.generators_in_held(held, true)).is_none_or(|found| !found.is_empty())
    }

    /// May the program hold as `any` a generator of the class of `to`, a generator type, with other
    /// values, given or taken, than `to`'s? Another error type alone makes no difference
    /// (velt_vir `async_fn/gen_error.rs`).
    pub(crate) fn holds_generator_of_others(&mut self, to: TyId) -> bool {
        let TyKind::Adt(d, args) = self.ty.kind(to).clone() else {
            return true;
        };
        if self.has_type_params(to) {
            return true;
        }
        let held = crate::any_iface_sites::held_types(self);
        let Some(found) = self.generators_in_held(held, false) else {
            return true;
        };
        found.into_iter().any(|g| match self.ty.kind(g) {
            TyKind::Adt(c, a) => *c == d && (a[0] != args[0] || a[2..] != args[2..]),
            _ => true,
        })
    }

    /// The generator types a value of one of the types `held` may hold as said there, or the
    /// `first` one found; `None` where there is more than is looked at.
    fn generators_in_held(&mut self, held: Vec<TyId>, first: bool) -> Option<Vec<TyId>> {
        let mut found = vec![];
        let mut seen: FxHashSet<TyId> = FxHashSet::default();
        // Each type with how many generic classes and object types deep it was reached.
        let mut work: Vec<(TyId, u32)> = held.into_iter().map(|t| (t, 0)).collect();
        // What the type taken holds, at its depth: the parts of a class or object type with type
        // arguments one deeper.
        let (mut todo, mut deeper): (Vec<TyId>, Vec<TyId>) = (vec![], vec![]);
        while let Some((t, n)) = work.pop() {
            if !seen.insert(t) {
                continue;
            }
            if seen.len() > MAX_TYPES || n > MAX_NESTING || larger_than(self, t, MAX_TYPE_SIZE) {
                return None;
            }
            let k = self.ty.kind(t).clone();
            match &k {
                TyKind::Adt(d, _) if self.is_generator_class(*d) => {
                    found.push(t);
                    if first {
                        return Some(found);
                    }
                }
                TyKind::FnPtr { ret, .. } => todo.push(*ret),
                TyKind::Closure(d) => todo.push(self.fn_info(*d).ret),
                TyKind::Adt(d, args) if !std_class(self, *d) => match self.adt(*d) {
                    Some(a) => {
                        let mut parts: Vec<TyId> = a.fields.iter().map(|f| f.ty).collect();
                        let methods: Vec<_> = (a.methods.values())
                            .filter(|m| !m.is_static)
                            .map(|m| m.def)
                            .collect();
                        todo.extend(a.base);
                        parts.extend(methods.into_iter().map(|m| self.fn_info(m).ret));
                        for p in parts {
                            deeper.push(subst(self, p, args));
                        }
                        // Without arguments the parts are types already made: no deeper.
                        if args.is_empty() {
                            todo.append(&mut deeper);
                        }
                    }
                    None => todo.extend(self.union_members(t).unwrap_or_default()),
                },
                TyKind::Dyn(i, _) if self.dynamic(t).is_none() => {
                    let i = *i;
                    let impls = (self.impls.iter()).filter(|m| m.iface == i && self.has_impl(m));
                    todo.extend(impls.map(|m| m.ty));
                }
                _ => {}
            }
            todo.extend(crate::types::children(&k));
            work.extend(todo.drain(..).map(|c| (c, n)));
            work.extend(deeper.drain(..).map(|c| (c, n + 1)));
        }
        Some(found)
    }
}
