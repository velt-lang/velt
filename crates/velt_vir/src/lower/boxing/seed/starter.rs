//! What a program that uses a package starts from when no build of it has been before: the counted
//! types of a program the compiler made up that calls what the package exports, and those of std that other
//! programs without the package count (veltc's `commands/warm_packages.rs`, `driver/last_counted.rs`). A first
//! build then lowers the program once, where it took two or three passes to find what std and the package
//! share in every program that uses it.
//!
//! What it has too much is not left for the next build: that starts from what the program asks for by
//! itself (`Cx::needed`). A type may stay that the program asks for only since it is counted
//! (`usize[]`, in a server that reads no files).
//!
//! It holds no name of those programs: a type one of them counts is taken when all it names is std's
//! or the package's, an object type only when every one that uses the package counts it: one made up has none of its
//! own. What it has too much is counted
//! without need (`crate::lower_started`). So what would bring a part of std, or make the program
//! another one, is taken only where all of them have it (flags, the names std asks for, shaped records), or not at
//! all: proxies, locks, weak references, the `await` steps left out, and what the programs asked for. And one
//! that names a part of std the program doesn't use is no start for it (`CountedSeed::is_start_of`).

use std::collections::BTreeSet;
use std::sync::Arc;

use velt_sema::hir::{self, Def, Defs};

use super::std_uses::{ONE_WORKER, SPAWNS};
use super::traced::TracedSeed;
use super::wanted::BETWEEN;
use super::{Counted, CountedSeed};

/// Which of [`Counted::types`] are locks' and what they hold, and which of [`Counted::defs`].
const LOCK_TYPES: [usize; 2] = [5, 6];
const LOCK_DEFS: usize = 3;
/// Which of [`Counted::types`] are the shaped records: which types are taken for one is found of a
/// program as a whole (`Cx::shaped_found`).
const SHAPED: usize = 11;
/// Which of [`Counted::types`] are the classes something makes: a fact of a whole program.
const BUILT: usize = 13;

/// What a type is written with beside the names of definitions (type_spelling.rs). A definition of a
/// program's own file has no path in front of its name, so any other word may be one.
const BUILT_IN: [&str; 32] = [
    "bool", "string", "symbol", "void", "never", "error", "f16", "bf16", "f32", "f64", "i8", "i16",
    "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "dyn", "fn",
    "fn...", "throws", "Ptr", "Map", "Option", "OptionU", "OptionNU", "shared",
];

/// Is `key` a name that lowering notes for itself, of no `stdUsed`? No check says whether a program
/// has use for it, so none is in a start. Nor is the one the check says of every program anew
/// ([`WRAPS`]), nor what only the next version of a running program asks for ([`ONE_WORKER`]).
fn is_lowerings(key: &str) -> bool {
    use crate::lower::{
        any_member::ANY_INDEX, any_receiver::SOME, any_symbol_fields::ASKED, async_fn::ask::ASKS,
        thrown_value::WRAPS,
    };
    let name = key.strip_prefix('\u{1}');
    let own = [ANY_INDEX, SOME, ASKS, WRAPS, ONE_WORKER];
    name.is_some_and(|n| own.contains(&n) || n.starts_with(ASKED))
}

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
    // Keep the leading @ of a scoped package. A cycle's @ followed by a hash
    // (type_spelling.rs) is not a shared name.
    let between = |c| c != '@' && BETWEEN.contains(&c);
    !ty.contains('{') && ty.split(between).filter(|w| !w.is_empty()).all(word)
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

/// The modules `defs` are of, std's left out. (A definition of the program's own file names none.)
pub(super) fn modules_of(defs: &Defs) -> BTreeSet<String> {
    let mut last = "";
    let modules = defs.iter().filter_map(|d| {
        let name = match d {
            Def::Adt(a) => &a.name,
            Def::Fn(f) => &f.name,
            _ => return None,
        };
        // Most are std's.
        if name.starts_with("std/") {
            return None;
        }
        let (module, _) = crate::lower::std_defs::module_of(name, last)?;
        let new = module != last && !is_of(module, "std");
        last = module;
        new.then(|| module.to_string())
    });
    modules.collect()
}

impl CountedSeed {
    /// The starter [`CountedSeed::to_text`] wrote.
    pub fn starter_from_text(text: &str) -> Option<CountedSeed> {
        Some(CountedSeed::from_text(text)?.of_another())
    }

