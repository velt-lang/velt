//! What a program that uses a package starts from when no build of it has been before: the counted
//! types of other programs that use it, those `velt cache warm` builds (veltc's
//! `driver/last_counted.rs`). A server's first build then lowers it once, where it took two or three
//! passes to find what std and the server package share in every server.
//!
//! What it has too much lasts for that one build: it leaves the next one what the program asks for by
//! itself (`Cx::needed`), as a build from nothing would.
//!
//! It holds no name of those programs: a type one of them counts is taken when all it names is std's
//! or the package's, an object type only when every one counts it. What it has too much is counted
//! without need (`crate::lower_started`). So what would bring a part of std, or make the program
//! another one, is taken only where all of them have it (flags, the names std asks for), or not at
//! all: proxies, locks, weak references, the `await` steps left out, and what the programs asked for.

use std::collections::BTreeSet;
use std::sync::Arc;

use velt_sema::hir::{self, AdtKind, Def};

use super::traced::TracedSeed;
use super::wanted::BETWEEN;
use super::{Counted, CountedSeed};

/// Which of [`Counted::types`] are locks' and what they hold, and which of [`Counted::defs`].
const LOCK_TYPES: [usize; 2] = [5, 6];
const LOCK_DEFS: usize = 3;
/// Which of [`Counted::types`] are the classes something makes: a fact of a whole program.
const BUILT: usize = 13;

/// The module or package path in front of each definition's name in `name`.
fn paths(name: &str) -> impl Iterator<Item = &str> {
    let ends = name.match_indices("::").map(|(i, _)| i);
    ends.map(|i| {
        let from = name[..i].rfind(BETWEEN).map_or(0, |b| b + 1);
        &name[from..i]
    })
}

