//! From a classified specifier to a file on disk and its canonical module path.
//!
//! Every loaded module remembers its [`Origin`] (the program's root directory, the std root, or a
//! package's `src/`), which decides the canonical path of files it reaches through relative imports:
//! `"util"` / `"lib/math"` under the root, `"std/x"` under std, `"pkg"` / `"pkg/sub"` in a package.

use std::path::{Path, PathBuf};

use velt_common::std_modules;

use super::packages::Classified;
use super::spec::ModuleRef;

pub(crate) mod workers;

/// Answers "where is dependency `name` of the package containing `importer`?" (implemented by
/// [`vpm::PackageGraph`]; tests may use a map).
pub trait PackageResolver {
    /// Root directory of dependency `name`, or an error message (`not a dependency`).
    fn dependency_root(&self, importer: &Path, name: &str) -> Result<PathBuf, String>;

    /// The error for the import `spec` of `importer`, which no package provides.
    fn not_provided(&self, importer: &Path, spec: &str) -> String {
        let _ = importer;
        vpm::graph::not_provided(spec)
    }

    /// The dependency of the package containing `importer` that the import `spec` is of: the one
    /// with the longest name that is `spec` or its first segments.
    fn declared(&self, importer: &Path, spec: &str) -> Option<String> {
        vpm::manifest::prefixes(spec)
            .find(|name| self.dependency_root(importer, name).is_ok())
            .map(str::to_string)
    }

    /// The other package of the program that has a module path of the dependency `name`'s
    /// ([`vpm::PackageGraph::clash`]).
    fn clash(&self, importer: &Path, name: &str) -> Option<vpm::graph::Clash> {
        let _ = (importer, name);
        None
    }

    /// The dev dependency of `importer`'s package that the import `spec` is of, if it is of one
    /// ([`vpm::PackageGraph::dev_dependency`]).
    fn dev_dependency(&self, importer: &Path, spec: &str) -> Option<String> {
        let _ = (importer, spec);
        None
    }

    /// Whether `file` is one its package gives to others, or its program
    /// ([`vpm::PackageGraph::is_exported`]).
    fn is_exported(&self, file: &Path) -> bool {
        let _ = file;
        false
    }

    /// The root directory of the package `file` is in.
    fn package_root(&self, file: &Path) -> Option<PathBuf> {
        let _ = file;
        None
    }

    /// The module path (no source extension) a `paths` alias of the package containing
    /// `importer` maps `spec` to, if one matches.
    fn path_alias(&self, importer: &Path, spec: &str) -> Option<PathBuf> {
        let _ = (importer, spec);
        None
    }

    /// The `jsx.importSource` of the package containing `importer`, as a specifier
    /// `importer` can import from.
    fn jsx_import_source(&self, importer: &Path) -> Option<String> {
        let _ = importer;
        None
    }

    /// The package containing `importer`: its name, root directory and conditional imports
    /// (`imports` in its manifest, [`vpm::imports`]).
    fn imports(&self, importer: &Path) -> Option<PackageImports> {
        let _ = importer;
        None
    }

    /// The `define` constants of the program's own modules (name → literal source), from the
    /// root package.
    fn defines(&self) -> std::collections::BTreeMap<String, String> {
        Default::default()
    }

    /// The `define` constants the module `importer` is read with: those of the package
    /// containing it, with the root package's laid over them.
    fn defines_of(&self, importer: &Path) -> std::collections::BTreeMap<String, String> {
        let _ = importer;
        self.defines()
    }

    /// The directory of npm package `name` that a git dependency of the package containing
    /// `importer` provides (`packages/vpm/src/npm/provided.velt`), if one does.
    fn npm_package(&self, importer: &Path, name: &str) -> Option<PathBuf> {
        let _ = (importer, name);
        None
    }

    /// The root package's `workers` (#5224) and its root directory, if it has one.
    fn workers(&self) -> Option<(PathBuf, vpm::WorkersConfig)> {
        None
    }
}

