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

/// What a type is written with beside the names of definitions (type_spelling.rs). A definition of a
/// program's own file has no path in front of its name, so any other word may be one.
const BUILT_IN: [&str; 32] = [
    "bool", "string", "symbol", "void", "never", "error", "f16", "bf16", "f32", "f64", "i8", "i16",
    "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "dyn", "fn",
    "fn...", "throws", "Ptr", "Map", "Option", "OptionU", "OptionNU", "shared",
];

/// Names `ty`, a type, or `fn`, `Promise` and the like of types, none but std's definitions and those of
/// `package`? Not where it is written as its members, as an object type is.
fn shared_type(ty: &str, package: &str) -> bool {
    let word = |w: &str| match w.split_once("::") {
        Some((path, _)) => is_of(path, "std") || is_of(path, package),
        None => {
            BUILT_IN.contains(&w)
                || ["Promise", "Result"].contains(&w)
                || w.bytes().all(|b| b.is_ascii_digit())
        }
    };
    !ty.contains('{') && ty.split(BETWEEN).filter(|w| !w.is_empty()).all(word)
}

/// Is `def` (`adt Node`) a definition of std or of `package`?
fn shared_def(def: &str, package: &str) -> bool {
    let name = def.split_once(' ').map_or(def, |(_, name)| name);
    name.contains("::") && shared_type(name, package)
}

/// Is `path` a module of the package `package`? Its own is called as the package is.
fn is_of(path: &str, package: &str) -> bool {
    path.strip_prefix(package)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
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
        Def::Adt(a) if a.kind == AdtKind::Class => a.name.split_once("::"),
        _ => None,
    });
    let packages = classes.map(|(module, _)| module.split_once('/').map_or(module, |m| m.0));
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
        let of_package = |def: &String| {
            let path = def
                .split_once(' ')
                .and_then(|(_, name)| name.split_once("::"));
            path.is_some_and(|(path, _)| is_of(path, package))
        };
        let uses = |s: &&CountedSeed| s.defs.iter().flatten().any(of_package);
        let using: Vec<&CountedSeed> = programs.iter().filter(uses).collect();
        let Some(first) = using.first() else {
            return CountedSeed::default();
        };
        let types_of = |i: usize| {
            let each = programs.iter().filter_map(|s| s.types.get(i)).flatten();
            let mut names: BTreeSet<String> =
                (each.filter(|n| shared_type(n, package)).cloned()).collect();
            // An object type is written as its members, whoever's it is: a single program's is its own.
            if using.len() > 1 {
                let all = in_all(&using, |s| s.types.get(i));
                names.extend(all.into_iter().filter(|n| n.contains('{')));
            }
            names
        };
        let defs_of = |i: usize| {
            let each = programs.iter().filter_map(|s| s.defs.get(i)).flatten();
            (each.filter(|n| shared_def(n, package)).cloned()).collect()
        };
        let types = (0..first.types.len()).map(|i| match i {
            i if LOCK_TYPES.contains(&i) => BTreeSet::new(),
            BUILT => in_all(&using, |s| s.types.get(i)),
            _ => types_of(i),
        });
        let defs = (0..first.defs.len()).map(|i| match i {
            LOCK_DEFS => BTreeSet::new(),
            _ => defs_of(i),
        });
        let mut made: Vec<(String, super::Made, Vec<String>)> = vec![];
        let mut known: BTreeSet<&String> = BTreeSet::new();
        for one in programs.iter().flat_map(|s| &s.made) {
            let (name, _, parts) = one;
            let mut names = parts.iter().chain([name]);
            let std_only = names.all(|n| shared_type(n, package));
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
            &["string[]", "Mine[]", "{ a: f64 }", "{ b: f64 }"],
            &["adt web/x::Conn", "adt std/a::B", "adt Mine"],
            true,
            "one",
        );
        let two = of(
            &["{ a: f64 }", "std/a::B<two::T>"],
            &["adt web/x::Conn", "adt Mine"],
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
    fn a_shared_name_is_of_std_and_the_package_alone() {
        let ty = |n: &str| shared_type(n, "web");
        assert!(ty("string[]") && ty("OptionU<[string, f64][]>") && ty("web::App"));
        assert!(ty("fn(u8[], u64) => std/x::Y throws never"));
        assert!(ty("std/a::Map<string, web/b::Of<std/c::D>>[]#2"));
        for of_a_program in [
            "Mine",
            "Mine[]",
            "std/a::Map<string, web/b::Of<main/x::Mine>>",
            "webby::App",
            "stdlib/a::B",
            "{ a: f64 }",
            "\"on\" | \"off\"",
        ] {
            assert!(!ty(of_a_program), "{of_a_program}");
        }
        assert!(shared_def("adt web/x::Conn", "web") && shared_def("iface std/a::B", "web"));
        assert!(!shared_def("adt Mine", "web") && !shared_def("adt Map", "web"));
    }
}
