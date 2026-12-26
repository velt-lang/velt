//! The modules the driver hands to sema ([`SourceModule`]).

use std::sync::Arc;

use velt_common::FileId;
use velt_syntax::ast;

/// Where a module's state lives once a value is installed on the workers (#5224): the class the
/// loader gives each module from the root package's `workers` (package.velt).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WorkerClass {
    /// std, or a dependency `workers.checked` doesn't name: each worker has its own copy, as
    /// each of Node's `worker_threads` has its own modules. Not checked.
    #[default]
    Package,
    /// The program's own module, or a `checked` dependency's: each worker has its own copy, and
    /// the compiler checks that request handlers don't change it.
    App,
    /// Listed in `workers.process`: one copy for the whole process, as one Node process has.
    Process,
    /// Listed in `workers.perWorker`: each worker has its own copy, which its handlers may
    /// change (a cache).
    PerWorker,
}

/// One parsed module handed to sema by the driver.
#[derive(Clone)]
pub struct SourceModule {
    /// Canonical module path: `"main"` for the root file, `"std/fs"`, `"./util"` resolved to a
    /// root-relative path like `"util"`, package modules as `"pkgname"` / `"pkgname/sub"`.
    pub path: String,
    /// Loaded from the standard library root (the loader's `Origin::Std`). Only std modules may
    /// use compiler intrinsics and the private members of std types; never derived from `path`,
    /// which user files must not be able to imitate.
    pub is_std: bool,
    /// The name of the package the program depends on that this is a module of (the loader's
    /// `Origin::Package`): `path` alone doesn't say where a name with `/`s ends. `None` for the
    /// program's own modules and std's. It grants no privilege.
    pub package: Option<String>,
    /// Where the module's state lives once a value is installed on the workers (#5224, the
    /// root package's `workers` in package.velt).
    pub worker_class: WorkerClass,
    /// A std module that is here only because a check by units holds all of std
    /// (`CheckOptions::units`): a load of the program alone doesn't have it.
    pub extra: bool,
    pub file: FileId,
    /// Shared: the source rewrites hand on a module they leave alone as it is, and copy only what
    /// they change (`Arc::make_mut`).
    pub ast: Arc<ast::Module>,
    /// For each `import ... from "<spec>"` in this module: spec string → canonical path of the
    /// module it resolved to (the driver already loaded it into `modules`).
    pub imports: Imports,
    /// Canonical path of the JSX runtime (`<jsxImportSource>/jsx-runtime`, see
    /// docs/internals/contracts/jsx.md) the driver loaded because this module contains JSX;
    /// `None` when it has none. Sema binds it as the namespace `JSX` and lowers JSX to calls of
    /// its exports.
    pub jsx_runtime: Option<String>,
    /// The function bodies of a std module kept encoded until the check reaches them
    /// ([`crate::lazy_bodies`]); their functions have empty bodies in `ast`.
    pub lazy_bodies: crate::lazy_bodies::LazyBodies,
}

/// A module's imports ([`SourceModule::imports`]), shared like its tree: each source rewrite makes
/// a list of all modules.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Imports(Arc<Vec<(String, String)>>);

impl From<Vec<(String, String)>> for Imports {
    fn from(imports: Vec<(String, String)>) -> Imports {
        Imports(Arc::new(imports))
    }
}

impl FromIterator<(String, String)> for Imports {
    fn from_iter<I: IntoIterator<Item = (String, String)>>(imports: I) -> Imports {
        Imports(Arc::new(imports.into_iter().collect()))
    }
}

impl std::ops::Deref for Imports {
    type Target = Vec<(String, String)>;
    fn deref(&self) -> &Vec<(String, String)> {
        &self.0
    }
}

impl std::ops::DerefMut for Imports {
    fn deref_mut(&mut self) -> &mut Vec<(String, String)> {
        Arc::make_mut(&mut self.0)
    }
}

impl<'a> IntoIterator for &'a Imports {
    type Item = &'a (String, String);
    type IntoIter = std::slice::Iter<'a, (String, String)>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl SourceModule {
    /// Is this a module of a package the program depends on? Like std, a library to the program:
    /// the analyses that report a problem at the program's call into library code (a callback a
    /// library runs on other threads) treat both alike.
    pub fn is_dependency(&self) -> bool {
        self.package.is_some()
    }

    /// This module with the syntax tree `ast` instead of its own.
    pub(crate) fn with_ast(&self, ast: impl Into<Arc<ast::Module>>) -> SourceModule {
        SourceModule {
            path: self.path.clone(),
            is_std: self.is_std,
            package: self.package.clone(),
            worker_class: self.worker_class,
            extra: self.extra,
            file: self.file,
            ast: ast.into(),
            imports: self.imports.clone(),
            jsx_runtime: self.jsx_runtime.clone(),
            lazy_bodies: self.lazy_bodies.clone(),
        }
    }

    /// This module with `items` instead of its own.
    pub(crate) fn with_items(&self, items: Vec<ast::Item>) -> SourceModule {
        self.with_ast(ast::Module {
            items,
            span: self.ast.span,
            jsx_import_source: self.ast.jsx_import_source.clone(),
            typescript: self.ast.typescript,
            value_catches: self.ast.value_catches.clone(),
            fn_names: self.ast.fn_names.clone(),
        })
    }

    /// This module with its items changed by `change`.
    pub(crate) fn changed(&self, change: impl FnOnce(&mut Vec<ast::Item>)) -> SourceModule {
        let mut items = self.ast.items.clone();
        change(&mut items);
        self.with_items(items)
    }
}

#[cfg(test)]
#[path = "shared_modules_tests.rs"]
mod shared_modules_tests;