impl PackageResolver for vpm::PackageGraph {
    fn dependency_root(&self, importer: &Path, name: &str) -> Result<PathBuf, String> {
        vpm::PackageGraph::dependency_root(self, importer, name)
    }

    fn not_provided(&self, importer: &Path, spec: &str) -> String {
        self.not_provided_to(importer, spec)
    }

    fn declared(&self, importer: &Path, spec: &str) -> Option<String> {
        vpm::PackageGraph::declared(self, importer, spec)
    }

    fn clash(&self, importer: &Path, name: &str) -> Option<vpm::graph::Clash> {
        vpm::PackageGraph::clash(self, importer, name)
    }

    fn dev_dependency(&self, importer: &Path, spec: &str) -> Option<String> {
        vpm::PackageGraph::dev_dependency(self, importer, spec)
    }

    fn is_exported(&self, file: &Path) -> bool {
        vpm::PackageGraph::is_exported(self, file)
    }

    fn package_root(&self, file: &Path) -> Option<PathBuf> {
        Some(self.enclosing_package(file)?.root.clone())
    }

    fn path_alias(&self, importer: &Path, spec: &str) -> Option<PathBuf> {
        vpm::PackageGraph::path_alias(self, importer, spec)
    }

    fn jsx_import_source(&self, importer: &Path) -> Option<String> {
        vpm::PackageGraph::jsx_import_source(self, importer)
    }

    fn imports(&self, importer: &Path) -> Option<PackageImports> {
        let (name, root, map) = self.imports_of(importer)?;
        Some(PackageImports {
            name: name.to_string(),
            root: root.to_path_buf(),
            map: map.clone(),
        })
    }

    fn defines(&self) -> std::collections::BTreeMap<String, String> {
        vpm::PackageGraph::defines(self)
    }

    fn defines_of(&self, importer: &Path) -> std::collections::BTreeMap<String, String> {
        // The program decides where both name one; a package gets no name from another
        // dependency, and the program none from any.
        let own = self.enclosing_package(importer).map(|p| p.define.clone());
        let mut all = own.unwrap_or_default();
        all.extend(vpm::PackageGraph::defines(self));
        all
    }

    fn npm_package(&self, importer: &Path, name: &str) -> Option<PathBuf> {
        vpm::PackageGraph::npm_package(self, importer, name)
    }

    fn workers(&self) -> Option<(PathBuf, vpm::WorkersConfig)> {
        let (root, w) = vpm::PackageGraph::workers(self)?;
        Some((root.to_path_buf(), w.clone()))
    }
}

/// The conditional imports of one package ([`PackageResolver::imports`]).
#[derive(Clone, Debug)]
pub struct PackageImports {
    /// The package's name.
    pub name: String,
    /// Its root directory (holding `package.velt`): the variants' paths are relative to it.
    pub root: PathBuf,
    /// `#name` → its variants.
    pub map: vpm::imports::ImportMap,
}

/// The tree a module belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Origin {
    /// The user's program; canonical paths are relative to the root file's directory.
    Root(PathBuf),
    /// The standard library rooted here.
    Std(PathBuf),
    /// Package `name` whose modules live in `src`.
    Package {
        /// Dependency name (prefix of canonical paths).
        name: String,
        /// The package's `src/` directory.
        src: PathBuf,
    },
}

impl Origin {
    /// Canonical module path of `file` (a source file inside this origin): its path relative to
    /// the origin, without the source extension (`.velt`, `.ts`, `.tsx`) or a final `/index`.
    pub(crate) fn canonical(&self, file: &Path) -> String {
        let (base, prefix) = match self {
            Origin::Root(dir) => (dir, None),
            Origin::Std(root) => (root, Some("std")),
            Origin::Package { name, src } => (src, Some(name.as_str())),
        };
        // Both absolute: a file reached through a path relative to the working directory (a
        // test runner's import of a test file inside std) would otherwise share no prefix with an
        // absolute root and come out as `std/../../…/std/…`, a second name for a std module, whose
        // hooks the check then cannot find by their canonical names (#2875).
        let rel = relative_within(file, base);
        let rel = module_path(&rel);
        match (prefix, self) {
            (Some(name), Origin::Package { .. }) if rel == "lib" => name.to_string(),
            (Some(p), _) => format!("{p}/{rel}"),
            (None, _) => rel.to_string(),
        }
    }
}

