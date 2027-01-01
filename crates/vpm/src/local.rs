//! The graph of a package whose dependencies are all directories, read from the manifests alone.
//! A compiler without a `velt` to ask ([`velt_toolchain::cli::Cli::find`]) opens packages this way: it is
//! how the first `velt`, itself such a package, is built.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};

use crate::graph::{CBundle, PackageGraph};
use crate::manifest::{AllowedFrom, Dependency, Manifest};
use crate::record::configure;
use crate::relpath;
use crate::with_std;
use crate::workspace::{self, Workspace};

/// The graph of the package rooted at `root` (absolute) for `target`, the root package first.
pub fn graph(root: &Path, target: Option<&str>) -> Result<PackageGraph, String> {
    let root = relpath::normalize(root);
    let mut graph = PackageGraph::default();
    let mut names: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut todo = VecDeque::from([root.clone()]);
    // By where links lead, each directory as it was first named: a linked package is one package.
    let mut named = BTreeMap::from([(real(&root), root.clone())]);
    let mut allowed: Vec<String> = vec![];
    let mut entries: Vec<String> = vec![];
    let mut refused: Vec<(String, String)> = vec![];
    while let Some(dir) = todo.pop_front() {
        let manifest = manifest_of(&dir, &root)?;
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
        let base = manifest_base(&dir, &root);
        let mut dependencies = BTreeMap::new();
        // The root's tests and tools are built here; nobody else's are.
        let dev = (manifest.dev_dependencies.iter()).filter(|_| dir == root);
        for (dependency, spec) in manifest.dependencies.iter().chain(dev) {
            let at = directory_of(&name, dependency, spec, &base)?;
            let at = named.entry(real(&at)).or_insert(at).clone();
            todo.push_back(at.clone());
            dependencies.insert(dependency.clone(), at);
        }
        if dir == root {
            entries = (manifest.allow_native.iter().map(|a| a.to_source())).collect();
            allowed = (manifest.allow_native.iter())
                .filter(|a| a.from == AllowedFrom::Root)
                .map(|a| a.name.clone())
                .collect();
            graph.set_allow_native(&root, &allowed);
        } else if manifest.has_native_code() && !allowed.contains(&name) {
            // The compiler refuses `declare c` in such a package, but a C library's code can run
            // without being called. `velt install` refuses it with more words.
            refused.push((name.clone(), unchecked_note(&manifest)));
        }
        let added = graph.add(&name, &dir, dependencies);
        configure(added, &manifest);
        added.with_std = with_std::tested(&name, &manifest.package.version, None, "");
        added.c_bundle = built_into(&dir, &manifest, target).map(CBundle::FromSource);
    }
    if refused.is_empty() {
        return Ok(graph);
    }
    let lines: Vec<String> = (refused.iter())
        .map(|(name, note)| {
            format!("package `{name}` has native code, which runs with no safety net{note}")
        })
        .collect();
    // With what is allowed already: whoever copies the line keeps it.
    entries.extend(refused.iter().map(|(name, _)| format!("\"{name}\"")));
    Err(format!(
        "{}; allow it with `allowNative: [{}]` in package.velt",
        lines.join("\n"),
        entries.join(", ")
    ))
}

