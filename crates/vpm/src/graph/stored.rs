//! Which packages of a graph may be checked with std, in its unit (`crate::with_std`).

use std::path::Path;

use super::{canonical, GraphPackage, PackageGraph};
use crate::tree_stamp::TreeKind;
use crate::with_std::WithStd;

impl PackageGraph {
    /// The names of the packages that may be checked with std, in its unit, before the program: those
    /// that were tested so, in the version and from where they were (`crate::with_std`), whose files
    /// stay as the lock has them ([`Self::is_as_locked`]), and whose dependencies all are such
    /// packages.
    ///
    /// None is a workspace member, a path dependency, a link, or what depends on one. A name two
    /// packages have is left out. Told before a file is loaded.
    pub fn stored(&self) -> std::collections::BTreeSet<String> {
        let mut is: Vec<bool> = (self.packages.iter())
            .map(|p| {
                let tested = p.with_std == WithStd::Tested && p.fetched;
                tested && (!p.checkout || self.is_as_locked(p))
            })
            .collect();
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

    /// Why a package that has the name of a tested one is checked with the program: its name, and what
    /// is said of it. Of `stored`, the answer of [`Self::stored`].
    pub fn kept_out(
        &self,
        stored: &std::collections::BTreeSet<String>,
    ) -> Vec<(&str, &'static str)> {
        (self.packages.iter())
            .filter_map(|p| match p.with_std {
                WithStd::Refused(why) => Some((p.name.as_str(), why)),
                WithStd::Tested if !stored.contains(&p.name) => Some((
                    p.name.as_str(),
                    "a file of it was changed, or it depends on a package that was not tested",
                )),
                _ => None,
            })
            .collect()
    }

    /// The modules of tested packages, by package and path in its `src/`, that a check which may start
    /// from a unit with them loads whatever the program imports (`crate::with_std`); with `all`
    /// of packages of such a name from anywhere.
    pub fn modules_with_std(&self, all: bool) -> Vec<(String, &'static str)> {
        (self.packages.iter())
            .filter(|p| all || p.with_std == WithStd::Tested)
            .flat_map(|p| {
                let modules = crate::with_std::modules(&p.name).iter();
                modules.map(|m| (p.name.clone(), *m))
            })
            .collect()
    }

    /// Is the git checkout that has `package` in the lock, and each of its files as when the lock's
    /// checksum was made ([`crate::tree_stamp::Fetched::verify`])? One edited in place is checked with
    /// the program, or refused.
    fn is_as_locked(&self, package: &GraphPackage) -> bool {
        (self.fetched.iter())
            .filter(|tree| tree.kind == TreeKind::Tree)
            .find(|tree| package.key.starts_with(canonical(&tree.dir)))
            .is_some_and(|tree| tree.verify().is_ok())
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

    /// One that isn't tested, or that depends on one that isn't, stays out, and so does a git
    /// checkout the lock doesn't have. Why is said of those with a tested one's name.
    #[test]
    fn only_packages_that_were_tested_are_checked_with_std() {
        let mut g = marked(&[
            ("velt/a", true, &[]),
            ("velt/b", true, &["velt/a"]),
            ("velt/c", true, &[]),
            ("velt/d", true, &[]),
            ("velt/e", true, &[]),
        ]);
        g.packages[0].with_std = WithStd::Unlisted;
        g.packages[3].checkout = true;
        g.packages[4].with_std = WithStd::Refused("why");
        let stored = g.stored();
        assert_eq!(stored.iter().collect::<Vec<_>>(), ["velt/c"]);
        let out = g.kept_out(&stored);
        let names: Vec<&str> = out.iter().map(|o| o.0).collect();
        assert_eq!(names, ["velt/b", "velt/d", "velt/e"]);
        assert_eq!(out[2].1, "why");
    }

    /// A listed package from a git repository, whose tree the lock has with a checksum: checked with
    /// std while each file is as it was, and not once one is edited in place, added or removed, nor
    /// when the lock has another checksum. One that isn't listed never is.
    #[test]
    fn a_locked_checkout_is_stored_until_a_file_of_it_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let (tree, cache) = (tmp.path().join("git/tree"), tmp.path().join("cache"));
        let server = tree.join("packages/server");
        std::fs::create_dir_all(server.join("src")).unwrap();
        let file = server.join("src/lib.velt");
        std::fs::write(&file, "export const n = 1;\n").unwrap();
        let graph = |checksum: &str| {
            let mut g = marked(&[("app", false, &[]), ("http-server", true, &[])]);
            let mut p = g.packages.pop().unwrap();
            (p.root, p.key, p.checkout) = (server.clone(), canonical(&server), true);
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
        let is = |g: &PackageGraph| g.stored().contains("http-server");
        assert!(is(&graph(&locked)));
        assert!(!is(&graph("sha256:0")), "locked to other files");
        let mut unlisted = graph(&locked);
        unlisted.packages[1].with_std = WithStd::Unlisted;
        assert!(!is(&unlisted));
        let mut unlocked = graph(&locked);
        unlocked.fetched.clear();
        assert!(!is(&unlocked));

        std::fs::write(&file, "export const n = 2;\n").unwrap();
        assert!(!is(&graph(&locked)), "edited in place");
        std::fs::write(&file, "export const n = 1;\n").unwrap();
        assert!(is(&graph(&locked)), "as it was");
        let more = server.join("src/more.velt");
        std::fs::write(&more, "").unwrap();
        assert!(!is(&graph(&locked)), "a file more");
        std::fs::remove_file(&more).unwrap();
        std::fs::remove_file(&file).unwrap();
        assert!(!is(&graph(&locked)), "a file less");
    }

    /// A graph of packages that all count as tested: name, fetched, dependencies.
    fn marked(packages: &[(&str, bool, &[&str])]) -> PackageGraph {
        let root =
            |name: &str| std::env::temp_dir().join(format!("stored-{}", name.replace('/', ".")));
        let mut g = PackageGraph::default();
        for (name, fetched, needs) in packages {
            let needs = needs.iter().map(|n| (n.to_string(), root(n))).collect();
            let p = g.add(name, &root(name), needs);
            (p.fetched, p.with_std) = (*fetched, WithStd::Tested);
        }
        g
    }

    fn stored(packages: &[(&str, bool, &[&str])]) -> Vec<String> {
        marked(packages).stored().into_iter().collect()
    }
}
