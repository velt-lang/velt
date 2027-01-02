//! Which packages of a graph may be checked with std, in its unit, before the program that uses them
//! (velt_sema `units::at`): whoever wrote them and wherever they are from ([`PackageGraph::for_unit`]); and those
//! of them whose files nobody edits ([`PackageGraph::stored`]).
//!
//! No package is named here, nor anywhere it matters how one is checked. Whether a package's code can be in a
//! unit its own check tells (velt_sema `units::fit`); the unit is kept under the contents of the
//! package's files as the program loaded them, so a package in another version has another unit.

use std::collections::BTreeSet;
use std::path::Path;

use super::{canonical, GraphPackage, PackageGraph};
use crate::tree_stamp::TreeKind;

/// The packages that may be in std's unit, by name ([`PackageGraph::for_unit`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ForUnit {
    pub all: BTreeSet<String>,
    /// Those of them that nobody edits ([`PackageGraph::stored`]).
    pub stored: BTreeSet<String>,
}

impl PackageGraph {
    /// The names of the packages that may be checked with std, in its unit, before the program `input`: the fetched
    /// ones whose files are as the lock has them ([`Self::is_as_locked`]), and those whose files can be edited here (a
    /// path dependency, another workspace member), as the unit is named by what the files hold. Not the program's
    /// own package, nor what depends on it or on another that isn't one.
    pub fn for_unit(&self, input: &Path) -> ForUnit {
        let own = (self.package_of(&crate::relpath::absolute(input))).map(|p| p.key.clone());
        let root = self.allow_native.as_ref().map(|(dir, _)| dir.clone());
        let is_own = |p: &GraphPackage| [&own, &root].contains(&&Some(p.key.clone()));
        let locked: BTreeSet<&Path> = (self.packages.iter())
            .filter(|p| p.fetched && self.is_as_locked(p))
            .map(|p| p.key.as_path())
            .collect();
        let is_locked = |p: &GraphPackage| locked.contains(p.key.as_path());
        ForUnit {
            all: self.with_all_they_need(|p| is_locked(p) || !p.fetched && !is_own(p)),
            stored: self.with_all_they_need(is_locked),
        }
    }

    /// The names of the packages that may be there and that nobody edits: those
    /// fetched from a registry or a repository whose files are as the lock has them
    /// ([`Self::is_as_locked`]), and whose dependencies all are such packages.
    ///
    /// None is another workspace member, path dependency or link, which somebody may be editing, or what
    /// depends on one. A name two packages have is left out.
    pub fn stored(&self) -> BTreeSet<String> {
        self.with_all_they_need(|p| p.fetched && self.is_as_locked(p))
    }

    /// The names of the packages that `may` and whose dependencies all do. A name two packages have is left out.
    fn with_all_they_need(&self, may: impl Fn(&GraphPackage) -> bool) -> BTreeSet<String> {
        let mut is: Vec<bool> = self.packages.iter().map(may).collect();
        let at = |root: &Path| {
            (self.packages.iter()).position(|p| p.root == root || p.key == canonical(root))
        };
        let needs: Vec<Vec<Option<usize>>> = (self.packages.iter())
            .map(|p| p.dependencies.values().map(|root| at(root)).collect())
            .collect();
        loop {
            let before = is.clone();
            for (i, needs) in needs.iter().enumerate() {
                is[i] &= needs.iter().all(|n| n.is_some_and(|n| before[n]));
            }
            if is == before {
                break;
            }
        }
        let named = |name: &str| self.packages.iter().filter(|p| p.name == name).count();
        (self.packages.iter().zip(is))
            .filter(|(p, is)| *is && named(&p.name) == 1)
            .map(|(p, _)| p.name.clone())
            .collect()
    }

    /// Which packages `stored` are, by their names: another text when one is in another version,
    /// at another place, or locked to other files.
    pub fn which(&self, stored: &BTreeSet<String>) -> String {
        let mut all: Vec<String> = (self.packages.iter())
            .filter(|p| stored.contains(&p.name))
            .map(|p| {
                let tree = |f: &&crate::tree_stamp::Fetched| p.key.starts_with(canonical(&f.dir));
                let locked = (self.fetched.iter()).filter(tree);
                let sums: Vec<&str> = locked.map(|f| f.checksum.as_str()).collect();
                format!("{} {} {:?} {sums:?}\n", p.name, p.version, p.root)
            })
            .collect();
        all.sort_unstable();
        all.concat()
    }

    /// The fetched packages that aren't among `stored`, the answer of [`Self::for_unit`], by name: a file of
    /// one was changed since, or it depends on such a package.
    pub fn kept_out(&self, stored: &BTreeSet<String>) -> Vec<&str> {
        (self.packages.iter())
            .filter(|p| p.fetched && !stored.contains(&p.name))
            .map(|p| p.name.as_str())
            .collect()
    }