/// `file`'s path relative to `base` (`/`-separated). Spelled as given, both absolute; when that
/// leaves `base` (a leading `..`), again by their file keys ([`crate::paths::file_key`]: links
/// resolved, and on Windows the verbatim prefix and the case the file system has), so that one
/// file has one name whichever spelling reached it. A std file imported by a relative path from a
/// file reached through a link, or by its verbatim path on Windows, came out as `std/../../…`: a
/// second name for a std module, whose hooks the check then could not find (#3731).
fn relative_within(file: &Path, base: &Path) -> String {
    let rel = vpm::relpath::relative(&vpm::relpath::absolute(file), &vpm::relpath::absolute(base));
    if !escapes(&rel) {
        return rel;
    }
    let keyed =
        vpm::relpath::relative(&crate::paths::file_key(file), &crate::paths::file_key(base));
    if escapes(&keyed) {
        rel
    } else {
        keyed
    }
}

/// Does relative path `rel` leave its base (`..`, `../x`)?
fn escapes(rel: &str) -> bool {
    rel == ".." || rel.starts_with("../")
}

/// `rel` (a `/`-separated file path) as a module path: without its source extension and a final
/// `/index` (`shapes/index.ts` → `shapes`).
pub fn module_path(rel: &str) -> &str {
    let rel = vpm::sources::strip_source_extension(rel).unwrap_or(rel);
    rel.strip_suffix("/index").unwrap_or(rel)
}

/// A module to load: the files to try, in groups (the first group with an existing file wins;
/// two existing files in one group make the import ambiguous), plus its canonical path and
/// origin.
pub(crate) struct Target {
    pub candidates: Vec<Vec<PathBuf>>,
    pub canonical: Option<String>,
    pub origin: Origin,
    /// The directory below which the specifier spells the path: the names of the candidates'
    /// components below it must match the files on disk exactly, case included.
    pub base: PathBuf,
}

/// Why a module could not be located: message plus notes.
pub(crate) type LocateError = (String, Vec<String>);

/// Where `module` (imported by `importer`, which has origin `from`) lives.
pub(crate) fn target(
    module: ModuleRef,
    importer: &Path,
    from: &Origin,
    std_root: Option<&Path>,
    packages: Option<&dyn PackageResolver>,
) -> Result<Target, LocateError> {
    match module {
        ModuleRef::Relative { file } if file.to_str().is_some_and(|f| f.ends_with(".d.ts")) => {
            let note = "Velt has no declaration files: write the declarations in a `.ts` (or \
                        `.velt`) module and import that"
                .to_string();
            Err((
                "declaration files (`.d.ts`) are not modules".to_string(),
                vec![note],
            ))
        }
        ModuleRef::Relative { file } => Ok(Target {
            base: common_ancestor(importer.parent().unwrap_or(Path::new("")), &file),
            candidates: relative_files(file),
            canonical: None,
            origin: from.clone(),
        }),
        ModuleRef::Std { rel } => {
            let Some(root) = std_root else {
                let note = "the standard library was not found (set VELT_STD to its directory)"
                    .to_string();
                return Err((format!("cannot find module `velt/{rel}`"), vec![note]));
            };
            Ok(Target {
                candidates: std_files(root, &rel),
                canonical: Some(format!(
                    "{}{rel}",
                    velt_common::std_modules::CANONICAL_PREFIX
                )),
                origin: Origin::Std(root.to_path_buf()),
                base: root.to_path_buf(),
            })
        }
        ModuleRef::Package { name, sub } => {
            let root = packages.and_then(|p| p.dependency_root(importer, &name).ok());
            let Some(root) = root else {
                let spec = sub.map_or(name.clone(), |s| format!("{name}/{s}"));
                // Its new name is a dependency already: only the import is left to change.
                let declared =
                    |new| packages.is_some_and(|p| p.dependency_root(importer, new).is_ok());
                let message = match (vpm::manifest::renamed_import(&spec), packages) {
                    (Some(now), _) if declared(now.new) => {
                        let (new, import) = (now.new, now.import);
                        format!("`{name}` is the package `{new}` now: import `{import}`")
                    }
                    (_, Some(p)) => p.not_provided(importer, &spec),
                    (_, None) => vpm::graph::not_provided(&spec),
                };
                return Err((message, vec![]));
            };
            let src = root.join(vpm::manifest::SRC_DIR);
            let (candidates, canonical) = match &sub {
                None => (vec![source_files(&src, "lib")], name.clone()),
                Some(s) => (package_files(&src, s), format!("{name}/{s}")),
            };
            Ok(Target {
                candidates,
                canonical: Some(canonical),
                base: src.clone(),
                origin: Origin::Package { name, src },
            })
        }
    }
}

