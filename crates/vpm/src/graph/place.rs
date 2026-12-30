//! Which package a file is in, and its path there: a name for the file that is the same on every
//! machine.

use std::path::Path;

use super::{canonical, GraphPackage, PackageGraph};

/// What a file is in ([`PackageGraph::place_of`]).
#[derive(Clone, Copy, Debug)]
pub enum Placed<'a> {
    /// A package of the graph.
    Package(&'a GraphPackage),
    /// The npm package of this name.
    Npm(&'a str),
}

/// The parts of `path`, a relative one, with `/` between them.
fn slashed(path: &Path) -> String {
    let parts = path.components().map(|c| c.as_os_str().to_string_lossy());
    parts.collect::<Vec<_>>().join("/")
}

impl Placed<'_> {
    /// What the file at `rest` in it is called ([`PackageGraph::name_of`]).
    pub fn name(&self, rest: &str) -> String {
        match self {
            Placed::Package(p) if p.fetched => format!("{}-{}/{rest}", p.name, p.version),
            Placed::Package(p) => format!("{}/{rest}", p.name),
            Placed::Npm(name) => format!("{name}/{rest}"),
        }
    }

    /// Is it one that was fetched, so in the user's cache and the same for each checkout?
    pub fn is_fetched(&self) -> bool {
        match self {
            Placed::Package(p) => p.fetched,
            Placed::Npm(_) => true,
        }
    }
}

impl PackageGraph {
    /// The package `file` is in, and the file's path in it with `/` on every system
    /// (`src/lib.velt`). One in an npm package that a package's git dependencies provide has that
    /// package's name, and no package.
    pub fn place_of(&self, file: &Path) -> Option<(Placed<'_>, String)> {
        // As the graph spells its roots, a file of a loaded package is below one: nothing is asked
        // of the disk then.
        let found = self.place_below(file);
        found.or_else(|| self.place_below(&canonical(file)))
    }

    /// What a file is called wherever its packages are on disk: `picky-0.1.0/src/lib.velt` in a fetched
    /// package, `levels/src/lib.velt` in another, the program's own too. `None`: it is in no package.
    pub fn name_of(&self, file: &Path) -> Option<String> {
        let (at, rest) = self.place_of(file)?;
        Some(at.name(&rest))
    }

    fn place_below(&self, file: &Path) -> Option<(Placed<'_>, String)> {
        let packages = self.packages.iter().flat_map(|p| {
            let npm = (p.npm.iter()).map(|(name, dir)| (Placed::Npm(name), dir.as_path()));
            let own = [&p.root, &p.key].map(|dir| (Placed::Package(p), dir.as_path()));
            own.into_iter().chain(npm)
        });
        packages
            .filter_map(|(at, dir)| Some((at, file.strip_prefix(dir).ok()?)))
            .min_by_key(|(_, rest)| rest.components().count())
            .map(|(at, rest)| (at, slashed(rest)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn said(graph: &PackageGraph, file: &Path) -> Option<String> {
        let (at, rest) = graph.place_of(file)?;
        let name = match at {
            Placed::Package(p) => &p.name,
            Placed::Npm(name) => name,
        };
        Some(format!("{name}: {rest}"))
    }

    #[test]
    fn a_file_is_placed_in_the_innermost_package() {
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path().join("app");
        let (inner, npm) = (app.join("libs").join("inner"), app.join("libs/inner/npm/x"));
        std::fs::create_dir_all(npm.join("src")).unwrap();
        let mut graph = PackageGraph::default();
        graph.add("app", &app, BTreeMap::new());
        graph.add("inner", &inner, BTreeMap::new()).npm =
            BTreeMap::from([("@a/x".to_string(), npm.clone())]);
        let at = |file: &Path| said(&graph, file);
        assert_eq!(
            at(&app.join("src/main.velt")).unwrap(),
            "app: src/main.velt"
        );
        assert_eq!(
            at(&inner.join("src/lib.velt")).unwrap(),
            "inner: src/lib.velt"
        );
        assert_eq!(at(&npm.join("src/i.ts")).unwrap(), "@a/x: src/i.ts");
        assert_eq!(at(&tmp.path().join("other.velt")), None);
        let name = graph.name_of(&inner.join("src/lib.velt"));
        assert_eq!(name.unwrap(), "inner/src/lib.velt");
        let mut fetched = graph.clone();
        let package = fetched.packages.iter_mut().find(|p| p.name == "inner");
        let package = package.unwrap();
        (package.fetched, package.version) = (true, "0.1.0".into());
        let name = fetched.name_of(&inner.join("src/lib.velt"));
        assert_eq!(name.unwrap(), "inner-0.1.0/src/lib.velt");
        // Spelled another way than the package's root, it is found by where it is.
        let spelled = app.join("src").join("..").join("libs").join("inner/a.velt");
        assert_eq!(at(&inner.join("a.velt")).unwrap(), "inner: a.velt");
        assert_eq!(at(&canonical(&spelled)).unwrap(), "inner: a.velt");
        #[cfg(unix)]
        {
            let link = tmp.path().join("link");
            std::os::unix::fs::symlink(&inner, &link).unwrap();
            assert_eq!(at(&link.join("a.velt")).unwrap(), "inner: a.velt");
        }
    }
}
