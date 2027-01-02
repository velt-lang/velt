//! In what order the types whose objects an object with extra keys may be made of (`hir::Program::extra_sources`)
//! are gone through, which says what number each has in a pointer to one (extra_tags.rs).
//!
//! In a build that is the order of their numbers. For `velt dev` it is the running version's, and what is new comes
//! after it, by name: a live object's pointer holds its source's number, and a type more may have any place among
//! the others in a program that is checked from nothing. A version that gives one of the numbers to another type
//! can't take the program over (`CountedSeed::representation_change`).

use std::rc::Rc;

use rustc_hash::FxHashMap;
use velt_sema::hir::{self, TyId};

use super::boxing::CountedSeed;
use super::kept::About;
use super::record::{between, Overview};
use super::Cx;

/// A conversion's sources ([`Cx::extra_sources`]), each with whether its objects can have a key more.
type Sources = Vec<(TyId, bool)>;

/// What a lowering knows of the order.
#[derive(Default)]
pub(in crate::lower) struct ExtraOrder {
    /// The running version's sources, and those of them that have a number, by name.
    sources_were: Vec<String>,
    tags_were: Vec<String>,
    /// Canonical, each once, with their names (none in a build).
    sources: Option<Rc<[(TyId, String)]>>,
    /// The answers given, in a program that is kept.
    tags: Option<Vec<(i128, TyId)>>,
    answers: FxHashMap<(TyId, Vec<String>), Sources>,
}

impl ExtraOrder {
    /// Goes on from the version that `seed` is of.
    pub(in crate::lower) fn after(&mut self, seed: &CountedSeed) {
        self.sources_were.clone_from(&seed.sources);
        self.tags_were.clone_from(&seed.tagged);
    }
}

/// `all` with those named in `first` before the others, in that order.
fn led_by(mut all: Vec<(TyId, String)>, first: &[String]) -> Vec<(TyId, String)> {
    let mut out = vec![];
    for name in first {
        // (Several types may have one name: they stay as they are to each other.)
        if let Some(i) = all.iter().position(|(_, n)| n == name) {
            out.push(all.remove(i));
        }
    }
    out.extend(all);
    out
}

impl Cx<'_> {
    /// The source types in order.
    pub(in crate::lower) fn ordered_sources(&mut self, o: Overview<'_>) -> Rc<[(TyId, String)]> {
        if let Some(known) = &self.extra_order.sources {
            return known.clone();
        }
        let mut all: Vec<(TyId, String)> = vec![];
        for &s in self.hir.extra_sources().all(o) {
            let s = self.canon(s);
            if all.iter().all(|(t, _)| *t != s) {
                let name = if self.jit {
                    self.type_key(s)
                } else {
                    String::new()
                };
                all.push((s, name));
            }
        }
        if self.jit {
            all.sort_by(|a, b| a.1.cmp(&b.1));
            all = led_by(all, &self.extra_order.sources_were);
        }
        let all: Rc<[(TyId, String)]> = all.into();
        self.extra_order.sources = Some(all.clone());
        all
    }

    /// The source types in the order in which they are given numbers.
    pub(in crate::lower) fn sources_to_tag(&mut self, o: Overview<'_>) -> Vec<TyId> {
        let all = self.ordered_sources(o).to_vec();
        let all = led_by(all, &self.extra_order.tags_were);
        all.into_iter().map(|(t, _)| t).collect()
    }

    /// Keeps an answer given, and who asked, for a reload.
    pub(in crate::lower) fn keep_tags(&mut self, tags: &[(i128, TyId)]) {
        if self.glue_slots.keep_all {
            self.note_reader(About::Tags);
            self.extra_order.tags.get_or_insert_with(|| tags.to_vec());
        }
    }

    /// The same of the sources told to a conversion to `ty`, whose fields are `names`.
    pub(in crate::lower) fn keep_sources(&mut self, ty: TyId, names: &[String], told: &Sources) {
        if self.glue_slots.keep_all {
            self.note_reader(About::Sources(ty));
            let key = (ty, names.to_vec());
            self.extra_order
                .answers
                .entry(key)
                .or_insert_with(|| told.clone());
        }
    }

    /// For the next version's [`CountedSeed`]: the sources in order, and those that have a number.
    pub(in crate::lower) fn extra_names(&mut self) -> [Vec<String>; 2] {
        if !self.jit || self.hir.extra_keys().is_empty() {
            return Default::default();
        }
        let all = self.ordered_sources(between());
        let tags = self.find_extra_tags(between());
        let name = |t: TyId| {
            all.iter()
                .find(|(s, _)| *s == t)
                .map(|(_, name)| name.clone())
        };
        let tagged = tags.iter().filter_map(|(_, t)| name(*t)).collect();
        [all.iter().map(|(_, name)| name.clone()).collect(), tagged]
    }

    /// Whose answers are others in the program lowered now, after `old`: the running program's objects must keep
    /// what they say.
    pub(in crate::lower) fn other_extras(
        &mut self,
        old: &hir::Program,
    ) -> Result<Vec<About>, String> {
        let now = self.hir.program(between());
        let first = old.extra_keys.is_empty() != now.extra_keys.is_empty()
            || old.source_members.is_empty() != now.source_members.is_empty();
        if first {
            return Err("the edit changes whether objects keep keys that their type lacks".into());
        }
        if old.extra_keys == now.extra_keys && old.extra_sources == now.extra_sources {
            return Ok(vec![]);
        }
        let [sources, tagged] = self.extra_order_names();
        (self.extra_order.sources_were, self.extra_order.tags_were) = (sources, tagged);
        self.extra_order.sources = None;
        let mut changed = vec![];
        if let Some(was) = self.extra_order.tags.take() {
            let now = self.find_extra_tags(between());
            if !now.starts_with(&was) {
                return Err("the edit changes the numbers of the types objects are made of".into());
            }
            if now != was {
                changed.push(About::Tags);
            }
            self.extra_order.tags = Some(now);
        }
        let mut asked: Vec<_> = std::mem::take(&mut self.extra_order.answers)
            .into_iter()
            .collect();
        asked.sort_by(|(a, _), (b, _)| (a.0 .0, &a.1).cmp(&(b.0 .0, &b.1)));
        for ((ty, names), was) in asked {
            let now = self.find_extra_sources(ty, &names, between());
            if now != was {
                changed.push(About::Sources(ty));
            }
            self.extra_order.answers.insert((ty, names), now);
        }
        Ok(changed)
    }

    /// The names as they were told until now.
    fn extra_order_names(&self) -> [Vec<String>; 2] {
        let order = &self.extra_order;
        let Some(all) = &order.sources else {
            return [order.sources_were.clone(), order.tags_were.clone()];
        };
        let name = |t: TyId| {
            all.iter()
                .find(|(s, _)| *s == t)
                .map(|(_, name)| name.clone())
        };
        let tagged = match &order.tags {
            Some(tags) => tags.iter().filter_map(|(_, t)| name(*t)).collect(),
            None => order.tags_were.clone(),
        };
        [all.iter().map(|(_, name)| name.clone()).collect(), tagged]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_there_comes_first_and_keeps_its_order() {
        let of = |names: &[&str]| -> Vec<(TyId, String)> {
            let named = (0u32..).zip(names);
            named.map(|(i, n)| (TyId(i), n.to_string())).collect()
        };
        let first = ["c", "gone", "a"].map(String::from);
        let order = led_by(of(&["a", "b", "b", "c"]), &first);
        let numbers: Vec<u32> = order.iter().map(|(t, _)| t.0).collect();
        assert_eq!(numbers, [3, 0, 1, 2]);
    }
}