/// `<dir>/<rel>.velt`, then the folder module `<dir>/<rel>/index.velt` (standard library modules
/// are `.velt` files).
fn std_files(dir: &Path, rel: &str) -> Vec<Vec<PathBuf>> {
    vec![
        vec![dir.join(format!("{rel}.velt"))],
        vec![dir.join(rel).join("index.velt")],
    ]
}

/// The files of module `rel` of a package (its `src/` is `src`): `rel.velt`, `rel.ts` or
/// `rel.tsx`, then the folder module `rel/index.velt`, `rel/index.ts` or `rel/index.tsx`, as for
/// a relative import.
fn package_files(src: &Path, rel: &str) -> Vec<Vec<PathBuf>> {
    vec![
        source_files(src, rel),
        source_files(&src.join(rel), "index"),
    ]
}

/// `<dir>/<stem>.velt`, `<dir>/<stem>.ts` and `<dir>/<stem>.tsx`.
fn source_files(dir: &Path, stem: &str) -> Vec<PathBuf> {
    vpm::sources::source_files(stem)
        .into_iter()
        .map(|f| dir.join(f))
        .collect()
}

/// The longest leading part `a` and `b` have in common, compared component by component (case
/// included).
fn common_ancestor(a: &Path, b: &Path) -> PathBuf {
    a.components()
        .zip(b.components())
        .take_while(|(x, y)| x == y)
        .map(|(x, _)| x)
        .collect()
}

/// The files a relative import of `file` (the specifier's path, extension as written) may name:
/// - with a source extension (`./x.ts`, `./x.tsx`, `./x.velt`), exactly that file;
/// - with `.js` or `.jsx`, the TypeScript file it is compiled to, as TypeScript resolves it
///   (`./x.js` → `x.ts` or `x.tsx`, `./x.jsx` → `x.tsx`);
/// - otherwise `x.velt`, `x.ts` or `x.tsx`, then the folder module `x/index.velt`, `x/index.ts`
///   or `x/index.tsx` (never a declaration file: `./types.d` does not name `types.d.ts`).
pub(super) fn relative_files(file: PathBuf) -> Vec<Vec<PathBuf>> {
    let Some(name) = file.to_str() else {
        return vec![vec![file]];
    };
    if vpm::sources::is_source_name(name) {
        return vec![vec![file]];
    }
    if let Some(stem) = name.strip_suffix(".js") {
        return vec![vec![
            format!("{stem}.ts").into(),
            format!("{stem}.tsx").into(),
        ]];
    }
    if let Some(stem) = name.strip_suffix(".jsx") {
        return vec![vec![format!("{stem}.tsx").into()]];
    }
    // `./types.d` does not name `types.d.ts`, a declaration file.
    let index = file.join("index");
    let index = index.to_str().unwrap_or(name);
    vec![
        vpm::sources::source_files(name),
        vpm::sources::source_files(index),
    ]
}