    /// These types as a start for another program than the one that left them, or another copy of it: what
    /// they have too much isn't left for its next build (module docs).
    pub fn of_another(mut self) -> CountedSeed {
        self.borrowed = true;
        self
    }

    /// Does it name no part of std that `program` doesn't use (`stdUsed`)? The code of one it names is asked
    /// for: that of std a check left out (TLS), or of a module that wasn't loaded (the names of time zones,
    /// for a `Date` in an `any`). No program starts from one that does, whatever it was asked to start from.
    pub fn names_no_more(&self, program: &hir::Program) -> bool {
        let uses = |name: &str| program.std_noted.iter().any(|n| n == name);
        // Not asked of those lowering notes for itself, which a program's own last build hands on as well.
        let asked = self.any_call_keys.iter().filter(|k| !is_lowerings(k));
        let mut names = asked.filter_map(|k| k.strip_prefix('\u{1}'));
        names.all(uses)
    }

    /// This starter as one for `program`. Whether that spawns is its own: the programs the compiler makes
    /// up all do, to call the package's async functions, and a program that doesn't is lowered without
    /// the other workers' code.
    pub fn for_program(mut self, program: &hir::Program) -> CountedSeed {
        let spawns = |key: &String| key.strip_prefix('\u{1}') == Some(SPAWNS);
        let spawned = program.std_noted.iter().any(|n| n == SPAWNS);
        if !spawned && self.any_call_keys.iter().any(spawns) {
            self.any_call_keys.retain(|k| !spawns(k));
        }
        self
    }

    /// Whether a starter for `package` is one for `program`: it uses no more of the package than all of
    /// the starter's programs. What else it used would be missing: another pass, after a longer first
    /// one than a build from nothing has.
    pub fn is_start_of(&self, package: &str, program: &hir::Program) -> bool {
        if !self.names_no_more(program) {
            return false;
        }
        let modules = modules_of(&program.defs);
        let mut of = modules.iter().filter(|m| is_of(m, package));
        of.all(|m| self.modules.contains(m))
    }

