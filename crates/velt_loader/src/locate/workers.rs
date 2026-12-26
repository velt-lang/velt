//! Each module's worker class (#5224, `velt_sema::WorkerClass`): where its state lives once a
//! value is installed on the workers, from the root package's `workers` (package.velt).
//!
//! The program's own modules are the app's, checked; a module listed in `workers.process` or
//! `workers.perWorker` (by its path from the package root) takes that class. std, a dependency
//! and an npm package keep a copy per worker unchecked, unless `workers.checked` names the
//! dependency.

use std::path::{Component, Path};

use velt_sema::WorkerClass;

use crate::locate::{Origin, PackageResolver};

/// The class of the module loaded from `file` (of `origin`).
pub(crate) fn class(
    packages: Option<&dyn PackageResolver>,
    file: &Path,
    origin: &Origin,
) -> WorkerClass {
    let workers = packages.and_then(|p| p.workers());
    let npm = file
        .components()
        .any(|c| c == Component::Normal("node_modules".as_ref()));
    match origin {
        Origin::Std(_) => WorkerClass::Package,
        Origin::Package { name, .. } => match &workers {
            Some((_, w)) if !npm && w.checked.iter().any(|c| c == name) => WorkerClass::App,
            _ => WorkerClass::Package,
        },
        Origin::Root(_) if npm => WorkerClass::Package,
        Origin::Root(_) => {
            let Some((root, w)) = &workers else {
                return WorkerClass::App;
            };
            let Some(rel) = relative(file, root) else {
                return WorkerClass::App;
            };
            let listed = |list: &[String]| list.iter().any(|p| p.to_lowercase() == rel);
            if listed(&w.process) {
                WorkerClass::Process
            } else if listed(&w.per_worker) {
                WorkerClass::PerWorker
            } else {
                WorkerClass::App
            }
        }
    }
}

/// `file` relative to directory `root`, `/`-separated and lowercased (as `workers` entries are
/// compared), when it is inside it.
fn relative(file: &Path, root: &Path) -> Option<String> {
    let canonical = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let (file, root) = (canonical(file), canonical(root));
    let rest = file.strip_prefix(&root).ok()?;
    let parts: Vec<String> = rest
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
        .collect();
    Some(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A package graph whose root package at `/app` has `workers`.
    struct Root(vpm::WorkersConfig);

    impl PackageResolver for Root {
        fn dependency_root(&self, _: &Path, name: &str) -> Result<PathBuf, String> {
            Err(format!("{name}: not a dependency"))
        }

        fn workers(&self) -> Option<(PathBuf, vpm::WorkersConfig)> {
            Some((PathBuf::from("/app"), self.0.clone()))
        }
    }

    #[test]
    fn modules_take_the_class_the_root_package_gives_them() {
        let graph = Root(vpm::WorkersConfig {
            process: vec!["src/store.ts".into()],
            per_worker: vec!["src/Cache.velt".into()],
            checked: vec!["ui".into()],
        });
        let packages: Option<&dyn PackageResolver> = Some(&graph);
        let root = Origin::Root(PathBuf::from("/app/src"));
        let at = |f: &str, o: &Origin| class(packages, Path::new(f), o);
        assert_eq!(at("/app/src/store.ts", &root), WorkerClass::Process);
        assert_eq!(at("/app/src/cache.velt", &root), WorkerClass::PerWorker);
        assert_eq!(at("/app/src/main.velt", &root), WorkerClass::App);
        assert_eq!(
            at("/app/node_modules/x/index.js", &root),
            WorkerClass::Package
        );
        let dep = |name: &str| Origin::Package {
            name: name.into(),
            src: PathBuf::from("/deps/src"),
        };
        assert_eq!(at("/deps/src/lib.velt", &dep("ui")), WorkerClass::App);
        assert_eq!(at("/deps/src/lib.velt", &dep("db")), WorkerClass::Package);
        let std = Origin::Std(PathBuf::from("/std"));
        assert_eq!(at("/std/fs/index.velt", &std), WorkerClass::Package);
        // Without a package graph, or a `workers` field: the program's modules are the app's.
        assert_eq!(
            class(None, Path::new("/app/src/store.ts"), &root),
            WorkerClass::App
        );
    }
}