/// The manifest of the package in `dir` for a build of `root`, a workspace's member with what the
/// workspace says. The package manager reads them by the same rule
/// (packages/vpm/src/workspace/member_manifests.velt): the workspace of another package than the root
/// is read only when the manifest has a `"workspace"`, and only when it lists the package.
fn manifest_of(dir: &Path, root: &Path) -> Result<Manifest, String> {
    let manifest = Manifest::from_dir(dir)?;
    if dir != root && !manifest.dependencies.values().any(Dependency::is_workspace) {
        return Ok(manifest);
    }
    // A link (npm's `node_modules/x`) is no member; what it leads to may be.
    let own = manifest_base(dir, root);
    if workspace::listing(&own)?.is_none() {
        return Ok(manifest);
    }
    let workspace = Workspace::find(&own)?;
    let member =
        (workspace.as_ref()).and_then(|ws| Some(ws.effective_manifest(ws.member_at(&own)?)));
    Ok(member.unwrap_or(manifest))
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

/// `dir` with its links followed, or itself when it isn't there.
fn real(dir: &Path) -> PathBuf {
    std::fs::canonicalize(dir).map_or_else(|_| dir.to_path_buf(), |d| relpath::plain(&d))
}

/// The directory the paths in the manifest of the package in `dir` are relative to: where the
/// links in `dir` lead (npm's `node_modules/x` is one to a linked package), named from `root` where
/// that reaches it, so a link above both changes nothing. The package manager's `manifestBase`
/// (packages/vpm/src/files/real.velt) is the same.
fn manifest_base(dir: &Path, root: &Path) -> PathBuf {
    let to = real(dir);
    let at = relpath::relative(&to, &real(root));
    if at == relpath::relative(dir, root) {
        return dir.to_path_buf();
    }
    let named = relpath::normalize(&root.join(at));
    if real(&named) == to {
        named
    } else {
        to
    }
}

/// The directory of `name`'s dependency `dependency`, which is the only kind this can open; `dir`
/// is what its path is relative to.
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
    if !manifest.has_c_sources() || crate::native::c_build::compiler_target(target).is_none() {
        return None;
    }
    Some(real(dir).join("target").join("velt-native").join(target))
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

    #[cfg(unix)]
    #[test]
    fn a_linked_package_s_paths_start_where_the_link_leads() {
        use std::os::unix::fs::symlink;
        let tmp = tempfile::tempdir().unwrap();
        let app = package(
            tmp.path(),
            "ws/apps/app",
            "app",
            "lib: { path: \"node_modules/lib\" }, util: { path: \"node_modules/util\" }",
        );
        package(
            tmp.path(),
            "ws/lib",
            "lib",
            "util: { path: \"../util\" }, base: { path: \"../base\" }",
        );
        package(tmp.path(), "ws/util", "util", "");
        package(tmp.path(), "ws/base", "base", "lib: { path: \"../lib\" }");
        std::fs::create_dir(app.join("node_modules")).unwrap();
        symlink("../../../lib", app.join("node_modules/lib")).unwrap();
        symlink("../../../util", app.join("node_modules/util")).unwrap();
        let lib = app.join("node_modules/lib");
        let util = app.join("node_modules/util");
        let check = |app: &Path, lib: &Path, util: &Path, base: &Path| {
            let graph = graph(app, None).unwrap();
            let packages = graph.packages();
            let names: Vec<&str> = packages.iter().map(|p| p.name.as_str()).collect();
            assert_eq!(names, ["app", "lib", "util", "base"]);
            // `util` and `lib` are one package each, however they are reached.
            assert_eq!(packages[1].dependencies["util"], util);
            assert_eq!(packages[1].dependencies["base"], base);
            assert_eq!(packages[3].dependencies["lib"], lib);
        };
        check(&app, &lib, &util, &tmp.path().join("ws/base"));
        // Through a link above everything: named as the app is.
        symlink(tmp.path().join("ws"), tmp.path().join("other")).unwrap();
        let other = tmp.path().join("other");
        let app = other.join("apps/app");
        let modules = app.join("node_modules");
        check(
            &app,
            &modules.join("lib"),
            &modules.join("util"),
            &other.join("base"),
        );
        // Through a link to the app alone, whose neighbors aren't there: where they really are.
        symlink(app, tmp.path().join("alone")).unwrap();
        let app = tmp.path().join("alone");
        let modules = app.join("node_modules");
        let base = std::fs::canonicalize(tmp.path().join("ws/base")).unwrap();
        check(&app, &modules.join("lib"), &modules.join("util"), &base);
    }

    #[test]
    fn a_member_of_another_workspace_finds_its_neighbors() {
        let tmp = tempfile::tempdir().unwrap();
        let app = package(tmp.path(), "app", "app", "ui: { path: \"../ws/ui\" }");
        package(tmp.path(), "ws/ui", "ui", "low: \"workspace\"");
        let low = package(tmp.path(), "ws/low", "low", "");
        let members = |list: &str| {
            let text = format!("export const workspace: Workspace = {{ members: [{list}] }};");
            std::fs::write(tmp.path().join("ws").join(workspace::WORKSPACE_FILE), text).unwrap();
        };
        members("\"ui\", \"low\"");
        assert_eq!(
            graph(&app, None).unwrap().packages()[1].dependencies["low"],
            low
        );
        // A workspace that doesn't list the package says nothing about it.
        members("\"low\", \"gone\"");
        let err = graph(&app, None).unwrap_err();
        assert!(err.contains("`low` of `ui`"), "{err}");
        // One that does has to be in order, but only for a package that needs it.
        members("\"ui\", \"low\", \"gone\"");
        let err = graph(&app, None).unwrap_err();
        assert!(err.contains("`gone` matches no package"), "{err}");
        package(tmp.path(), "ws/ui", "ui", "low: { path: \"../low\" }");
        graph(&app, None).unwrap();
    }

    #[test]
    fn only_the_roots_dev_dependencies_are_followed() {
        let tmp = tempfile::tempdir().unwrap();
        // The closing braces are `package`'s.
        let app = package(
            tmp.path(),
            "app",
            "app",
            "lib: { path: \"../lib\" } }, devDependencies: { kit: { path: \"../kit\" }",
        );
        let dev = " }, devDependencies: { gone: { path: \"../gone\" }";
        package(tmp.path(), "lib", "lib", dev);
        package(
            tmp.path(),
            "kit",
            "kit",
            &format!("app: {{ path: \"../app\" }}{dev}"),
        );
        let graph = graph(&app, None).unwrap();
        let names: Vec<&str> = graph.packages().iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["app", "lib", "kit"]);
        assert!(graph.packages()[0].dependencies.contains_key("kit"));
        assert!(graph.packages()[0].dev_dependencies.contains("kit"));
        let lib = tmp.path().join("lib/src/lib.velt");
        let why = graph.dependency_root(&lib, "gone").unwrap_err();
        assert!(
            why.starts_with("`gone` is a dev dependency of `lib`"),
            "{why}"
        );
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
        // Both are named at once, with one line that allows them.
        package(tmp.path(), "m", "m", "");
        std::fs::write(
            tmp.path().join("m/package.velt"),
            text.replace("\"n\"", "\"m\""),
        )
        .unwrap();
        let both = package(
            tmp.path(),
            "both",
            "both",
            "n: { path: \"../n\" }, m: { path: \"../m\" }",
        );
        let err = graph(&both, None).unwrap_err();
        assert!(err.contains("package `n` has native code"), "{err}");
        assert!(err.contains("allowNative: [\"m\", \"n\"]"), "{err}");
        let git = "{ name: \"n\", git: \"https://example.com/n\" }";
        let err = graph(&app(git), None).unwrap_err();
        assert!(
            err.contains(&format!("allowNative: [{git}, \"n\"]")),
            "{err}"
        );
        // Allowed from a repository is not allowed from a directory.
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