    /// What the next program that uses `package` starts from, of the seeds the builds of `programs`
    /// left. A program that doesn't use it adds the types of std it counts, and one that uses more of it
    /// than another only says what is common to all of them. Empty when none is left.
    pub fn starter(package: &str, programs: &[CountedSeed]) -> CountedSeed {
        let of_package = |s: &CountedSeed| -> BTreeSet<String> {
            let modules = s.modules.iter().filter(|m| is_of(m, package));
            modules.cloned().collect()
        };
        let using: Vec<&CountedSeed> = (programs.iter())
            .filter(|s| !of_package(s).is_empty())
            .collect();
        let common = in_all(&using, |s| Some(&s.modules));
        let common: BTreeSet<String> = common.into_iter().filter(|m| is_of(m, package)).collect();
        let more = |s: &CountedSeed| !of_package(s).is_subset(&common);
        let Some(first) = using.iter().find(|s| !more(s)) else {
            return CountedSeed::default();
        };
        let adding: Vec<&CountedSeed> = programs.iter().filter(|s| !more(s)).collect();
        let types_of = |i: usize| {
            let each = adding.iter().filter_map(|s| s.types.get(i)).flatten();
            let mut names: BTreeSet<String> =
                (each.filter(|n| shared_type(n, package)).cloned()).collect();
            // An object type is written as its members, whoever's it is. A program the compiler made up,
            // which has none of its own, may be the only one.
            let all = in_all(&using, |s| s.types.get(i));
            names.extend(all.into_iter().filter(|n| n.contains('{')));
            names
        };
        let defs_of = |i: usize| {
            let each = adding.iter().filter_map(|s| s.defs.get(i)).flatten();
            (each.filter(|n| shared_def(n, package)).cloned()).collect()
        };
        let types = (0..first.types.len()).map(|i| match i {
            i if LOCK_TYPES.contains(&i) => BTreeSet::new(),
            BUILT | SHAPED => in_all(&using, |s| s.types.get(i)),
            _ => types_of(i),
        });
        let defs = (0..first.defs.len()).map(|i| match i {
            LOCK_DEFS => BTreeSet::new(),
            _ => defs_of(i),
        });
        let mut made: Vec<(String, super::Made, Vec<String>)> = vec![];
        let mut known: BTreeSet<&String> = BTreeSet::new();
        for one in adding.iter().flat_map(|s| &s.made) {
            let (name, _, parts) = one;
            let mut names = parts.iter().chain([name]);
            let std_only = names.all(|n| shared_type(n, package));
            if std_only && known.insert(name) {
                made.push(one.clone());
            }
        }
        let flags =
            (0..first.flags.len()).map(|i| using.iter().all(|s| s.flags.get(i) == Some(&true)));
        let tables = (first.iface_tables.iter())
            .filter(|t| using.iter().all(|s| s.iface_tables.contains(*t)));
        let names = in_all(&using, |s| Some(&s.any_call_keys)).into_iter();
        let names = names.filter(|n| !is_lowerings(n));
        CountedSeed(Arc::new(Counted {
            types: types.collect(),
            made,
            defs: defs.collect(),
            flags: flags.collect(),
            any_walked: using.iter().all(|s| s.any_walked),
            in_cells: [0, 1].map(|i| in_all(&using, |s| Some(&s.in_cells[i]))),
            collections_run_code: using.iter().all(|s| s.collections_run_code),
            any_call_keys: names.collect(),
            any_write_keys: in_all(&using, |s| Some(&s.any_write_keys)),
            traced: traced_in_all(&using),
            iface_tables: tables.cloned().collect(),
            outgrown: false,
            for_build: true,
            // Left out (module docs). A new field has to be placed too.
            unseeded_flags: vec![false],
            unseeded_types: vec![],
            unseeded_defs: vec![],
            proxies: None,
            no_await_steps: false,
            asks: vec![],
            started: Default::default(),
            borrowed: true,
            modules: common,
            keeping: BTreeSet::new(),
            std_uses: BTreeSet::new(),
            slots: BTreeSet::new(),
            sources: vec![],
            tagged: vec![],
            lists: vec![],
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

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    /// The seed of a program of these modules, whose sets of types and classes these are, with a flag
    /// and a name.
    fn of(
        modules: &[&str],
        types: &[&str],
        classes: &[&str],
        (flag, key): (bool, &str),
    ) -> CountedSeed {
        let mut seed = CountedSeed::for_test(set(classes).into_iter(), true);
        let all = &mut *seed;
        all.modules = set(modules);
        all.defs.resize(6, BTreeSet::new());
        all.defs[LOCK_DEFS] = set(classes);
        all.types = vec![BTreeSet::new(); 14];
        (all.types[0], all.types[LOCK_TYPES[0]]) = (set(types), set(types));
        (all.flags[0], all.flags[1]) = (true, flag);
        all.any_call_keys = set(&["common", key, "\u{1}thrownError"]);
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
            &["web", "web/x", "mine/a"],
            &["string[]", "Mine[]", "{ a: f64 }", "{ b: f64 }"],
            &["adt web/x::Conn", "adt std/a::B", "adt Mine"],
            (true, "one"),
        );
        // Uses more of the package.
        let more = of(
            &["web", "web/x", "web/socket"],
            &["{ a: f64 }", "std/s::Frame[]"],
            &[
                "adt web/x::Conn",
                "adt web/socket::Socket",
                "adt std/s::Frame",
            ],
            (false, "two"),
        );
        let plain = of(
            &[],
            &["std/r::Match[]"],
            &["adt std/r::Match"],
            (false, "three"),
        );
        let start = CountedSeed::starter("web", &[one.clone(), more.clone(), plain.clone()]);
        assert_eq!(names(&start.modules), ["web", "web/x"]);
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
        // No program uses the package, or each uses something else of it: no starter.
        assert!(CountedSeed::starter("web", std::slice::from_ref(&plain)).is_empty());
        assert!(CountedSeed::starter("web", &[]).is_empty());
        // That the program's code may throw a value is said of it again.
        let mut said = CountedSeed::default();
        assert!(said.is_empty());
        said.any_call_keys = set(&["\u{1}thrownError"]);
        assert!(said.is_empty());
        said.any_call_keys = set(&["\u{1}thrownError", "common"]);
        assert!(!said.is_empty());
        let other = of(&["web", "web/files"], &[], &[], (true, "one"));
        assert!(CountedSeed::starter("web", &[more, other, plain]).is_empty());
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
        assert!(shared_type("Option<@shop/bin::Item>", "@shop/bin"));
        assert!(!shared_type("Option<shop/bin::Item>", "@shop/bin"));
        assert!(!shared_type("@shop/bin::Item", "shop"));
        assert!(!shared_type(
            "(@shop/bin::Item)@1234567890123456",
            "@shop/bin"
        ));
    }
}
