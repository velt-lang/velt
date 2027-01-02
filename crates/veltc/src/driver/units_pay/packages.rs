//! The packages of a program for its check: which may be in std's unit, and how much of their source counts for
//! the program's size.

use std::collections::BTreeSet;

use velt_loader::{Apart, Loaded};
use vpm::graph::ForUnit;

use super::super::{packages_left_out, BuildOptions, Session};
use super::LARGE_PROGRAM;

/// Found once for each load ([`of`]).
#[derive(Debug)]
pub(crate) struct Packages {
    pub(in crate::driver) may: ForUnit,
    pub(in crate::driver) apart: Apart,
    /// The fetched ones that may be there, by which a large program's note goes.
    fetched: BTreeSet<String>,
    /// What that note has to be of ([`packages_left_out::found_of`]).
    of: String,
}

pub(crate) type Once = std::sync::OnceLock<Option<Packages>>;

/// The bytes of all packages' source up to which it doesn't count for the size of a program nothing
/// is known of. It is in std's unit from the second check or build on, where the packages can be in one, and
/// until then a check over std's unit alone costs a small program with them less than a whole one. One
/// that they can't be in for has more to lose the more they are: up to a third of a check of 1.8 MB.
const MUCH_OF_PACKAGES: usize = 500_000;

/// The packages of the program that may be in std's unit; `None` where no check has any there.
pub(in crate::driver) fn find(opts: &BuildOptions) -> Option<Packages> {
    let graph = (opts.packages.as_ref()).filter(|_| velt_sema::units_packages_asked())?;
    let may = graph.for_unit(&opts.input);
    let paths_out = packages_left_out::paths_out(opts);
    let fetched = counted_apart(graph, &may, paths_out, true);
    let of = packages_left_out::found_of(graph, &fetched);
    let known = packages_left_out::known(opts, &of).filter(|_| !opts.release);
    let apart = Apart {
        names: counted_apart(graph, &may, paths_out, known.is_some()),
        most: match known {
            Some(true) => usize::MAX,
            Some(false) => 0,
            None => MUCH_OF_PACKAGES,
        },
    };
    // A unit with packages is made in the user's cache by an earlier build, which a release build
    // doesn't depend on: std's alone serves it.
    let may = match opts.release {
        true => ForUnit::default(),
        false => may,
    };
    Some(Packages {
        may,
        apart,
        fetched,
        of,
    })
}

/// The packages whose source doesn't count for the program's size, or up to so much: those that may be in the unit.
/// Where something is known of them (`fetched`), one that can be edited counts as the program does, as the unit may be
/// of it before an edit; and so does one that is checked with the program.
fn counted_apart(
    graph: &vpm::PackageGraph,
    may: &ForUnit,
    paths_out: bool,
    fetched: bool,
) -> BTreeSet<String> {
    let those = if paths_out { &may.stored } else { &may.all };
    (graph.packages().iter())
        .filter(|p| (p.fetched || !fetched) && those.contains(&p.name))
        .map(|p| p.name.clone())
        .collect()
}

pub(in crate::driver) fn of<'s>(sess: &'s Session, opts: &BuildOptions) -> Option<&'s Packages> {
    sess.packages.get_or_init(|| find(opts)).as_ref()
}

/// Those that `loaded` has modules of and that can be edited here, or depend on one that can. None where all
/// packages are asked for, whatever they are (`VELT_UNITS_PACKAGES=all`).
pub(in crate::driver) fn by_path(
    sess: &Session,
    opts: &BuildOptions,
    loaded: &Loaded,
) -> BTreeSet<String> {
    let all = std::env::var_os("VELT_UNITS_PACKAGES").is_some_and(|v| v == "all");
    let Some(packages) = of(sess, opts).filter(|_| !all) else {
        return BTreeSet::new();
    };
    let may = &packages.may;
    (loaded.modules.iter())
        .filter_map(|m| m.package.as_ref())
        .filter(|p| may.all.contains(*p) && !may.stored.contains(*p))
        .cloned()
        .collect()
}

/// The bytes of the program's source files and its packages' ([`Packages::apart`]), as they were written: without
/// the room `velt dev` makes for edits.
pub(super) fn own_size(sess: &Session, opts: &BuildOptions, loaded: &Loaded) -> usize {
    let apart = of(sess, opts).map(|p| &p.apart);
    let is = |p: &String| apart.is_some_and(|a| a.names.contains(p));
    let size = |of_them: bool| -> usize {
        (loaded.modules.iter())
            .filter(|m| !m.is_std && m.package.as_ref().is_some_and(is) == of_them)
            .map(|m| sess.sm.get(m.file).written().len())
            .sum()
    };
    let own = size(false);
    apart.map_or(own, |a| a.counted(own, size(true)))
}

/// What a note of the fetched packages of `loaded` is of ([`packages_left_out::found_of`]), where their source is so
/// much that the next check asks whether they fit in a unit.
pub(in crate::driver) fn large<'s>(
    sess: &'s Session,
    opts: &BuildOptions,
    loaded: &Loaded,
) -> Option<&'s str> {
    let packages = of(sess, opts)?;
    let is = |p: &String| packages.fetched.contains(p);
    let size: usize = (loaded.modules.iter())
        .filter(|m| m.package.as_ref().is_some_and(is))
        .map(|m| sess.sm.get(m.file).written().len())
        .sum();
    (size > LARGE_PROGRAM).then_some(&packages.of)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A package that is checked with the program counts as it does, and so does one that can be edited where
    /// something is known of them.
    #[test]
    fn only_packages_that_may_be_in_the_unit_count_apart() {
        let root = |name: &str| std::env::temp_dir().join(format!("apart-{name}"));
        let mut graph = vpm::PackageGraph::default();
        for (name, fetched, needs) in [
            ("app", false, &["fits", "lost", "leans"][..]),
            ("fits", true, &[]),
            ("lost", true, &["not-there"]),
            ("leans", true, &["local"]),
            ("local", false, &[]),
        ] {
            let needs = needs.iter().map(|n| (n.to_string(), root(n))).collect();
            graph.add(name, &root(name), needs).fetched = fetched;
        }
        let may = graph.for_unit(&root("app").join("src/main.velt"));
        let names = |paths_out, fetched| -> Vec<String> {
            counted_apart(&graph, &may, paths_out, fetched)
                .into_iter()
                .collect()
        };
        assert_eq!(names(false, false), ["fits", "leans", "local"]);
        assert_eq!(names(false, true), ["fits", "leans"]);
        assert_eq!(names(true, false), ["fits"]);
    }
}
