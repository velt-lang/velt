//! Which packages of a graph have fixed contents: a debug build or a check may have them checked with
//! std, in std's unit, before the program that uses them (velt_sema `units::at`, #7066).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::{canonical, GraphPackage, PackageGraph};
use crate::tree_stamp::TreeKind;

/// Why a package is checked with the program.
const EDITED: &str = "its files can be edited";
const CHANGED: &str = "a file of it is not as velt.lock.json has it";
const TWICE: &str = "the program has two packages of its name";
const NEEDS: &str = "a package it depends on is checked with the program";
const REFUSED: &str = "std's unit can't have it";

impl PackageGraph {
    /// The names of the packages that may be checked with std, in its unit, before the program: every one
    /// that was fetched, from a registry or a git repository, whose files are as the lock has them
    /// ([`Self::is_as_locked`]), and whose dependencies all are such packages.
    ///
    /// None is another workspace member, path dependency or link, or what depends on one: an edit would
    /// have the unit made again. Nor a name two packages have, as when two versions of one are there.
    ///
    /// Who made a package plays no part, and what it calls itself or its version doesn't either: the unit
    /// is kept under the code the check gets (velt_sema `units::disk`), so other code under the same
    /// version has another unit, and a file changed after this looked at it is that code.
    ///
    /// Nor one of `refused`, by name: those found to be nothing for a unit, for what their code does.
    pub fn stored(&self, refused: &BTreeSet<String>) -> BTreeSet<String> {
        let kept_out = self.kept_out(refused);
        (self.packages.iter().zip(kept_out))
            .filter(|(_, why)| why.is_none())
            .map(|(p, _)| p.name.clone())
            .collect()
    }

    /// The packages that the program depends on and that are checked with it, each with why.
    pub fn said_kept_out(&self, refused: &BTreeSet<String>) -> Vec<(&str, &'static str)> {
        let all = self.packages.iter().zip(self.kept_out(refused));
        // The first is the program's own.
        (all.skip(1))
            .filter_map(|(p, why)| Some((p.name.as_str(), why?)))
            .collect()
    }

    /// The fetched packages by name, each with what tells its contents: the lock's checksum of the tree
    /// it is in, and its directory there. Whether its files still are those is not looked at.
    pub fn fixed_contents(&self) -> BTreeMap<String, String> {
        let tree_of = |p: &GraphPackage| {
            (self.fetched.iter())
                .filter(|tree| tree.kind != TreeKind::Native)
                .find_map(|tree| {
                    let below = p.key.strip_prefix(canonical(&tree.dir)).ok()?;
                    let below = below.to_string_lossy().replace('\\', "/");
                    Some(format!("{} {below}", tree.checksum))
                })
        };
        (self.packages.iter().filter(|p| p.fetched))
            .filter_map(|p| Some((p.name.clone(), tree_of(p)?)))
            .collect()
    }

