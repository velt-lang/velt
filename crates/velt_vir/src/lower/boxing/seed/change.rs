//! What makes the values of a running program unfit for its next version.

use std::sync::Arc;

use rustc_hash::FxHashSet;
use velt_sema::hir::Def;

use super::{record, CountedSeed, Cx, DEF_SETS, FLAGS, TYPE_SETS, UNSEEDED_SETS};

impl CountedSeed {
    /// Storage kept for earlier names, charged once against the old code
    /// limit. Count table capacities, entries and their buffers. Allocator
    /// bookkeeping and unoccupied slots in tree nodes are not included.
    pub fn retired_bytes(&self) -> usize {
        fn table<K, V>(map: &rustc_hash::FxHashMap<K, V>) -> usize {
            map.capacity() * size_of::<(K, V)>()
        }
        let sets = [
            &self.types,
            &self.defs,
            &self.unseeded_types,
            &self.unseeded_defs,
        ];
        let mut bytes = self.known.capacity() * size_of::<String>()
            + self.known.iter().map(String::capacity).sum::<usize>();
        for set in sets.into_iter().flatten().chain([&self.keeping]) {
            bytes +=
                set.len() * size_of::<String>() + set.iter().map(String::capacity).sum::<usize>();
        }
        bytes += table(&self.shapes.0) + table(&self.shapes.1);
        for (key, shapes) in &self.shapes.0 {
            bytes += key.capacity() + shapes.capacity() * size_of::<Vec<(String, String)>>();
            for shape in shapes {
                bytes += shape.capacity() * size_of::<(String, String)>();
                for (field, ty) in shape {
                    bytes += field.capacity() + ty.capacity();
                }
            }
        }
        for (key, modes) in &self.shapes.1 {
            bytes += key.len() + modes.len();
        }
        bytes
    }

    /// Cover functions first demanded on this save too. A body-only edit
    /// normally keeps every mode, so leave the shared seed alone then.
    pub(in crate::lower) fn refresh_passing(&mut self, cx: &Cx<'_>, built: &[usize]) {
        let built = built.iter().copied().collect();
        cx.passing_shapes(Some(&built), |key, shape| {
            if self.shapes.1.get(key) != Some(&shape) {
                self.shapes.1.insert(key.into(), shape);
            }
        });
    }

    /// A caller may still be waiting from before a name went away. Record
    /// only names of running versions, once each, including their membership
    /// in the sets checked for a normal save. No bodies or old seeds survive.
    pub fn retired_change(&self, next: &Self, retired: &mut Self) -> Option<String> {
        if Arc::ptr_eq(&self.0, &next.0) {
            return None;
        }
        let gone: FxHashSet<_> = self
            .known
            .difference(&next.known)
            .filter(|k| !retired.known.contains(*k))
            .cloned()
            .collect();
        if !gone.is_empty() {
            let keep = |out: &mut Vec<std::collections::BTreeSet<String>>,
                        sets: &[std::collections::BTreeSet<String>]| {
                out.resize_with(sets.len(), Default::default);
                for (to, from) in out.iter_mut().zip(sets) {
                    to.extend(from.iter().filter(|k| gone.contains(*k)).cloned());
                }
            };
            keep(&mut retired.types, &self.types);
            keep(&mut retired.defs, &self.defs);
            keep(&mut retired.unseeded_types, &self.unseeded_types);
            keep(&mut retired.unseeded_defs, &self.unseeded_defs);
            retired
                .keeping
                .extend(self.keeping.iter().filter(|k| gone.contains(*k)).cloned());
            retired.known.extend(gone);
        }
        for (key, shape) in &self.shapes.0 {
            if !next.shapes.0.contains_key(key) {
                retired
                    .shapes
                    .0
                    .entry(key.clone())
                    .or_insert_with(|| shape.clone());
            }
        }
        for (symbol, modes) in &self.shapes.1 {
            if !next.shapes.1.contains_key(symbol) {
                retired
                    .shapes
                    .1
                    .entry(symbol.clone())
                    .or_insert_with(|| modes.clone());
            }
        }
        if retired.known.is_empty() && retired.shapes.0.is_empty() && retired.shapes.1.is_empty() {
            return None;
        }
        // A function with no captures has no separate captures entry.
        // When the function itself returns, losing or gaining that entry
        // matters just as much as changing a captured field's type.
        let changed = retired
            .known
            .intersection(&next.known)
            .filter_map(|k| k.strip_prefix("fn "))
            .filter(|name| {
                let key = format!("captures {name}");
                retired.shapes.0.contains_key(&key) != next.shapes.0.contains_key(&key)
            })
            .min();
        if let Some(name) = changed {
            return Some(format!("the captures of {name} changed"));
        }
        retired.named_change(next)
    }

