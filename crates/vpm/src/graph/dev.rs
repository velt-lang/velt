//! What of a package is for itself alone, its `devDependencies`, and what it gives to others
//! (docs/internals/contracts/manifest.md "`devDependencies`").

use std::path::{Path, PathBuf};

use super::{canonical, not_provided, PackageGraph};
use crate::manifest::{prefixes, SRC_DIR};
use crate::sources;

impl PackageGraph {
    /// The error for the import `spec` of `importer`, which nothing provides: [`not_provided`], or
    /// that it is a dev dependency of a package that isn't the one being built.
    pub fn not_provided_to(&self, importer: &Path, spec: &str) -> String {
        let package = self.enclosing_package(importer);
        let named = package.and_then(|p| {
            let dev = |name: &&str| p.dev_dependencies.contains(*name);
            Some((&p.name, prefixes(spec).find(dev)?))
        });
        // What `velt publish` made of a package has its tests under `src/`, and not what they need.
        let file = importer.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let published = sources::is_test_file(file)
            && package.is_some_and(|p| {
                p.dev_dependencies.is_empty()
                    && canonical(importer).starts_with(p.key.join(SRC_DIR))
            });
        match named {
            None if published => format!(
                "{}; a package from a registry comes without its dev dependencies, so its tests that use one don't run there",
                not_provided(spec)
            ),
            Some((package, name)) => format!(
                "`{name}` is a dev dependency of `{package}`, which only `{package}` itself is built with: what others import of `{package}` can use its `dependencies` alone"
            ),
            None => not_provided(spec),
        }
    }

    /// The dev dependency of `importer`'s package that the import `spec` is of, if it is of one.
    pub fn dev_dependency(&self, importer: &Path, spec: &str) -> Option<String> {
        if self.packages.iter().all(|p| p.dev_dependencies.is_empty()) {
            return None;
        }
        let package = self.enclosing_package(importer)?;
        let npm = || crate::npm::split_specifier(spec).map(|(name, _)| name.to_string());
        // One it doesn't get is another error ([`Self::not_provided_to`]).
        let name = (self.declared(importer, spec))
            .or_else(|| npm().filter(|name| package.npm.contains_key(name)))?;
        package.dev_dependencies.contains(&name).then_some(name)
    }

    /// Whether `file` is one that its package gives to others, or its program: a module under `src/`,
    /// which they import by its path, or the `entry`. Test files are neither
    /// ([`sources::is_test_file`]).
    pub fn is_exported(&self, file: &Path) -> bool {
        let file = canonical(file);
        let name = file.file_name().and_then(|n| n.to_str()).unwrap_or("");
        self.innermost(&file).is_some_and(|p| {
            let entry: PathBuf = (Path::new(&p.entry).components())
                .filter(|c| !matches!(c, std::path::Component::CurDir))
                .collect();
            file == p.key.join(entry)
                || !sources::is_test_file(name) && sources::in_folder(&p.key.join(SRC_DIR), &file)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn a_package_exports_its_sources_and_its_entry() {
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path().join("app");
        for dir in ["src/deep/target", "tests", "bin", "src/nested/src"] {
            std::fs::create_dir_all(app.join(dir)).unwrap();
        }
        std::fs::write(app.join("src/nested/package.velt"), "").unwrap();
        let mut g = PackageGraph::default();
        let added = g.add("app", &app, BTreeMap::new());
        added.entry = "./bin/app.velt".to_string();
        let exported = |file: &str| g.is_exported(&app.join(file));
        for file in [
            "src/lib.velt",
            "src/deep/a.ts",
            "src/main.velt",
            "bin/app.velt",
        ] {
            assert!(exported(file), "{file}");
        }
        for file in [
            "tests/a.velt",
            "bin/other.velt",
            "src/a.test.velt",
            "src/deep/a.test.tsx",
            "src/deep/target/a.velt",
            "src/nested/src/lib.velt",
            "src/a.md",
        ] {
            assert!(!exported(file), "{file}");
        }
        assert!(!g.is_exported(&tmp.path().join("src/lib.velt")));
    }

    #[test]
    fn a_dev_dependency_is_found_by_its_longest_name() {
        let mut g = PackageGraph::default();
        let dep = |name: &str| (name.to_string(), PathBuf::from("/x").join(name));
        let deps = BTreeMap::from([dep("acme/web"), dep("acme/web/kit"), dep("json")]);
        let added = g.add("app", Path::new("/app"), deps);
        added.dev_dependencies = ["acme/web/kit", "@acme/npm"].map(String::from).into();
        added.npm = BTreeMap::from([dep("@acme/npm")]);
        let of = |spec: &str| g.dev_dependency(Path::new("/app/src/a.velt"), spec);
        assert_eq!(of("acme/web/kit/page").as_deref(), Some("acme/web/kit"));
        assert_eq!(of("acme/web/page"), None);
        assert_eq!(of("json"), None);
        assert_eq!(of("@acme/npm/sub").as_deref(), Some("@acme/npm"));
        assert_eq!(of("./json"), None);
        let error = g.not_provided_to(Path::new("/app/src/a.velt"), "@acme/npm/x");
        assert!(
            error.starts_with("`@acme/npm` is a dev dependency of `app`"),
            "{error}"
        );
    }
}
