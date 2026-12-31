//! What each function says that the look for views goes by ([`super::kept`]), as numbers: what it writes to, makes
//! an `any` and converts one to, and which of its parameters it only reads.
//!
//! They are made of definitions' numbers and of names of types that a reload has too ([`super::names`]). What
//! mentions a type parameter is its function's own. None says where in the function it is.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use rustc_hash::{FxHashMap, FxHashSet};

use super::lists::Sites;
use super::names::Names;
use super::uses::Does;
use crate::any_iface_sites::Conversions;
use crate::ctx::Ctx;
use crate::hir::{Def, DefId, TyId};
use crate::visit_ref as visit;

/// What one function says, each thing once and in order.
pub(super) type Said = Box<[u64]>;

/// What every function is asked alike.
pub(super) struct Asked<'a> {
    conversions: Conversions,
    /// The types cast to that hold one an array has the fields of ([`Ctx::with_lists`]).
    lists: &'a [TyId],
    names: &'a Names,
}

impl<'a> Asked<'a> {
    pub(super) fn of(cx: &Ctx, lists: &'a [TyId], names: &'a Names) -> Asked<'a> {
        Asked {
            conversions: Conversions::of(cx),
            lists,
            names,
        }
    }

    /// What `d` says: nothing where it is no function.
    pub(super) fn said(&self, cx: &Ctx, d: DefId) -> Said {
        let Some(Some(def @ Def::Fn(f))) = cx.defs.get(d.0 as usize) else {
            return Said::default();
        };
        let mut out: Vec<u64> = vec![];
        let mut say = |types: &[TyId], what: &dyn Fn(&mut DefaultHasher)| {
            let own = types.iter().any(|t| cx.ty.mentions_param(*t));
            let mut s = DefaultHasher::new();
            own.then_some(d).hash(&mut s);
            for t in types {
                self.names.ty(cx, *t).hash(&mut s);
            }
            what(&mut s);
            out.push(s.finish());
        };
        self.conversions.each(cx, def, &mut say);
        let (mut spent, mut sites) = (FxHashSet::default(), Sites::default());
        visit::exprs(&f.body.block, &mut |e| {
            cx.list_site(e, self.lists, &mut sites);
            cx.note_does(e, &f.body.locals, &mut spent, &mut |does| match does {
                Does::Place(t) => say(&[t], &|s| 20u8.hash(s)),
                Does::Write(w) => {
                    let types: Vec<TyId> = w.at.into_iter().chain(w.value).collect();
                    let known = (w.at.is_some(), w.value.is_some());
                    say(&types, &|s| (21u8, known, &w.name, w.delete).hash(s))
                }
                Does::Fill(w) => say(w.at.as_slice(), &|s| {
                    (22u8, w.at.is_some(), &w.name).hash(s)
                }),
            });
        });
        for (kept, all) in [(true, sites.kept()), (false, sites.all())] {
            for t in all {
                say(&[*t], &|s| (23u8, kept).hash(s));
            }
        }
        // What its callers convert for a parameter is only read where the parameter is.
        for (i, p) in f.params.iter().enumerate() {
            if cx.list_site_type(p.ty, self.lists).is_some() && cx.reads_local(f, p.local) {
                say(&[], &|s| (24u8, d, i).hash(s));
            }
        }
        out.sort_unstable();
        out.dedup();
        out.into()
    }
}

/// What the functions of a program say, and how many say each thing.
#[derive(Default)]
pub(super) struct All {
    said: FxHashMap<DefId, Said>,
    counted: FxHashMap<u64, u32>,
}

impl All {
    pub(super) fn add(&mut self, d: DefId, said: Said) {
        for fact in &said {
            *self.counted.entry(*fact).or_default() += 1;
        }
        if !said.is_empty() {
            self.said.insert(d, said);
        }
    }

    /// Does the program say something for the first time, or no longer, where `now` is what these functions
    /// say?
    pub(super) fn news(&self, now: &[(DefId, Said)]) -> bool {
        let mut more: FxHashMap<u64, i64> = FxHashMap::default();
        for (d, is) in now {
            let was = self.said.get(d).map_or(&[][..], |s| s);
            was.iter().for_each(|f| *more.entry(*f).or_default() -= 1);
            is.iter().for_each(|f| *more.entry(*f).or_default() += 1);
        }
        more.iter().any(|(fact, more)| {
            let was = self.counted.get(fact).map_or(0, |n| i64::from(*n));
            (was == 0) != (was + more == 0)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{All, DefId};

    #[test]
    fn only_the_first_to_say_a_thing_and_the_last_are_news() {
        let mut all = All::default();
        let (a, b) = (DefId(1), DefId(2));
        all.add(a, [1, 2].into());
        all.add(b, [2, 3].into());
        let says = |d, facts: &[u64]| vec![(d, facts.into())];
        // The other says it as well.
        assert!(!all.news(&says(a, &[1])));
        assert!(!all.news(&says(a, &[1, 2, 3])));
        assert!(all.news(&says(a, &[2])));
        assert!(all.news(&says(a, &[1, 2, 4])));
        // Both together: it goes from one to the other, or from both.
        assert!(!all.news(&[(a, [2].into()), (b, [1, 2, 3].into())]));
        assert!(all.news(&[(a, [1].into()), (b, [3].into())]));
        // One that said nothing.
        assert!(!all.news(&says(DefId(3), &[3])));
        assert!(all.news(&says(DefId(3), &[5])));
    }
}