    /// Only closures in the edited files can change their interface in a splice.
    /// Keep a record for new ones too, for the save after this one.
    pub(in crate::lower) fn refresh_closures(&mut self, cx: &Cx<'_>, names: &FxHashSet<String>) {
        let mut changed = super::Shapes::default();
        for def in cx.hir.all_defs(record::between()).iter() {
            if matches!(def, Def::Fn(f) if names.contains(&f.name)) {
                for (key, shape) in cx.shapes_of(def) {
                    changed.0.entry(key).or_default().push(shape);
                }
            }
        }
        for name in names {
            let function = format!("fn {name}");
            for key in [function, format!("captures {name}")] {
                let new = changed.0.remove(&key);
                if self.shapes.0.get(&key) == new.as_ref() {
                    continue;
                }
                if let Some(shapes) = new {
                    if key.starts_with("fn ") {
                        self.known.insert(key.clone());
                    }
                    self.shapes.0.insert(key, shapes);
                } else {
                    self.known.remove(&key);
                    self.shapes.0.remove(&key);
                }
            }
        }
    }

    /// In what the values of a program lowered as `self` are not those of the running one, lowered as `running`
    /// from the same sources. All that [`CountedSeed::representation_change`] looks at must be the same, by name.
    /// But `running` may say more: a save made from the version before keeps what that one counted, and adds what
    /// it lowers ([`CountedSeed::refresh_passing`]).
    /// - Of a type or a function `self` doesn't have: no code of the program has a value of it.
    /// - Of how more functions take their arguments: nothing in the running program calls those.
    ///
    /// (`self` was lowered from what `running` counts, so it counts all of that it has a name for.)
    pub fn unlike(&self, running: &CountedSeed) -> Option<String> {
        let has = |name: &String| self.known.contains(name);
        let type_sets = TYPE_SETS
            .iter()
            .map(|what| what.unwrap_or("borrowed inside a counted object"));
        let sets = (self.types.iter().zip(&running.types))
            .zip(type_sets.chain(std::iter::repeat("made or read another way")))
            .chain((self.defs.iter().zip(&running.defs)).zip(DEF_SETS))
            .chain((self.unseeded_types.iter().zip(&running.unseeded_types)).zip(UNSEEDED_SETS))
            .chain((self.unseeded_defs.iter().zip(&running.unseeded_defs)).zip(UNSEEDED_SETS))
            .chain([(
                (&self.keeping, &running.keeping),
                "given properties it doesn't declare",
            )]);
        for ((sources, runs), what) in sets {
            if let Some(name) = sources.difference(runs).next() {
                return Some(format!(
                    "{} is {what} in its sources alone",
                    shown_name(name)
                ));
            }
            if let Some(name) = runs.difference(sources).find(|n| has(n)) {
                return Some(format!(
                    "{} is {what} in the program alone",
                    shown_name(name)
                ));
            }
        }
        for (sources, runs, what) in [
            (&self.any_call_keys, &running.any_call_keys, "called"),
            (&self.any_write_keys, &running.any_write_keys, "written"),
        ] {
            if let Some(name) = sources.symmetric_difference(runs).next() {
                return Some(format!("`{name}` is {what} through an `any` in one alone"));
            }
        }
        if let Some(what) = self.choice_change(running) {
            return Some(what);
        }
        let shapes = &running.shapes.0;
        if let Some(name) = (self.shapes.0.iter()).find(|(n, of)| shapes.get(*n) != Some(of)) {
            return Some(format!("{} is made otherwise", shown_name(name.0)));
        }
        let of_its_own = |name: &String| match name.strip_prefix("captures ") {
            Some(function) => has(&format!("fn {function}")),
            None => has(name),
        };
        if let Some(name) = shapes
            .keys()
            .find(|n| !self.shapes.0.contains_key(*n) && of_its_own(n))
        {
            return Some(format!("{} is in the program alone", shown_name(name)));
        }
        let mut passing = self.shapes.1.iter();
        passing
            .find(|(f, how)| running.shapes.1.get(*f) != Some(how))
            .map(|(f, _)| format!("{f} takes its arguments otherwise"))
    }

    /// Why values the program lowered as `self` made would not fit code lowered as `next`, the
    /// next version (`velt dev` restarts then instead of swapping, #2653): a type or class both
    /// versions have that one counts and the other does not (the old code frees or reads an
    /// object by a count that is not there), or a program-wide choice such as whether closures
    /// carry an identity (`fn_identity`, which decides whether a closure has an environment to
    /// drop), or a type whose values one version made and the other reads: a class with a field of
    /// another type, a function with another signature (shapes.rs). `None` when every value of the running program is represented the same in `next`.
    pub fn representation_change(&self, next: &CountedSeed) -> Option<String> {
        if Arc::ptr_eq(&self.0, &next.0) {
            return None;
        }
        // A name says most: only then a choice of the whole program.
        (self.membership_change(next))
            .or_else(|| self.choice_change(next))
            .or_else(|| self.shape_change(next))
    }

    fn choice_change(&self, next: &Self) -> Option<String> {
        if self.unseeded_flags != next.unseeded_flags {
            return Some("whether `object` values can be held weakly changed".to_string());
        }
        if self.any_walked != next.any_walked {
            return Some("the `any` tables' trace slot changed".to_string());
        }
        (self.flags.iter().zip(&next.flags).zip(FLAGS))
            .find(|((a, b), _)| a != b)
            .map(|(_, what)| format!("{what} changed"))
    }