/// The npm package module bare specifier `spec` names ([`vpm::npm`]), unless the importing
/// package has a Velt dependency it is of (which wins) or `spec` is not bare
/// (`classified`: what [`super::packages::classify`] made of it). `None`: no npm package of that
/// name.
pub(super) fn npm_module(
    npm: &mut vpm::npm::NpmResolver,
    packages: Option<&dyn PackageResolver>,
    importer: &Path,
    spec: &str,
    classified: &Classified,
) -> Option<Result<PathBuf, vpm::npm::NpmError>> {
    let bare = match &classified.module {
        _ if classified.declared => false,
        Ok(ModuleRef::Package { .. }) => true,
        Ok(_) => false,
        Err(_) => {
            spec != "std"
                && !std_modules::is_std(spec)
                && !spec.starts_with(std_modules::SPECIFIER_PREFIX)
        }
    };
    if !bare {
        return None;
    }
    // A package a git dependency provides, before Node's search of `node_modules`.
    let provided = vpm::npm::split_specifier(spec)
        .and_then(|(name, _)| packages.and_then(|p| p.npm_package(importer, name)));
    if let Some(dir) = provided {
        return npm.resolve_in(&dir, spec);
    }
    npm.resolve(importer, spec)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_paths_per_origin() {
        let root = Origin::Root(PathBuf::from("/p"));
        assert_eq!(root.canonical(Path::new("/p/util.velt")), "util");
        assert_eq!(root.canonical(Path::new("/p/lib/math.velt")), "lib/math");
        assert_eq!(root.canonical(Path::new("/q/x.velt")), "../q/x");
        let std = Origin::Std(PathBuf::from("/std"));
        assert_eq!(std.canonical(Path::new("/std/fs/index.velt")), "std/fs");
        assert_eq!(std.canonical(Path::new("/std/net/index.velt")), "std/net");
        assert_eq!(root.canonical(Path::new("/p/shapes/index.velt")), "shapes");
        let pkg = Origin::Package {
            name: "json".into(),
            src: PathBuf::from("/c/json/src"),
        };
        assert_eq!(pkg.canonical(Path::new("/c/json/src/lib.velt")), "json");
        assert_eq!(
            pkg.canonical(Path::new("/c/json/src/parse.velt")),
            "json/parse"
        );
    }

    /// A std file reached through a path relative to the working directory (a test runner's
    /// import of a test file inside std) has the same canonical path as through the absolute
    /// root: not `std/../../…/std/…` (#2875).
    #[test]
    fn a_relative_file_in_an_absolute_root_has_its_canonical_path() {
        let cwd = std::env::current_dir().unwrap();
        let root = cwd.join("some/std");
        let std = Origin::Std(root.clone());
        assert_eq!(
            std.canonical(Path::new("some/std/lang/hooks/sched.velt")),
            "std/lang/hooks/sched"
        );
        assert_eq!(
            std.canonical(&root.join("lang/hooks/sched.velt")),
            "std/lang/hooks/sched"
        );
        // And a relative root with an absolute file.
        let std = Origin::Std(PathBuf::from("some/std"));
        assert_eq!(
            std.canonical(&cwd.join("some/std/lang/hooks/sched.velt")),
            "std/lang/hooks/sched"
        );
    }

    #[test]
    fn package_without_graph_is_not_a_dependency() {
        let module = ModuleRef::Package {
            name: "json".into(),
            sub: None,
        };
        let err = target(
            module,
            Path::new("main.velt"),
            &Origin::Root(PathBuf::new()),
            None,
            None,
        )
        .err()
        .unwrap();
        assert_eq!(
            err.0,
            "package `json` is not a dependency, and no npm package of that name was found (add it with `velt add json`, or install it into `node_modules`)"
        );
    }
}
