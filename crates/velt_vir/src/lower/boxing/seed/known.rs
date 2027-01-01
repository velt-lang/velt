//! Which names a program has ([`super::Counted::known`]).

use std::hash::{DefaultHasher, Hash, Hasher};

use rustc_hash::FxHashMap;
use velt_common::chunks::{self, Chunks};
use velt_sema::hir::{DefId, TyId};

use crate::lower::{record, Cx};

/// The names of a program, each by its hash: a program that uses a large package has hundreds of
/// thousands of types, whose texts would take tens of megabytes between two saves, and two names of
/// one hash among them are a chance of one in a hundred million.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Known {
    names: Vec<u64>,
    /// Those of `names` that are a function's (`fn f`).
    functions: Vec<u64>,
}

impl Known {
    pub(super) fn of(names: impl Iterator<Item = String>) -> Known {
        let mut all = Known::default();
        for name in names {
            let h = hash(&name);
            all.names.push(h);
            if name.starts_with("fn ") {
                all.functions.push(h);
            }
        }
        for list in [&mut all.names, &mut all.functions] {
            list.sort_unstable();
            list.dedup();
            list.shrink_to_fit();
        }
        all
    }

    /// Adds the function `name` (`fn f`).
    pub(super) fn insert_function(&mut self, name: &str) {
        for list in [&mut self.names, &mut self.functions] {
            if let Err(at) = list.binary_search(&hash(name)) {
                list.insert(at, hash(name));
            }
        }
    }

    pub(super) fn remove(&mut self, name: &str) {
        for list in [&mut self.names, &mut self.functions] {
            if let Ok(at) = list.binary_search(&hash(name)) {
                list.remove(at);
            }
        }
    }

    /// The names of `self` that none of `others` has.
    pub(super) fn without(&self, others: [&Known; 2]) -> Known {
        let left = |of: fn(&Known) -> &Vec<u64>| {
            let new = |h: &&u64| others.iter().all(|o| of(o).binary_search(h).is_err());
            of(self).iter().filter(new).copied().collect()
        };
        Known {
            names: left(|k| &k.names),
            functions: left(|k| &k.functions),
        }
    }

    pub(super) fn extend(&mut self, more: Known) {
        for (list, more) in [
            (&mut self.names, more.names),
            (&mut self.functions, more.functions),
        ] {
            list.extend(more);
            list.sort_unstable();
            list.dedup();
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// The room the lists take.
    pub(super) fn bytes(&self) -> usize {
        (self.names.capacity() + self.functions.capacity()) * size_of::<u64>()
    }

    /// Is there a function both programs have that one of `shapes`, theirs, has no record of? Its name,
    /// or `Some(None)` when neither has a record to tell it by.
    pub(super) fn function_without_shape<'a, V>(
        &self,
        next: &Known,
        shapes: [&'a FxHashMap<String, V>; 2],
    ) -> Option<Option<&'a str>> {
        let recorded = shapes.map(|s| -> FxHashMap<u64, &'a str> {
            let functions = s.keys().filter(|k| k.starts_with("fn "));
            functions.map(|k| (hash(k), k.as_str())).collect()
        });
        let both = self
            .functions
            .iter()
            .filter(|h| next.functions.binary_search(h).is_ok());
        both.filter(|h| recorded.iter().any(|r| !r.contains_key(h)))
            .map(|h| recorded.iter().find_map(|r| r.get(h).copied()))
            .min()
    }

    pub(super) fn contains(&self, name: &str) -> bool {
        self.names.binary_search(&hash(name)).is_ok()
    }

    #[cfg(test)]
    pub(crate) fn clear(&mut self) {
        *self = Known::default();
    }

    pub(super) fn write(&self, out: &mut Vec<u8>) {
        for list in [&self.names, &self.functions] {
            chunks::list(out, list.iter(), |out, n| chunks::number(out, *n));
        }
    }

    pub(super) fn read(c: &mut Chunks) -> Option<Known> {
        let [names, functions] = [c.list(Chunks::number)?, c.list(Chunks::number)?];
        (names.is_sorted() && functions.is_sorted()).then_some(Known { names, functions })
    }
}

/// The same in every process of one compiler, as a program is handed from one to the next.
fn hash(name: &str) -> u64 {
    let mut h = DefaultHasher::new();
    name.hash(&mut h);
    h.finish()
}

