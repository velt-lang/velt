//! Which package an import names (docs/internals/contracts/manifest.md "Package names"): the
//! importing package's dependency with the longest name that starts the specifier, and what must
//! hold for it: no two packages of the program, nor a package and std, have one module path.

use std::path::{Path, PathBuf};

use velt_common::{std_modules, Diagnostic, Span};

use super::locate::{LocateError, PackageResolver};
use super::spec::{package_module, resolve_spec, ModuleRef};
use super::Loader;

/// What an import's specifier names, before a file is looked up.
pub(crate) struct Classified {
    pub module: Result<ModuleRef, String>,
    /// `module` is in a dependency the importing package declares.
    pub declared: bool,
}

/// [`resolve_spec`] with the importer's dependencies known: a specifier that is a dependency's name,
/// or continues one, is that package's module. No package has the path of a std module
/// ([`Loader::check_clash`]), so a match is never std's too.
pub(crate) fn classify(
    spec: &str,
    importer: &Path,
    in_std: bool,
    packages: Option<&dyn PackageResolver>,
) -> Classified {
    let bare = !in_std && !spec.starts_with(['.', '/']) && !spec.contains(['\\', ':']);
    let name = match packages {
        Some(p) if bare && spec != "vitest" => p.declared(importer, spec),
        _ => None,
    };
    match name {
        Some(name) => Classified {
            module: package_module(&name, spec),
            declared: true,
        },
        None => Classified {
            // A module of an official package that isn't a dependency (`velt/web/Page`) may have a
            // name no std module has: what is missing is the package.
            module: resolve_spec(spec, importer.parent().unwrap_or(Path::new(""))).map_err(|e| {
                match bare && vpm::manifest::official_package(spec).is_some() {
                    true => vpm::graph::not_provided(spec),
                    false => e,
                }
            }),
            declared: false,
        },
    }
}

/// The file of std's module `rel`, else the first file below its directory.
fn std_module_at(std_root: &Path, rel: &str) -> Option<PathBuf> {
    let dir = std_root.join(rel);
    let module = [std_root.join(format!("{rel}.velt")), dir.join("index.velt")];
    (module.into_iter().find(|f| vpm::probe::is_file(f)))
        .or_else(|| vpm::sources::first_source_below(&dir))
}

impl Loader<'_, '_> {
    /// `Err` when the dependency `name` of `importer`'s package has a module path of std's, or
    /// shares one with another package of the program. Each name is looked at once.
    pub(super) fn check_clash(&mut self, importer: &Path, name: &str) -> Result<(), LocateError> {
        if let Some(known) = self.clashes.get(name) {
            return known.clone();
        }
        let found = self.clash(importer, name);
        self.clashes.insert(name.to_string(), found.clone());
        found
    }

    fn clash(&self, importer: &Path, name: &str) -> Result<(), LocateError> {
        let std =
            (self.opts.std_root.as_deref()).zip(name.strip_prefix(std_modules::SPECIFIER_PREFIX));
        if let Some(file) = std.and_then(|(root, rel)| std_module_at(root, rel)) {
            return Err((
                format!("the package `{name}` has the path of a standard library module"),
                vec![
                    format!("the standard library has `{}`", file.display()),
                    format!("remove `{name}` from `dependencies` and run `velt install`, or rename the package"),
                ],
            ));
        }
        let Some(packages) = self.opts.packages else {
            return Ok(());
        };
        match packages.clash(importer, name) {
            Some(c) => Err((
                format!(
                    "the packages `{}` and `{}` clash: `{}` is a module of the first and the name of the second",
                    c.outer, c.inner, c.inner
                ),
                vec![
                    format!("`{}` has `{}`", c.outer, c.file.display()),
                    "use versions of the two that don't share a module path".to_string(),
                ],
            )),
            None => Ok(()),
        }
    }

    /// Warn, once per dependency, when an npm package gives the module `spec` too: the program's
    /// dependency `name` wins (#2619).
    pub(super) fn warn_shadowed_npm(
        &mut self,
        importer: &Path,
        name: &str,
        spec: &str,
        span: Span,
    ) {
        if self.shadowed.contains(name) {
            return;
        }
        let Some(root) = (self.opts.packages).and_then(|p| p.dependency_root(importer, name).ok())
        else {
            return;
        };
        let Some(dir) = self.npm.shadowed(importer, spec, &root) else {
            return;
        };
        self.shadowed.insert(name.to_string());
        let message = format!(
            "`{spec}` comes from the dependency `{name}` in package.velt; the npm package at `{}`, which has it too, is not used",
            dir.display()
        );
        self.diags.push(Diagnostic::warning(message, span));
    }
}
