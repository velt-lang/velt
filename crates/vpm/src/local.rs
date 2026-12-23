//! The graph of a package whose dependencies are all directories, read from the manifests alone.
//! A compiler without a `velt` to ask ([`velt_toolchain::cli::Cli::find`]) opens packages this way: it is
//! how the first `velt`, itself such a package, is built.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};

use crate::graph::{CBundle, PackageGraph};
use crate::manifest::{AllowedFrom, Dependency, Manifest};
use crate::record::configure;
use crate::relpath;
use crate::workspace::Workspace;

/// The graph of the package rooted at `root` (absolute) for `target`, the root package first.
pub fn graph(root: &Path, target: Option<&str>) -> Result<PackageGraph, String> {
    let root = relpath::normalize(root);
    let mut graph = PackageGraph::default();
    let mut names: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut todo = VecDeque::from([root.clone()]);
    let mut allowed: Vec<String> = vec![];
    while let Some(dir) = todo.pop_front() {
        let manifest = manifest_of(&dir, dir == root)?;
        let name = manifest.package.name.clone();
        match names.get(&name) {
            Some(known) if *known == dir => continue,
            Some(known) => {
                return Err(format!(
                    "two packages are called `{name}`: `{}` and `{}`",
                    known.display(),
                    dir.display()
                ))
            }
            None => names.insert(name.clone(), dir.clone()),
        };
        let mut dependencies = BTreeMap::new();
        for (dependency, spec) in &manifest.dependencies {
            let at = directory_of(&name, dependency, spec, &dir)?;
            todo.push_back(at.clone());
            dependencies.insert(dependency.clone(), at);
        }
        if dir == root {
            allowed = (manifest.allow_native.iter())
                .filter(|a| a.from == AllowedFrom::Root)
                .map(|a| a.name.clone())
                .collect();
            graph.set_allow_native(&root, &allowed);
        } else if manifest.has_native_code() && !allowed.contains(&name) {
            // The compiler refuses `declare c` in such a package, but a C library's code can run
            // without being called. `velt install` refuses it with more words.
            return Err(format!(
                "package `{name}` has native code, which runs with no safety net{}; allow it with `allowNative: [\"{name}\"]` in package.velt",
                unchecked_note(&manifest)
            ));
        }
        let added = graph.add(&name, &dir, dependencies);
        configure(added, &manifest);
        added.c_bundle = built_into(&dir, &manifest, target).map(CBundle::FromSource);
    }
    Ok(graph)
}

/// The manifest of the package in `dir`, a workspace's member with what the workspace says;
/// `root`: the package being opened.
fn manifest_of(dir: &Path, root: bool) -> Result<Manifest, String> {
    if let Some(ws) = Workspace::find(dir)? {
        if let Some(member) = ws.member_at(dir) {
            return Ok(ws.effective_manifest(member));
        }
    }
    if root {
        Manifest::from_dir(dir)
    } else {
        Manifest::from_dependency(dir)
    }
}

/// The C libraries of `manifest` that aren't checked against headers, for the refusal.
fn unchecked_note(manifest: &Manifest) -> String {
    (manifest.c_libraries.iter().flatten())
        .filter(|(_, library)| library.unchecked)
        .map(|(name, _)| {
            format!("; its C library `{name}` is not checked against headers (`unchecked: true`)")
        })
        .collect()
}

/// The directory of `name`'s dependency `dependency`, which is the only kind this can open.
fn directory_of(
    name: &str,
    dependency: &str,
    spec: &Dependency,
    dir: &Path,
) -> Result<PathBuf, String> {
    let path = match spec {
        Dependency::Detailed(d) if d.git.is_none() && d.url.is_none() => d.path.as_deref(),
        _ => None,
    };
    let path = path.ok_or_else(|| {
        format!(
            "dependency `{dependency}` of `{name}` is not a directory, and this compiler has no `velt` to fetch it with (run `velt`, or name one in ${})",
            velt_toolchain::cli::CLI_VAR
        )
    })?;
    Ok(relpath::normalize(&dir.join(path)))
}

/// Where the C sources of the package in `dir` are built for `target`: in the package itself,
/// also when `dir` is a link to it.
fn built_into(dir: &Path, manifest: &Manifest, target: Option<&str>) -> Option<PathBuf> {
    let target = target?;
    if !manifest.has_c_sources() || velt_toolchain::zig::build_target(target).is_none() {
        return None;
    }
    let real = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    Some(real.join("target").join("velt-native").join(target))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(root: &Path, dir: &str, name: &str, dependencies: &str) -> PathBuf {
        let dir = root.join(dir);
        std::fs::create_dir_all(&dir).unwrap();
        let text = format!(
            "export const pkg: Package = {{ name: \"{name}\", version: \"1.0.0\", dependencies: {{ {dependencies} }} }};"
        );
        std::fs::write(dir.join("package.velt"), text).unwrap();
        relpath::normalize(&dir)
    }

    #[test]
    fn directories_are_followed_once_and_the_root_is_first() {
        let tmp = tempfile::tempdir().unwrap();
        let app = package(
            tmp.path(),
            "app",
            "app",
            "a: { path: \"../a\" }, b: { path: \"../b\" }",
        );
        let a = package(tmp.path(), "a", "a", "b: { path: \"../b\" }");
        let b = package(tmp.path(), "b", "b", "");
        let graph = graph(&app, None).unwrap();
        let names: Vec<&str> = graph.packages().iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["app", "a", "b"]);
        assert_eq!(graph.packages()[0].dependencies["a"], a);
        assert_eq!(graph.packages()[1].dependencies["b"], b);
    }

    #[test]
    fn a_dependency_from_elsewhere_needs_velt() {
        let tmp = tempfile::tempdir().unwrap();
        let app = package(tmp.path(), "app", "app", "json: \"1.2\"");
        let err = graph(&app, None).unwrap_err();
        assert!(err.contains("`json` of `app`"), "{err}");
        assert!(err.contains("$VELT_CLI"), "{err}");
    }

    #[test]
    fn native_code_needs_the_root_s_permission() {
        let tmp = tempfile::tempdir().unwrap();
        let native = package(tmp.path(), "n", "n", "");
        let text = "export const pkg: Package = { name: \"n\", version: \"1.0.0\", native: { c: { x: { sources: [\"native/x.c\"], unchecked: true } } } };";
        std::fs::write(native.join("package.velt"), text).unwrap();
        let app = |allow: &str| {
            package(
                tmp.path(),
                "app",
                "app",
                &format!("n: {{ path: \"../n\" }} }}, allowNative: [{allow}], imports: {{"),
            )
        };
        let err = graph(&app(""), None).unwrap_err();
        assert!(err.contains("package `n` has native code"), "{err}");
        assert!(err.contains("C library `x` is not checked"), "{err}");
        // Allowed from a repository is not allowed from a directory.
        let git = "{ name: \"n\", git: \"https://example.com/n\" }";
        assert!(graph(&app(git), None).is_err());
        graph(&app("\"n\""), None).unwrap();
    }

    #[test]
    fn two_directories_with_one_name_are_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        let app = package(
            tmp.path(),
            "app",
            "app",
            "a: { path: \"../a\" }, b: { path: \"../b\" }",
        );
        package(tmp.path(), "a", "a", "c: { path: \"../c1\" }");
        package(tmp.path(), "b", "b", "c: { path: \"../c2\" }");
        package(tmp.path(), "c1", "c", "");
        package(tmp.path(), "c2", "c", "");
        let err = graph(&app, None).unwrap_err();
        assert!(err.contains("two packages are called `c`"), "{err}");
    }
}