impl Cx<'_> {
    /// Is `d` no code's of this version: what stands there for its number alone (`hir::LeftOver`), or what a warm
    /// check leaves of a closure that is gone? A build of the same sources has none.
    pub(in crate::lower) fn is_left_over(&self, d: DefId) -> bool {
        let gone = |d: DefId| match self.hir.def(d) {
            velt_sema::hir::Def::Fn(f) => velt_sema::interface::is_gone_closure(&f.name),
            _ => false,
        };
        self.types.left.has_def(d) || gone(d)
    }

    /// Not a class of std's that no value is of, there for the tables that name it alone, nor a function of std's
    /// that no live code calls, whose body was never checked: what is said of them holds of no value and no call.
    pub(in crate::lower::boxing) fn is_used(&self, d: DefId) -> bool {
        match self.hir.def(d) {
            velt_sema::hir::Def::Adt(a) => !a.absent,
            velt_sema::hir::Def::Fn(_) => !self.hir.unchecked().contains(&d),
            _ => true,
        }
    }

    /// Every type key and definition name of the program ([`CountedSeed::known`]). Types made
    /// in an earlier pass around one of its shape placeholders are left out: no value has them. So are those
    /// left over from the version before (`hir::LeftOver`): what that one counted of them is kept by itself
    /// (`CountedSeed::representation_change`), for the day they return.
    pub(super) fn known_names(&self) -> Known {
        let (stale, o) = (self.stale_ph_types(), record::between());
        let types = (0..self.types.len())
            .filter(|&i| !stale.get(i).copied().unwrap_or(true))
            .filter(|&i| !self.types.left.has_type(TyId(i as u32)))
            .map(|i| self.type_key(TyId(i as u32)));
        let defs = (0..self.hir.all_defs(o).len())
            .map(|i| DefId(i as u32))
            .filter(|&d| !self.is_left_over(d));
        let defs = defs.filter(|&d| self.is_used(d));
        Known::of(types.chain(defs.filter_map(|d| self.plain_def_name(d))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_names_a_program_has_and_no_others() {
        let names = || ["Map<string, i64>", "", "Point", "Point[]", "Point"].map(String::from);
        let known = Known::of(names().into_iter());
        assert!(names().iter().all(|n| known.contains(n)));
        assert!(!["point", "Point[][]", " "]
            .iter()
            .any(|n| known.contains(n)));
        let mut out = vec![];
        known.write(&mut out);
        let mut c = Chunks(&out);
        assert_eq!(Known::read(&mut c), Some(known));
    }

    #[test]
    fn a_function_without_a_record_in_either_program_is_found() {
        let of = |names: &[&str]| Known::of(names.iter().map(|n| n.to_string()));
        let shapes = |names: &[&str]| -> FxHashMap<String, ()> {
            names.iter().map(|n| (n.to_string(), ())).collect()
        };
        let (mut a, b) = (of(&["adt P", "fn f"]), of(&["adt P", "fn f", "fn g"]));
        let (f, both) = (shapes(&["fn f"]), shapes(&["fn f", "fn g"]));
        assert_eq!(a.function_without_shape(&b, [&f, &f]), None);
        a.insert_function("fn g");
        assert_eq!(a, b);
        assert_eq!(
            a.function_without_shape(&b, [&f, &both]),
            Some(Some("fn g"))
        );
        assert_eq!(
            a.function_without_shape(&b, [&both, &f]),
            Some(Some("fn g"))
        );
        assert_eq!(a.function_without_shape(&b, [&f, &f]), Some(None));
        assert_eq!(a.function_without_shape(&b, [&both, &both]), None);
        a.remove("fn g");
        assert_eq!(a.function_without_shape(&b, [&f, &f]), None);
    }

    #[test]
    fn names_neither_of_two_programs_has_are_told_and_added_once() {
        let of = |names: &[&str]| Known::of(names.iter().map(|n| n.to_string()));
        let (all, next) = (of(&["adt P", "fn f", "fn g"]), of(&["fn f"]));
        let mut gone = Known::default();
        let first = all.without([&next, &gone]);
        assert_eq!(first, of(&["adt P", "fn g"]));
        gone.extend(first.clone());
        gone.extend(first);
        assert_eq!(gone, of(&["fn g", "adt P"]));
        assert!(all.without([&next, &gone]).is_empty());
        assert!(!gone.is_empty() && gone.bytes() >= 3 * size_of::<u64>());
    }
}