/// Is `path` a module of the package `package`?
fn is_of(path: &str, package: &str) -> bool {
    path.strip_prefix(package)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// The names in the set `of` picks that every one of `all` has.
fn in_all<'a>(
    all: &[&'a CountedSeed],
    of: impl Fn(&'a Counted) -> Option<&'a BTreeSet<String>>,
) -> BTreeSet<String> {
    let Some((first, rest)) = all.split_first() else {
        return BTreeSet::new();
    };
    let has = |s: &&'a CountedSeed, n: &String| of(s).is_some_and(|names| names.contains(n));
    let names = of(first).into_iter().flatten();
    (names.filter(|n| rest.iter().all(|s| has(s, n))))
        .cloned()
        .collect()
}

/// The packages whose classes `program` has, std left out: whose starter it may have use for.
pub fn packages_of(program: &hir::Program) -> BTreeSet<&str> {
    let classes = program.defs.iter().filter_map(|d| match d {
        Def::Adt(a) if a.kind == AdtKind::Class => a.name.split_once('/'),
        _ => None,
    });
    let packages = classes.map(|(package, _)| package);
    packages.filter(|&p| p != "std").collect()
}

impl CountedSeed {
    /// The starter [`CountedSeed::to_text`] wrote.
    pub fn starter_from_text(text: &str) -> Option<CountedSeed> {
        let mut seed = CountedSeed::from_text(text)?;
        seed.borrowed = true;
        Some(seed)
    }

    /// What the next program that uses `package` starts from, of the seeds the builds of `programs`
    /// left; empty when none of them uses it. One that doesn't adds the types of std it counts.
    pub fn starter(package: &str, programs: &[CountedSeed]) -> CountedSeed {
        let uses = |s: &&CountedSeed| {
            let mut names = s.defs.iter().flatten();
            names.any(|n| paths(plain(n)).any(|p| is_of(p, package)))
        };
        let using: Vec<&CountedSeed> = programs.iter().filter(uses).collect();
        let Some(first) = using.first() else {
            return CountedSeed::default();
        };
        let shared = |n: &str| {
            paths(plain(n)).all(|p| is_of(p, "std") || is_of(p, package)) && !n.contains('{')
        };
        let any_or_all = |of: &dyn Fn(&Counted) -> Option<&BTreeSet<String>>| {
            // What a single program has is its own.
            let mut names = match using.len() {
                1 => BTreeSet::new(),
                _ => in_all(&using, of),
            };
            let each = programs.iter().filter_map(|s| of(s)).flatten();
            names.extend(each.filter(|n| shared(n)).cloned());
            names
        };
        let types = (0..first.types.len()).map(|i| match i {
            i if LOCK_TYPES.contains(&i) => BTreeSet::new(),
            BUILT => in_all(&using, |s| s.types.get(i)),
            _ => any_or_all(&|s| s.types.get(i)),
        });
        let defs = (0..first.defs.len()).map(|i| match i {
            LOCK_DEFS => BTreeSet::new(),
            _ => any_or_all(&|s| s.defs.get(i)),
        });
        let mut made: Vec<(String, super::Made, Vec<String>)> = vec![];
        let mut known: BTreeSet<&String> = BTreeSet::new();
        for one in programs.iter().flat_map(|s| &s.made) {
            let (name, _, parts) = one;
            let std_only = shared(name) && parts.iter().all(|p| shared(p));
            if std_only && known.insert(name) {
                made.push(one.clone());
            }
        }
        let flags =
            (0..first.flags.len()).map(|i| using.iter().all(|s| s.flags.get(i) == Some(&true)));
        let tables = first.iface_tables.iter().filter(|(iface, _, ty)| {
            let has =
                |s: &&CountedSeed| s.iface_tables.iter().any(|(i, _, t)| i == iface && t == ty);
            using.iter().all(has)
        });
        CountedSeed(Arc::new(Counted {
            types: types.collect(),
            made,
            defs: defs.collect(),
            flags: flags.collect(),
            any_walked: using.iter().all(|s| s.any_walked),
            in_cells: [0, 1].map(|i| in_all(&using, |s| Some(&s.in_cells[i]))),
            collections_run_code: using.iter().all(|s| s.collections_run_code),
            any_call_keys: in_all(&using, |s| Some(&s.any_call_keys)),
            any_write_keys: in_all(&using, |s| Some(&s.any_write_keys)),
            traced: traced_in_all(&using),
            iface_tables: tables.cloned().collect(),
            for_build: true,
            // Left out (module docs). A new field has to be placed too.
            unseeded_flags: vec![false],
            unseeded_types: vec![],
            unseeded_defs: vec![],
            proxies: None,
            no_await_steps: false,
            asks: vec![],
            started: false,
            borrowed: true,
            keeping: BTreeSet::new(),
            known: Default::default(),
            shapes: Default::default(),
        }))
    }
}

/// A definition's name without the word that says what it is.
fn plain(name: &str) -> &str {
    let kinds = ["adt ", "enum ", "iface ", "fn "];
    let plain = kinds.iter().find_map(|k| name.strip_prefix(k));
    plain.unwrap_or(name)
}

/// The closures at each function type that every one of `all` makes: those of std and the package.
fn traced_in_all(all: &[&CountedSeed]) -> Option<TracedSeed> {
    let traced: Option<Vec<&TracedSeed>> = all.iter().map(|s| s.traced.as_ref()).collect();
    let traced = traced?;
    let (first, rest) = traced.split_first()?;
    let of = |t: &&TracedSeed, key| {
        let at = t.envs.iter().find(|(k, _)| k == key);
        at.map(|(_, closures)| closures.clone())
    };
    let envs = first.envs.iter().filter_map(|(key, closures)| {
        let others: Vec<_> = rest.iter().map(|t| of(t, key)).collect::<Option<_>>()?;
        let everywhere = |c: &&(String, Vec<String>)| others.iter().all(|o| o.contains(c));
        Some((
            key.clone(),
            closures.iter().filter(everywhere).cloned().collect(),
        ))
    });
    Some(TracedSeed {
        envs: envs.collect(),
        ..TracedSeed::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The seed of a program whose sets of types and classes these are, with a flag and a name.
    fn of(types: &[&str], classes: &[&str], flag: bool, key: &str) -> CountedSeed {
        let set = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<BTreeSet<_>>();
        let mut seed = CountedSeed::for_test(classes.iter().map(|n| n.to_string()), true);
        let all = &mut *seed;
        all.defs.resize(6, BTreeSet::new());
        all.defs[LOCK_DEFS] = set(classes);
        all.types = vec![BTreeSet::new(); 14];
        (all.types[0], all.types[LOCK_TYPES[0]]) = (set(types), set(types));
        (all.flags[0], all.flags[1]) = (true, flag);
        all.any_call_keys = set(&["common", key]);
        all.proxies = Some(Default::default());
        (all.no_await_steps, all.asks) = (true, vec![true]);
        seed
    }

    fn names(set: &BTreeSet<String>) -> Vec<&str> {
        set.iter().map(String::as_str).collect()
    }

    #[test]
    fn a_starter_has_what_the_programs_share_and_no_name_of_one() {
        let one = of(
            &["string[]", "main::Mine[]", "{ a: f64 }", "{ b: f64 }"],
            &["adt web/x::Conn", "adt std/a::B", "adt one::Mine"],
            true,
            "one",
        );
        let two = of(
            &["{ a: f64 }", "std/a::B<two::T>"],
            &["adt web/x::Conn", "adt two::Mine"],
            false,
            "two",
        );
        let plain = of(&["std/r::Match[]"], &["adt std/r::Match"], false, "three");
        let start = CountedSeed::starter("web", &[one, two, plain.clone()]);
        assert_eq!(
            names(&start.types[0]),
            ["std/r::Match[]", "string[]", "{ a: f64 }"]
        );
        assert_eq!(
            names(&start.defs[0]),
            ["adt std/a::B", "adt std/r::Match", "adt web/x::Conn"]
        );
        // Of the programs that use the package alone.
        assert_eq!((start.flags[0], start.flags[1]), (true, false));
        assert_eq!(names(&start.any_call_keys), ["common"]);
        // Nothing of locks, proxies, the `await` steps, and what a program asked for.
        assert!(start.types[LOCK_TYPES[0]].is_empty() && start.defs[LOCK_DEFS].is_empty());
        assert!(start.proxies.is_none() && !start.no_await_steps && start.asks.is_empty());
        assert!(!start.is_started() && start.for_build);
        // The text the build cache holds says the same.
        let read = CountedSeed::starter_from_text(&start.to_text()).unwrap();
        assert_eq!(read.to_text(), start.to_text());
        assert!(read.borrowed && start.borrowed);
        // No program uses the package: no starter.
        assert!(CountedSeed::starter("web", &[plain]).is_empty());
        assert!(CountedSeed::starter("web", &[]).is_empty());
    }

    #[test]
    fn a_names_paths_are_those_of_its_definitions() {
        let of = |n: &'static str| paths(n).collect::<Vec<_>>();
        assert_eq!(of("string[]"), Vec::<&str>::new());
        assert_eq!(
            of("std/a::Map<string, http-server/b::Of<main::Mine>>[]"),
            ["std/a", "http-server/b", "main"]
        );
        assert_eq!(of("Option<fn(u8[]) => std/x::Y throws never>"), ["std/x"]);
        assert!(is_of("std/a", "std") && !is_of("stdlib/a", "std") && !is_of("std", "std"));
    }
}
