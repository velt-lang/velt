//! What makes the values of a running program unfit for its next version.

use std::collections::BTreeSet;
use std::sync::Arc;

use rustc_hash::FxHashSet;
use velt_sema::hir::Def;

use super::{record, Counted, CountedSeed, Cx, DEF_SETS, FLAGS, TYPE_SETS, UNSEEDED_SETS};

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
        let mut bytes = self.known.bytes();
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

    /// Counts also what `now` does, the seed of the same program once a save counted types more. What this has of
    /// versions before stays.
    pub(in crate::lower) fn count_as(&mut self, now: CountedSeed) {
        fn join(was: &mut Vec<BTreeSet<String>>, now: &[BTreeSet<String>]) {
            was.resize_with(was.len().max(now.len()), BTreeSet::new);
            for (was, now) in was.iter_mut().zip(now) {
                was.extend(now.iter().cloned());
            }
        }
        join(&mut self.types, &now.types);
        join(&mut self.defs, &now.defs);
        join(&mut self.unseeded_types, &now.unseeded_types);
        join(&mut self.unseeded_defs, &now.unseeded_defs);
        let Counted {
            made,
            proxies,
            keeping,
            known,
            ..
        } = &*now;
        self.made.clone_from(made);
        self.proxies.clone_from(proxies);
        self.keeping.extend(keeping.iter().cloned());
        self.known.extend(known.clone());
    }

    /// Takes in the types and variables that `cx`'s program declares, after an edit that added some. Those that are
    /// gone stay: the program that runs had them.
    pub(in crate::lower) fn refresh_declared(&mut self, cx: &Cx<'_>) {
        let mut now = super::Shapes::default();
        for (def, i) in cx.hir.all_defs(record::between()).iter().zip(0..) {
            let d = velt_sema::hir::DefId(i);
            if !matches!(def, Def::Fn(_)) && !cx.is_left_over(d) && cx.is_used(d) {
                for (key, shape) in cx.shapes_of(def) {
                    now.0.entry(key).or_default().push(shape);
                }
            }
        }
        for (key, shapes) in now.0 {
            if self.shapes.0.get(&key) != Some(&shapes) {
                self.shapes.0.insert(key, shapes);
            }
        }
    }

    /// A caller may still be waiting from before a name went away. Record
    /// only names of running versions, once each, including their membership
    /// in the sets checked for a normal save. No bodies or old seeds survive.
    pub fn retired_change(&self, next: &Self, retired: &mut Self) -> Option<String> {
        if Arc::ptr_eq(&self.0, &next.0) {
            return None;
        }
        let gone = self.known.without([&next.known, &retired.known]);
        if !gone.is_empty() {
            let keep = |out: &mut Vec<std::collections::BTreeSet<String>>,
                        sets: &[std::collections::BTreeSet<String>]| {
                out.resize_with(sets.len(), Default::default);
                for (to, from) in out.iter_mut().zip(sets) {
                    to.extend(from.iter().filter(|k| gone.contains(k)).cloned());
                }
            };
            keep(&mut retired.types, &self.types);
            keep(&mut retired.defs, &self.defs);
            keep(&mut retired.unseeded_types, &self.unseeded_types);
            keep(&mut retired.unseeded_defs, &self.unseeded_defs);
            retired
                .keeping
                .extend(self.keeping.iter().filter(|k| gone.contains(k)).cloned());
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
        let both = [&retired.shapes.0, &next.shapes.0];
        let changed = (both.into_iter().flat_map(|s| s.keys()))
            .filter(|k| both.iter().any(|s| !s.contains_key(*k)))
            .filter_map(|k| k.strip_prefix("captures "))
            .filter(|name| {
                let function = format!("fn {name}");
                retired.known.contains(&function) && next.known.contains(&function)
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
                        self.known.insert_function(&key);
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
        if let Some(what) = running.tag_change(self) {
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

    /// What a running program, lowered as `self`, counts beyond a build of its sources, lowered as `sources`, if
    /// it does. A type taken out of the sources stays counted while the program runs, and all of the running code
    /// counts it. `Err`: where the two differ otherwise. The sources count something the running program
    /// doesn't, whose memory may then be freed too early or never; or both know a type, a function or a choice
    /// of the whole program, and lay it out, call it or make it in two ways.
    pub fn beyond(&self, sources: &CountedSeed) -> Result<Option<String>, String> {
        let mut more = None;
        let more_of = |name: &String, what: &str| format!("{} is {what}", shown_name(name));
        let counted = (self.types.iter().zip(&sources.types))
            .zip(TYPE_SETS.into_iter().chain(std::iter::repeat(None)))
            .chain((self.defs.iter().zip(&sources.defs)).zip(DEF_SETS.map(Some)))
            .chain([(
                (&self.keeping, &sources.keeping),
                Some("given properties it doesn't declare"),
            )]);
        for ((runs, sources), what) in counted {
            let what = what.unwrap_or("made or read in a way of its own");
            if let Some(name) = sources.difference(runs).next() {
                return Err(format!("{} in its sources alone", more_of(name, what)));
            }
            let first = runs.difference(sources).next();
            more = more.or_else(|| first.map(|name| more_of(name, what)));
        }
        // No version takes these over from the one before: of what both know they are the same.
        let sets = (self.unseeded_types.iter().zip(&sources.unseeded_types))
            .zip(UNSEEDED_SETS)
            .chain((self.unseeded_defs.iter().zip(&sources.unseeded_defs)).zip(UNSEEDED_SETS));
        for ((runs, of_sources), what) in sets {
            let both = |name: &&String| self.known.contains(name) && sources.known.contains(name);
            if let Some(name) = runs.symmetric_difference(of_sources).find(both) {
                return Err(format!("{} in one alone", more_of(name, what)));
            }
            if let Some(name) = of_sources.difference(runs).next() {
                return Err(format!("{} in its sources alone", more_of(name, what)));
            }
            let first = runs.difference(of_sources).next();
            more = more.or_else(|| first.map(|name| more_of(name, what)));
        }
        // Code that takes a member to be called or written through an `any` where none is does more than it must.
        for (runs, of_sources, what) in [
            (&self.any_call_keys, &sources.any_call_keys, "called"),
            (&self.any_write_keys, &sources.any_write_keys, "written"),
        ] {
            let said = |name: &String| format!("`{name}` is {what} through an `any`");
            if let Some(name) = of_sources.difference(runs).next() {
                return Err(format!("{} in its sources alone", said(name)));
            }
            more = more.or_else(|| runs.difference(of_sources).next().map(said));
        }
        // A word more in every `any` table, that nobody asks for once the sources hold no such value.
        let wider = |runs: bool, of_sources: bool| runs && !of_sources;
        let weak = |seed: &Self| seed.unseeded_flags.contains(&true);
        if let Some(what) = self.table_change(sources) {
            if wider(sources.any_walked, self.any_walked) || wider(weak(sources), weak(self)) {
                return Err(what);
            }
            more = more.or(Some(what));
        }
        if let Some(what) = self
            .flag_change(sources)
            .or_else(|| sources.tag_change(self))
        {
            return Err(what);
        }
        for (name, shape) in &sources.shapes.0 {
            if self.shapes.0.get(name) != Some(shape) {
                return Err(format!("{} is made otherwise", shown_name(name)));
            }
        }
        // One the sources alone have is called by nothing that runs: a function may have an instance of its own
        // for a type that is counted (`f_Z1`).
        for (function, passing) in &sources.shapes.1 {
            let shown = || crate::mangle::demangle(function);
            match self.shapes.1.get(function) {
                Some(runs) if runs == passing => {}
                Some(_) => return Err(format!("{} takes its arguments otherwise", shown())),
                None => more = more.or_else(|| Some(format!("{} is not there", shown()))),
            }
        }
        let first = (self.shapes.0.keys()).find(|name| !sources.shapes.0.contains_key(*name));
        more = more.or_else(|| first.map(|name| format!("{} is there", shown_name(name))));
        let first = (self.shapes.1.keys()).find(|name| !sources.shapes.1.contains_key(*name));
        let there = |name: &str| format!("{} is there", crate::mangle::demangle(name));
        Ok(more.or_else(|| first.map(|name| there(name))))
    }

    /// Does it know every name that `other` does? What it doesn't know, [`Self::representation_change`] says
    /// nothing of.
    pub fn knows_all_of(&self, other: &CountedSeed) -> bool {
        other.known.without([&self.known, &self.known]).is_empty()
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
            .or_else(|| self.tag_change(next))
            .or_else(|| self.workers_change(next))
    }

    /// One reason of each kind [`CountedSeed::representation_change`] looks for, where that says the first.
    pub fn representation_changes(&self, next: &CountedSeed) -> Vec<String> {
        let kinds = [
            Self::membership_change,
            Self::choice_change,
            Self::shape_change,
            Self::tag_change,
        ];
        kinds.iter().filter_map(|of| of(self, next)).collect()
    }

    /// A type whose objects live objects point to by its number has another one, or none.
    fn tag_change(&self, next: &Self) -> Option<String> {
        let moved = |(i, name): &(usize, &String)| next.tagged.get(*i) != Some(name);
        let (_, name) = self.tagged.iter().enumerate().find(moved)?;
        Some(format!(
            "what an object made of {} points to changed",
            shown_name(name)
        ))
    }

    fn choice_change(&self, next: &Self) -> Option<String> {
        (self.table_change(next)).or_else(|| self.flag_change(next))
    }

    /// A choice of the whole program that gives the tables of `any` values another word.
    fn table_change(&self, next: &Self) -> Option<String> {
        if self.unseeded_flags != next.unseeded_flags {
            return Some("whether `object` values can be held weakly changed".to_string());
        }
        if self.any_walked != next.any_walked {
            return Some("the `any` tables' trace slot changed".to_string());
        }
        None
    }

    fn flag_change(&self, next: &Self) -> Option<String> {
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
        let both = |name: &&String| self.known.contains(name) && next.known.contains(name);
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
            let shapes = [&self.shapes.0, &next.shapes.0];
            let name = self.known.function_without_shape(&next.known, shapes)?;
            let shown = name.map_or("a function", |k| &k[3..]);
            Some(format!("the signature of {shown} is unknown"))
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

/// What a running program may say more than its sources, and what it may not.
#[test]
fn a_running_program_may_count_more_and_nothing_less_or_otherwise() {
    let of = |change: &dyn Fn(&mut super::Counted)| {
        let mut seed = CountedSeed::default();
        change(&mut seed);
        seed
    };
    let counts = |name: &'static str| {
        of(&move |s| {
            s.types.resize_with(TYPE_SETS.len(), Default::default);
            s.types[0].insert(name.into());
            s.known = super::known::Known::of(std::iter::once(name.to_string()));
        })
    };
    let made = |field: &'static str, passing: &'static str| {
        of(&move |s| {
            let shape = vec![vec![(field.to_string(), "number".to_string())]];
            s.shapes.0.insert("adt C".into(), shape);
            s.shapes.1.insert("f".into(), passing.into());
        })
    };
    let none = counts("x[]");
    assert_eq!(none.beyond(&none), Ok(None));
    let mut two = none.clone();
    two.types[0].insert("y[]".into());
    let more = two.beyond(&none).expect("more of it").expect("named");
    assert!(more.contains("y[]"), "{more}");
    let less = none.beyond(&two).unwrap_err();
    assert!(less.contains("y[]"), "{less}");
    assert_eq!(made("a", "own").beyond(&made("a", "own")), Ok(None));
    assert!(made("a", "own").beyond(&made("b", "own")).is_err());
    assert!(made("a", "own").beyond(&made("a", "borrow")).is_err());
    let writes = of(&|s| _ = s.any_write_keys.insert("x".into()));
    assert!(matches!(
        writes.beyond(&CountedSeed::default()),
        Ok(Some(_))
    ));
    assert!(CountedSeed::default().beyond(&writes).is_err());
    let walked = of(&|s| s.any_walked = true);
    let weak = of(&|s| s.unseeded_flags = vec![true]);
    let neither = of(&|s| s.unseeded_flags = vec![false]);
    let both = of(&|s| (s.any_walked, s.unseeded_flags) = (true, vec![true]));
    for one in [&walked, &weak] {
        assert!(matches!(one.beyond(&neither), Ok(Some(_))));
        assert!(matches!(both.beyond(one), Ok(Some(_))));
        assert!(neither.beyond(one).is_err() && one.beyond(&both).is_err());
    }
    assert!(walked.beyond(&weak).is_err() && weak.beyond(&walked).is_err());
    let nothing = CountedSeed::default();
    assert!(matches!(made("a", "own").beyond(&nothing), Ok(Some(_))));
    assert!(nothing.beyond(&made("a", "own")).is_err());
    // A function is called in one way by both, or by one of the two alone.
    let called = |f: &'static str| of(&move |s| _ = s.shapes.1.insert(f.into(), "o".into()));
    assert!(matches!(called("f_Z1").beyond(&called("f")), Ok(Some(_))));
}

#[test]
fn each_retired_name_is_charged_once() {
    let mut retired = CountedSeed::default();
    let next = CountedSeed::default();
    let mut before = retired.retired_bytes();
    for key in ["fn a", "fn b"] {
        let mut running = CountedSeed::default();
        running.known.insert_function(key);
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
            seed.known = super::super::known::Known::of(known.iter().map(|k| k.to_string()));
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
