//! May the program hold a generator as `any` (#4466)? An array pattern on an `any` then takes a
//! generator's values one at a time through std's `AnyTake` and closes it, as JavaScript's
//! destructuring does (`body/any_take.rs`); in a program that holds none, the pattern reads by
//! index, as it reads an array, and costs what it did before generators could be held as `any`.
//!
//! The types converted to `any` are known in full only after inference: a pattern checked before
//! the conversion that makes it a generator's is read by index, and the program is checked again
//! with the hook (`FnTypeSeeds::any_generators`), as other seeds are found.

use rustc_hash::FxHashSet;

use super::any_calls::{larger_than, std_class, subst, MAX_NESTING, MAX_TYPES, MAX_TYPE_SIZE};
use crate::ctx::Ctx;
use crate::hir::{TyId, TyKind};

impl Ctx<'_> {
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
            self.fn_sites.grew = true;
        }
    }

    /// May a value of one of the types `held` hold a generator: itself, its fields, elements,
    /// type arguments and union members, what its methods and accessors return, the
    /// implementations of an interface it is held as?
    fn may_hold_generator(&mut self, held: Vec<TyId>) -> bool {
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
                return true;
            }
            let k = self.ty.kind(t).clone();
            match &k {
                TyKind::Adt(d, _) if self.is_generator_class(*d) => return true,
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
                    todo.extend(self.impls.iter().filter(|m| m.iface == i).map(|m| m.ty));
                }
                _ => {}
            }
            todo.extend(crate::types::children(&k));
            work.extend(todo.drain(..).map(|c| (c, n)));
            work.extend(deeper.drain(..).map(|c| (c, n + 1)));
        }
        false
    }
}
