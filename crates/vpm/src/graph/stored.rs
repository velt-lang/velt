//! Which packages of a graph may be checked with std, in its unit (`crate::with_std`).

use std::path::Path;

use super::{canonical, PackageGraph};

impl PackageGraph {
    /// The names of the packages that may be checked with std, in its unit, before the program: the
    /// official ones (`velt/…`, a root only we publish under) in the version that was tested so
    /// (`crate::with_std`), from the package store (their files stay as the lock has them), whose
    /// dependencies all are such packages. A git checkout is named by whoever wrote it, so it is
    /// none; neither is a workspace member, a path dependency, a link, or what depends on one. Told
    /// by the graph alone, before a file is loaded. A name two packages have is left out.
    pub fn stored(&self) -> std::collections::BTreeSet<String> {
        let mut is: Vec<bool> = (self.packages.iter())
            .map(|p| p.tested_with_std && p.fetched && !p.checkout && p.name.starts_with("velt/"))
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

    /// None of another root, nor a git checkout named like ours, and one of ours that isn't tested, or
    /// that depends on one that isn't, stays out.
    #[test]
    fn only_official_packages_that_were_tested_are_checked_with_std() {
        let others = stored(&[
            ("app", false, &["acme/velt", "velts/a", "http", "velt/a"]),
            ("acme/velt", true, &[]),
            ("velts/a", true, &[]),
            ("http", true, &[]),
            ("velt/uses-other", true, &["http"]),
            ("velt/a", true, &[]),
        ]);
        assert_eq!(others, ["velt/a"]);
        let mut g = marked(&[
            ("velt/a", true, &[]),
            ("velt/b", true, &["velt/a"]),
            ("velt/c", true, &[]),
            ("velt/d", true, &[]),
        ]);
        g.packages[0].tested_with_std = false;
        g.packages[3].checkout = true;
        assert_eq!(g.stored().into_iter().collect::<Vec<_>>(), ["velt/c"]);
    }

    /// A path dependency with a listed name and version is checked with the program: its files can
    /// be edited, and anybody can call one so. So is the same from a git repository.
    #[test]
    fn a_path_package_named_as_a_listed_one_stays_out() {
        let tmp = tempfile::tempdir().unwrap();
        let (app, server) = (tmp.path().join("app"), tmp.path().join("server"));
        let write = |dir: &Path, fields: &str| {
            std::fs::create_dir_all(dir).unwrap();
            let text = format!("export const pkg: Package = {{ {fields} }};\n");
            std::fs::write(dir.join(crate::manifest::MANIFEST_FILE), text).unwrap();
        };
        let listed = "name: \"velt/net/http/server\", version: \"0.1.0\"";
        write(&server, listed);
        let needs = "dependencies: { \"velt/net/http/server\": { path: \"../server\" } }";
        write(&app, &format!("name: \"app\", version: \"1.0.0\", {needs}"));
        let mut g = crate::local::graph(&app, None).unwrap();
        let at = (g.packages.iter()).position(|p| p.name == "velt/net/http/server");
        let at = at.expect("the package is in the graph");
        assert!(g.packages[at].tested_with_std && g.stored().is_empty());
        (g.packages[at].fetched, g.packages[at].checkout) = (true, true);
        assert!(g.stored().is_empty());
        // From a registry it is the package that was tested.
        g.packages[at].checkout = false;
        assert_eq!(g.stored().len(), 1);
    }

    /// A graph of packages that all count as tested: name, fetched, dependencies.
    fn marked(packages: &[(&str, bool, &[&str])]) -> PackageGraph {
        let root =
            |name: &str| std::env::temp_dir().join(format!("stored-{}", name.replace('/', ".")));
        let mut g = PackageGraph::default();
        for (name, fetched, needs) in packages {
            let needs = needs.iter().map(|n| (n.to_string(), root(n))).collect();
            let p = g.add(name, &root(name), needs);
            (p.fetched, p.tested_with_std) = (*fetched, true);
        }
        g
    }

    fn stored(packages: &[(&str, bool, &[&str])]) -> Vec<String> {
        marked(packages).stored().into_iter().collect()
    }
}