    /// Is each file of the package as when the lock's checksum was made? Those of a registry's package were
    /// read when the project was opened. A fetched tree is looked at now
    /// ([`crate::tree_stamp::Fetched::verify`]), and a git checkout has to be in the lock: one edited in
    /// place is checked with the program, or refused.
    fn is_as_locked(&self, package: &GraphPackage) -> bool {
        let tree = (self.fetched.iter())
            .filter(|tree| tree.kind == TreeKind::Tree)
            .find(|tree| package.key.starts_with(canonical(&tree.dir)));
        tree.map_or(!package.checkout, |tree| tree.verify().is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only fetched packages whose dependencies all are such ones: not a path dependency, not what
    /// depends on one (through another too), nor one of a dependency the graph doesn't have.
    /// Fetched packages that depend on each other are.
    #[test]
    fn stored_packages_have_no_part_that_can_be_edited() {
        let mixed = stored(&[
            ("app", false, &["velt/a", "velt/uses-local", "velt/far"]),
            ("velt/a", true, &["velt/b"]),
            ("velt/b", true, &["velt/a"]),
            ("velt/local", false, &["velt/a"]),
            ("velt/uses-local", true, &["velt/local"]),
            ("velt/far", true, &["velt/uses-local"]),
            ("velt/lost", true, &["velt/not-there"]),
        ]);
        assert_eq!(mixed, ["velt/a", "velt/b"]);
        assert_eq!(
            stored(&[("app", false, &["velt/a"]), ("velt/a", true, &[])]),
            ["velt/a"]
        );
        assert!(stored(&[("app", false, &[])]).is_empty());
    }

    /// Those whose files can be edited may be in a unit too, and what depends on them: not the program's own
    /// package, nor one that depends on it, wherever the program is started from.
    #[test]
    fn a_unit_may_have_packages_that_can_be_edited() {
        let g = marked(&[
            ("app", false, &["velt/a", "local", "plugin"]),
            ("velt/a", true, &["local"]),
            ("local", false, &[]),
            ("plugin", false, &["app"]),
            ("velt/lost", true, &["velt/not-there"]),
        ]);
        let of = |file: &str| -> Vec<String> {
            let of = g.for_unit(&g.packages[0].root.join(file));
            assert!(of.stored.is_empty());
            of.all.into_iter().collect()
        };
        assert_eq!(of("src/main.velt"), ["local", "velt/a"]);
        assert!(g.stored().is_empty());
        // A program of the package `local`, whose tests say.
        let own = g.for_unit(&g.packages[2].root.join("src/lib.velt")).all;
        assert!(!own.contains("local") && !own.contains("velt/a"), "{own:?}");
    }

    /// A git checkout that isn't in the lock stays out, and what depends on it: both are told of.
    #[test]
    fn a_checkout_the_lock_has_not_is_kept_out() {
        let mut g = marked(&[
            ("app", false, &["velt/b", "velt/c"]),
            ("velt/a", true, &[]),
            ("velt/b", true, &["velt/a"]),
            ("velt/c", true, &[]),
        ]);
        g.packages[1].checkout = true;
        let stored = g.stored();
        assert_eq!(stored.iter().collect::<Vec<_>>(), ["velt/c"]);
        assert_eq!(g.kept_out(&stored), ["velt/a", "velt/b"]);
    }

    /// A package from a git repository, whose tree the lock has with a checksum: checked with
    /// std while each file is as it was, and not once one is edited in place, added or removed, nor
    /// when the lock has another checksum.
    #[test]
    fn a_locked_checkout_is_stored_until_a_file_of_it_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let (tree, cache) = (tmp.path().join("git/tree"), tmp.path().join("cache"));
        let lib = tree.join("packages/lib");
        std::fs::create_dir_all(lib.join("src")).unwrap();
        let file = lib.join("src/lib.velt");
        std::fs::write(&file, "export const n = 1;\n").unwrap();
        let graph = |checksum: &str| {
            let mut g = marked(&[("app", false, &[]), ("acme/lib", true, &[])]);
            let mut p = g.packages.pop().unwrap();
            (p.root, p.key, p.checkout) = (lib.clone(), canonical(&lib), true);
            g.packages.push(p);
            g.set_fetched(vec![crate::tree_stamp::Fetched {
                kind: TreeKind::Tree,
                dir: tree.clone(),
                checksum: checksum.to_string(),
                fetched_at: tree.clone(),
                cache: cache.clone(),
            }]);
            g
        };
        let locked = crate::git::tree_checksum(&tree).unwrap();
        let is = |g: &PackageGraph| g.stored().contains("acme/lib");
        assert!(is(&graph(&locked)));
        assert!(!is(&graph("sha256:0")), "locked to other files");
        let which = |g: &PackageGraph| g.which(&["acme/lib".to_string()].into());
        assert_eq!(which(&graph(&locked)), which(&graph(&locked)));
        assert_ne!(which(&graph(&locked)), which(&graph("sha256:0")));
        let mut newer = graph(&locked);
        newer.packages[1].version = "0.2.0".into();
        assert_ne!(which(&graph(&locked)), which(&newer));
        assert_eq!(graph(&locked).which(&Default::default()), "");
        let mut unlocked = graph(&locked);
        unlocked.fetched.clear();
        assert!(!is(&unlocked));

        std::fs::write(&file, "export const n = 2;\n").unwrap();
        assert!(!is(&graph(&locked)), "edited in place");
        std::fs::write(&file, "export const n = 1;\n").unwrap();
        assert!(is(&graph(&locked)), "as it was");
        let more = lib.join("src/more.velt");
        std::fs::write(&more, "").unwrap();
        assert!(!is(&graph(&locked)), "a file more");
        std::fs::remove_file(&more).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert!(!is(&graph(&locked)), "a file less");
    }

    /// A graph of packages: name, fetched, dependencies.
    fn marked(packages: &[(&str, bool, &[&str])]) -> PackageGraph {
        let root =
            |name: &str| std::env::temp_dir().join(format!("stored-{}", name.replace('/', ".")));
        let mut g = PackageGraph::default();
        for (name, fetched, needs) in packages {
            let needs = needs.iter().map(|n| (n.to_string(), root(n))).collect();
            let p = g.add(name, &root(name), needs);
            p.fetched = *fetched;
        }
        g
    }

    fn stored(packages: &[(&str, bool, &[&str])]) -> Vec<String> {
        marked(packages).stored().into_iter().collect()
    }
}