    fn named_change(&self, next: &Self) -> Option<String> {
        self.membership_change(next)
            .or_else(|| self.shape_change(next))
    }

    /// A type or class both have that one has in a set and the other hasn't.
    fn membership_change(&self, next: &Self) -> Option<String> {
        let both = |name: &&String| self.known.contains(*name) && next.known.contains(*name);
        let sets = (self.types.iter().zip(&next.types).zip(TYPE_SETS))
            .filter_map(|((a, b), what)| Some((a, b, what?)))
            .chain((self.defs.iter().zip(&next.defs).zip(DEF_SETS)).map(|((a, b), w)| (a, b, w)))
            .chain(
                (self
                    .unseeded_types
                    .iter()
                    .zip(&next.unseeded_types)
                    .zip(UNSEEDED_SETS))
                .map(|((a, b), w)| (a, b, w)),
            )
            .chain(
                (self
                    .unseeded_defs
                    .iter()
                    .zip(&next.unseeded_defs)
                    .zip(UNSEEDED_SETS))
                .map(|((a, b), w)| (a, b, w)),
            )
            .chain([(
                &self.keeping,
                &next.keeping,
                "given properties it doesn't declare",
            )]);
        for (before, after, what) in sets {
            let mut changed: Vec<&String> =
                before.symmetric_difference(after).filter(both).collect();
            changed.sort();
            if let Some(name) = changed.first() {
                let shown = shown_name(name);
                return Some(match after.contains(*name) {
                    true => format!("{shown} is now {what}"),
                    false => format!("{shown} is no longer {what}"),
                });
            }
        }
        None
    }

    fn shape_change(&self, next: &Self) -> Option<String> {
        self.shapes.change(&next.shapes).or_else(|| {
            // Every function both versions know should have both records.
            // If either list is incomplete, refuse the swap.
            self.known
                .intersection(&next.known)
                .filter(|k| k.starts_with("fn "))
                .filter(|k| !self.shapes.0.contains_key(*k) || !next.shapes.0.contains_key(*k))
                .min()
                .map(|k| format!("the signature of {} is unknown", &k[3..]))
        })
    }
}

/// A seed name as a restart reason shows it: `class Node` for `adt Node`.
fn shown_name(name: &str) -> String {
    match name.split_once(' ') {
        Some(("adt", n)) => format!("class {n}"),
        Some(("iface", n)) => format!("interface {n}"),
        _ => name.to_string(),
    }
}

#[test]
fn each_retired_name_is_charged_once() {
    let mut retired = CountedSeed::default();
    let next = CountedSeed::default();
    let mut before = retired.retired_bytes();
    for key in ["fn a", "fn b"] {
        let mut running = CountedSeed::default();
        running.known.insert(key.into());
        running
            .shapes
            .0
            .insert(key.into(), vec![vec![("x".into(), "number".into())]]);
        assert_eq!(running.retired_change(&next, &mut retired), None);
        assert!(retired.retired_bytes() > before);
        before = retired.retired_bytes();
        assert_eq!(running.retired_change(&next, &mut retired), None);
        assert_eq!(retired.retired_bytes(), before);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the running version alone says of what the sources no longer have is no difference: a function's way
    /// to take its arguments, a type and a shape. The same of what they have is.
    #[test]
    fn what_is_gone_alone_is_no_difference() {
        let seed = |passing: &[(&str, &str)], known: &[&str]| {
            let mut seed = CountedSeed::default();
            let passing = passing.iter().map(|(f, how)| ((*f).into(), (*how).into()));
            seed.shapes.1 = passing.collect();
            seed.known = known.iter().map(|k| k.to_string()).collect();
            seed.types = vec![Default::default(); 2];
            seed
        };
        let sources = seed(&[("f", "ob")], &["T", "fn g"]);
        let same = |running: &CountedSeed| assert_eq!(sources.unlike(running), None);
        let other = |running: &CountedSeed, said: &str| {
            let why = sources.unlike(running).expect("another program");
            assert!(why.contains(said), "{why}");
        };
        same(&seed(&[("f", "ob")], &[]));
        same(&seed(&[("f", "ob"), ("gone", "o")], &[]));
        other(
            &seed(&[("f", "bb"), ("gone", "o")], &[]),
            "f takes its arguments",
        );
        other(&seed(&[("gone", "o")], &[]), "f takes its arguments");
        for set in 0..2 {
            let mut running = sources.clone();
            running.types[set].insert("Gone".into());
            same(&running);
            running.types[set].insert("T".into());
            other(&running, "T is");
            let why = running
                .unlike(&sources)
                .expect("counted in the sources alone");
            assert!(why.contains("in its sources alone"), "{why}");
        }
        let mut running = sources.clone();
        (running.shapes.0).insert("captures gone".into(), vec![vec![]]);
        same(&running);
        (running.shapes.0).insert("captures g".into(), vec![vec![]]);
        other(&running, "captures g");
        assert!(running.unlike(&sources).is_some());
        let mut running = sources.clone();
        running.any_walked = true;
        other(&running, "trace slot");
        let mut running = sources.clone();
        running.any_call_keys.insert("run".into());
        other(&running, "`run` is called");
    }
}