    /// Package `name` with all it depends on, by name.
    pub fn with_dependencies(&self, name: &str) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        let mut left: Vec<&GraphPackage> =
            self.packages.iter().filter(|p| p.name == name).collect();
        while let Some(p) = left.pop() {
            if out.insert(p.name.clone()) {
                let needs = p.dependencies.values();
                left.extend(
                    needs.flat_map(|root| self.packages.iter().filter(move |q| q.root == *root)),
                );
            }
        }
        out
    }

    /// Why each package isn't one of [`Self::stored`].
    fn kept_out(&self, refused: &BTreeSet<String>) -> Vec<Option<&'static str>> {
        let named = |name: &str| self.packages.iter().filter(|p| p.name == name).count();
        let mut why: Vec<Option<&str>> = (self.packages.iter())
            .map(|p| match () {
                _ if !p.fetched => Some(EDITED),
                _ if named(&p.name) > 1 => Some(TWICE),
                _ if refused.contains(&p.name) => Some(REFUSED),
                _ if p.checkout && !self.is_as_locked(p) => Some(CHANGED),
                _ => None,
            })
            .collect();
        let at = |root: &Path| {
            (self.packages.iter()).position(|p| p.root == root || p.key == canonical(root))
        };
        let needs: Vec<Vec<Option<usize>>> = (self.packages.iter())
            .map(|p| p.dependencies.values().map(|root| at(root)).collect())
            .collect();
        loop {
            let before = why.clone();
            for (why, needs) in why.iter_mut().zip(&needs) {
                let all = (needs.iter()).all(|n| n.is_some_and(|n| before[n].is_none()));
                if why.is_none() && !all {
                    *why = Some(NEEDS);
                }
            }
            if why == before {
                return why;
            }
        }
    }

    /// Is the git checkout that has `package` in the lock, and each of its files as when the lock's
    /// checksum was made ([`crate::tree_stamp::Fetched::verify`])? One edited in place is checked with
    /// the program, or refused. (A registry's package was read, and compared with the lock, when the
    /// project was opened.)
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

    /// Whose a package is plays no part. One of two versions stays out, and so does what depends on it, or
    /// it would import a module of the program; and a git checkout the lock doesn't have. Why is said.
    #[test]
    fn each_package_that_stays_out_is_said_with_why() {
        let mut g = marked(&[
            ("app", false, &[]),
            ("theirs", true, &[]),
            ("twice", true, &[]),
            ("needs-twice", true, &["twice"]),
            ("checkout", true, &[]),
            ("local", false, &[]),
        ]);
        g.packages[4].checkout = true;
        let elsewhere = std::env::temp_dir().join("stored-another-twice");
        g.add("twice", &elsewhere, Default::default()).fetched = true;
        assert_eq!(g.stored(&none()).iter().collect::<Vec<_>>(), ["theirs"]);
        let said = [
            ("twice", TWICE),
            ("needs-twice", NEEDS),
            ("checkout", CHANGED),
            ("local", EDITED),
            ("twice", TWICE),
        ];
        assert_eq!(g.said_kept_out(&none()), said);
    }

    /// A package from a git repository, whose tree the lock has with a checksum: checked with std while
    /// each file is as it was, and not once one is edited in place, added or removed, nor when the lock
    /// has another checksum.
    #[test]
    fn a_locked_checkout_is_stored_until_a_file_of_it_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let (tree, cache) = (tmp.path().join("git/tree"), tmp.path().join("cache"));
        let server = tree.join("packages/server");
        std::fs::create_dir_all(server.join("src")).unwrap();
        let file = server.join("src/lib.velt");
        std::fs::write(&file, "export const n = 1;\n").unwrap();
        let graph = |checksum: &str| {
            let mut g = marked(&[("app", false, &[]), ("server", true, &[])]);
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
        let is = |g: &PackageGraph| g.stored(&none()).contains("server");
        assert!(is(&graph(&locked)));
        assert!(!is(&graph("sha256:0")), "locked to other files");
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

    /// One that the unit was found not to take, and what depends on it: the others are still taken.
    #[test]
    fn a_refused_package_leaves_the_others_in() {
        let g = marked(&[
            ("app", false, &["a", "b", "c"]),
            ("a", true, &[]),
            ("b", true, &["a"]),
            ("c", true, &["d"]),
            ("d", true, &[]),
        ]);
        let refused = BTreeSet::from(["d".to_string()]);
        assert_eq!(g.stored(&refused).iter().collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(g.said_kept_out(&refused), [("c", NEEDS), ("d", REFUSED)]);
        let of = |name| g.with_dependencies(name).into_iter().collect::<Vec<_>>();
        assert_eq!(
            (of("b"), of("d")),
            (vec!["a".into(), "b".into()], vec!["d".to_string()])
        );
    }

    fn none() -> BTreeSet<String> {
        BTreeSet::new()
    }

    /// A graph of packages: name, fetched, dependencies.
    fn marked(packages: &[(&str, bool, &[&str])]) -> PackageGraph {
        let root =
            |name: &str| std::env::temp_dir().join(format!("stored-{}", name.replace('/', ".")));
        let mut g = PackageGraph::default();
        for (name, fetched, needs) in packages {
            let needs = needs.iter().map(|n| (n.to_string(), root(n))).collect();
            g.add(name, &root(name), needs).fetched = *fetched;
        }
        g
    }

    fn stored(packages: &[(&str, bool, &[&str])]) -> Vec<String> {
        marked(packages).stored(&none()).into_iter().collect()
    }
}
