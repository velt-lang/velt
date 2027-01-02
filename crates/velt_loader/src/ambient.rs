//! Build-time constants and ambient declarations.
//!
//! - **`define`** (as Vite's `define`; a module is read with its own package's, and the root
//!   package's laid over it, so a dependency brings the values its code needs and the program
//!   decides where both name one): while a module parses, every
//!   reference to a defined name that nothing in its scope declares is the literal
//!   (`velt_syntax::ParseOptions::defines`), so `if (__DEV__)` with `__DEV__: "false"` is
//!   `if (false)` and its branch folds, while a parameter, local or import named `__DEV__` keeps
//!   its value (as esbuild's `define`).
//! - **Ambient declarations**: `declare const NAME: T;` (or `let`/`var`, or in
//!   `declare global { … }`) in a module or in a declaration file (`.d.ts`) of the module's
//!   package. As in TypeScript, they are global when in `declare global` or in a file without
//!   imports or exports; otherwise they belong to their module (and those of a declaration
//!   file, which no one imports here, are not read). Declaration files are not modules: each
//!   package's are read once, when the first of its modules loads; a package is the nearest
//!   directory above the module with a `package.json` or `package.velt`, and its declaration
//!   files are those in that directory and below its `src/` (outside `node_modules`, `target`,
//!   `dist`, hidden directories and nested packages). Only their ambient variables are read
//!   (anything else in them is skipped, as are their syntax errors: they may use TypeScript
//!   Velt doesn't parse).
//!
//! A typed `var` in a module's `declare global { var K: T }` is also the type of
//! `globalThis.K` ([`declare_global_types`]), when a module of the program names `globalThis`.
//! (`let` and `const` there are not properties of `globalThis`, as in TypeScript.)
//!
//! Velt has no global variables, so an ambient constant needs a `define`. One that a module
//! refers to without a `define` (and without declaring the name in scope,
//! `velt_syntax::scope::free_values`) is an error at its declaration ([`Ambients::check`]), and
//! so is a `define` whose literal is not of the declared type (`boolean`, `string`, `number`). Each
//! package declares the names of its own modules, so two may give one name different types; a
//! value of another type that does no harm to a dependency is a warning ([`Ambients::check`]).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use velt_common::{Diagnostic, FileId, SourceMap};
use velt_syntax::ast::{self, Lit};
use velt_syntax::Ambient;

use super::locate::PackageResolver;

/// Directories below a package that hold no declaration files of its own.
const SKIPPED: &[&str] = &["node_modules", "target", "dist"];

/// The constants one package's modules are read with.
struct Defined {
    /// `define` name → its literal (values that are not literals were reported by the
    /// manifest reader and are left out).
    literals: HashMap<String, Lit>,
    /// The `define` entries as written, for messages.
    written: BTreeMap<String, String>,
}

/// An ambient variable, with where it was declared.
struct Declared {
    decl: Ambient,
    /// The module it belongs to (`None`: a global one).
    owner: Option<FileId>,
    /// The package it was declared in, if any.
    package: Package,
}

/// A package's directory ([`package_dir`]).
type Package = Option<Rc<Path>>;

/// What [`Ambients::check`] asks of the loaded modules.
pub(super) struct Modules<'a> {
    /// The modules that refer to a name without declaring it, among all or the one given.
    pub mentioned: &'a dyn Fn(&str, Option<FileId>) -> Vec<FileId>,
    /// Does one of these modules, read with a value for the name, refer to it in its source?
    pub reads: &'a dyn Fn(&str, &[FileId]) -> bool,
    /// The name of the dependency a module is of.
    pub package: &'a dyn Fn(FileId) -> Option<String>,
}

pub(super) struct Ambients {
    /// The sets of constants modules are read with: the program's own first, then one for each
    /// package whose `define` adds to it.
    defined: Vec<Defined>,
    /// Which of them each loaded module was read with.
    of_file: HashMap<FileId, usize>,
    /// The package of each loaded module.
    package_of: HashMap<FileId, Package>,
    /// Every ambient variable declared so far.
    declared: Vec<Declared>,
    /// Package directories whose declaration files have been read.
    read: HashSet<Rc<Path>>,
    /// The package directory of each directory a module was loaded from ([`package_dir`]): a
    /// program's modules share a few, and finding one looks at every directory above.
    package_dirs: HashMap<PathBuf, Package>,
}

impl Defined {
    fn of(written: BTreeMap<String, String>) -> Defined {
        let literals = written
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), vpm::manifest::define_literal(v).ok()?)))
            .collect();
        Defined { literals, written }
    }
}

impl Ambients {
    pub(super) fn new(packages: Option<&dyn PackageResolver>) -> Ambients {
        let written = packages.map(|p| p.defines()).unwrap_or_default();
        Ambients {
            defined: vec![Defined::of(written)],
            of_file: HashMap::new(),
            package_of: HashMap::new(),
            declared: vec![],
            read: HashSet::new(),
            package_dirs: HashMap::new(),
        }
    }

    /// The defines to parse module `file` at `path` with (`None` when there are none): its own
    /// package's, with the program's laid over them (`PackageResolver::defines_of`).
    pub(super) fn defines(
        &mut self,
        packages: Option<&dyn PackageResolver>,
        path: &Path,
        file: FileId,
    ) -> Option<&HashMap<String, Lit>> {
        let written = packages.map(|p| p.defines_of(path)).unwrap_or_default();
        let known = self.defined.iter().position(|d| d.written == written);
        let at = known.unwrap_or_else(|| {
            self.defined.push(Defined::of(written));
            self.defined.len() - 1
        });
        self.of_file.insert(file, at);
        let literals = &self.defined[at].literals;
        (!literals.is_empty()).then_some(literals)
    }

    /// Record the ambient declarations of loaded module `file`: global when in
    /// `declare global` or when the file has no imports or exports (as in TypeScript), else
    /// the module's own.
    pub(super) fn declared(&mut self, ambient: Vec<Ambient>, file: FileId, is_module: bool) {
        for a in ambient {
            self.declared.push(Declared {
                owner: (!a.global && is_module).then_some(file),
                package: self.package(file),
                decl: a,
            });
        }
    }

    fn package(&self, file: FileId) -> Package {
        self.package_of.get(&file).cloned().flatten()
    }

    /// Read the declaration files of the package containing module `file` at `path`, once per
    /// package.
    pub(super) fn read_declarations(&mut self, sm: &mut SourceMap, path: &Path, file: FileId) {
        let dir = path.parent().unwrap_or(Path::new(""));
        let root = match self.package_dirs.get(dir) {
            Some(root) => root.clone(),
            None => {
                let root: Package = package_dir(path).map(Rc::from);
                self.package_dirs.insert(dir.to_path_buf(), root.clone());
                root
            }
        };
        self.package_of.insert(file, root.clone());
        let Some(root) = root else {
            return;
        };
        if !self.read.insert(root.clone()) {
            return;
        }
        let mut files = vec![];
        declaration_files(&root, false, &mut files);
        declaration_files(&root.join("src"), true, &mut files);
        for file in files {
            let Ok(src) = vpm::probe::read_to_string(&file) else {
                continue;
            };
            let id = sm.add(&file, src);
            let opts = velt_syntax::ParseOptions {
                plain_ts: true,
                tsx: false,
                defines: None,
                for_js: false,
            };
            let parsed = velt_syntax::parse_with(id, sm.get(id).text(), &opts);
            // A declaration file with imports or exports is a module no one loads here: only
            // its `declare global` is global.
            let is_module = parsed.is_module;
            let global = parsed
                .ambient
                .into_iter()
                .filter(|a| a.global || !is_module);
            self.declared.extend(global.map(|decl| Declared {
                decl,
                owner: None,
                package: Some(root.clone()),
            }));
        }
    }

    /// The errors about ambient constants: used by a module that is read without a `define` of
    /// the name, or with a `define` of another type than declared. One per name, and module or
    /// package it belongs to, at its first declaration there.
    ///
    /// A value of another type is a warning where it need do no harm: a dependency's own that none of its
    /// modules reads, and the program's for a name that it gives to several packages, at the
    /// declarations after the first.
    pub(super) fn check(&self, modules: &Modules) -> Vec<Diagnostic> {
        let mut out = vec![];
        let mut seen = HashSet::new();
        // Of each name, the packages with a module that lacks a value: it is said at that
        // package's own declaration, or else at the first one.
        let mut lacking: HashMap<(&str, Option<FileId>), HashSet<Package>> = HashMap::new();
        for d in &self.declared {
            let (decl, owner) = (&d.decl, d.owner);
            let name = decl.name.name.as_str();
            if !seen.insert((name, owner, &d.package)) {
                continue;
            }
            let first = !lacking.contains_key(&(name, owner));
            let lacking = lacking.entry((name, owner)).or_insert_with(|| {
                // A module that uses the name was read without a value for it: with one, the
                // name is its literal there.
                let lacks = |f: &FileId| {
                    let set = self.of_file.get(f).copied().unwrap_or(0);
                    !self.defined[set].literals.contains_key(name)
                };
                let same = |o: &&Declared| o.decl.name.name == name && o.owner == owner;
                let declares =
                    |p: &Package| self.declared.iter().filter(same).any(|o| o.package == *p);
                ((modules.mentioned)(name, owner).iter().filter(|f| lacks(f)))
                    .map(|f| self.package(*f))
                    .map(|p| if declares(&p) { p } else { d.package.clone() })
                    .collect()
            });
            let lacks = lacking.contains(&d.package);
            // The sets its own modules were read with give it a value, which is of its type.
            let own = |f: &FileId| match owner {
                Some(owner) => *f == owner,
                None => self.package(*f) == d.package,
            };
            let of: Vec<FileId> = self.of_file.keys().copied().filter(own).collect();
            let mut sets: Vec<usize> = of.iter().map(|f| self.of_file[f]).collect();
            sets.sort_unstable();
            sets.dedup();
            let mut said: HashSet<&str> = HashSet::new();
            for set in sets.iter().map(|&s| &self.defined[s]) {
                let (Some(lit), Some(declared)) =
                    (set.literals.get(name), decl.ty.as_ref().and_then(primitive))
                else {
                    continue;
                };
                let actual = lit_type(lit);
                let written = set.written.get(name).map_or("", String::as_str);
                let other = actual != declared && !matches!(actual, "null" | "undefined");
                if !other || !said.insert(written) {
                    continue;
                }
                let programs = self.defined[0].written.contains_key(name);
                let harmless = match programs {
                    true => !first,
                    false => !(modules.reads)(name, &of),
                };
                out.push(if harmless {
                    let package = of.iter().find_map(|f| (modules.package)(*f));
                    let place = package.map_or("the program".into(), |p| format!("the package `{p}`"));
                    let whose = if programs { "the program's" } else { "its own" };
                    Diagnostic::warning(
                        format!(
                            "`{name}` is declared `{declared}` in {place}, but {whose} `define` is `{written}`, a {actual}"
                        ),
                        decl.span,
                    )
                } else {
                    Diagnostic::error(
                        format!(
                            "`{name}` is declared `{declared}`, but its `define` in package.velt is `{written}`, a {actual}"
                        ),
                        decl.span,
                    )
                });
            }
            if lacks {
                let example = match decl.ty.as_ref().and_then(primitive) {
                    Some("string") => "\"\\\"…\\\"\"",
                    Some("number") => "\"0\"",
                    _ => "\"false\"",
                };
                out.push(
                    Diagnostic::error(
                        format!("`{name}` is declared here but has no value"),
                        decl.span,
                    )
                    .with_note(format!(
                        "Velt has no global variables: give it one at build time with `define: {{ {name}: {example} }}` in package.velt (as Vite's `define`); a package's own `define` is for its own modules, and the program's counts everywhere"
                    )),
                );
            }
        }
        out
    }
}

/// `boolean`, `string` or `number` when `ty` is one of them.
fn primitive(ty: &ast::TypeExpr) -> Option<&'static str> {
    let ast::TypeExprKind::Named { path, args } = &ty.kind else {
        return None;
    };
    match (path.as_slice(), args.is_empty()) {
        ([id], true) => match id.name.as_str() {
            "boolean" | "bool" => Some("boolean"),
            "string" => Some("string"),
            "number" => Some("number"),
            _ => None,
        },
        _ => None,
    }
}

fn lit_type(lit: &Lit) -> &'static str {
    match lit {
        Lit::Bool(_) => "boolean",
        Lit::Str(_) => "string",
        Lit::Int { .. } | Lit::Float { .. } => "number",
        Lit::Null => "null",
        Lit::Undefined => "undefined",
    }
}

/// The package directory of module `path`: the nearest directory above it with a
/// `package.json` or `package.velt`.
fn package_dir(path: &Path) -> Option<PathBuf> {
    let abs = vpm::relpath::absolute(path);
    abs.ancestors().skip(1).find_map(|dir| {
        (vpm::probe::is_file(&dir.join("package.json"))
            || vpm::probe::is_file(&dir.join(vpm::manifest::MANIFEST_FILE)))
        .then(|| dir.to_path_buf())
    })
}

/// The `.d.ts` files in `dir`, and below it when `deep` (see the module docs), sorted.
fn declaration_files(dir: &Path, deep: bool, out: &mut Vec<PathBuf>) {
    let Ok(entries) = vpm::probe::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = entries.into_iter().map(|e| e.path()).collect();
    // By name: comparing whole paths walks their shared directory, here for every directory of
    // every package.
    entries.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
    for path in entries {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let link = std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink());
        if vpm::probe::is_dir(&path) {
            let nested = vpm::probe::is_file(&path.join("package.json"))
                || vpm::probe::is_file(&path.join(vpm::manifest::MANIFEST_FILE));
            if deep && !link && !nested && !name.starts_with('.') && !SKIPPED.contains(&name) {
                declaration_files(&path, true, out);
            }
        } else if name.ends_with(".d.ts") {
            out.push(path);
        }
    }
}

/// The typed `var`s of a module's `declare global { … }` among its ambient declarations.
pub(super) fn global_vars(ambient: &[Ambient]) -> Vec<Ambient> {
    (ambient.iter())
        .filter(|a| a.global && a.is_var && a.ty.is_some())
        .cloned()
        .collect()
}

/// The typed variables of a module's `declare global { var K: T }` (`ambient`), given to the
/// rewrite of `globalThis` (`velt_sema`'s `global_this`) as items of `module`: a type alias named
/// `globalThis.K` (a name no source can spell) for `T`, which types `globalThis.K` where no site
/// asserts one.
pub(super) fn declare_global_types(module: &mut ast::Module, ambient: &[Ambient]) {
    for a in ambient {
        let Some(ty) = &a.ty else { continue };
        module.items.push(ast::Item {
            kind: ast::ItemKind::TypeAlias(ast::TypeAlias {
                name: ast::Ident {
                    name: format!("globalThis.{}", a.name.name),
                    span: a.name.span,
                },
                generics: vec![],
                ty: ty.clone(),
            }),
            exported: false,
            span: a.span,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In order of name, with a directory's files where the directory's name falls.
    #[test]
    fn declaration_files_are_in_order_of_name() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut want = vec![];
        std::fs::create_dir(dir.join("a")).unwrap();
        std::fs::write(dir.join("a/x.d.ts"), "").unwrap();
        want.push(dir.join("a").join("x.d.ts"));
        // Enough files that a directory's own order isn't this one by chance.
        let mut sorted: Vec<String> = ["a-b", "a.b", "a"].map(|n| format!("{n}.d.ts")).to_vec();
        sorted.extend((10..40).map(|n| format!("m{n}.d.ts")));
        for name in &sorted {
            std::fs::write(dir.join(name), "").unwrap();
        }
        sorted.sort();
        want.extend(sorted.iter().map(|n| dir.join(n)));
        let mut got = vec![];
        declaration_files(dir, true, &mut got);
        assert_eq!(got, want);
    }
    /// Every module is read with these values.
    struct Values(BTreeMap<String, String>);

    impl PackageResolver for Values {
        fn dependency_root(&self, _importer: &Path, name: &str) -> Result<PathBuf, String> {
            Err(vpm::graph::not_provided(name))
        }

        fn defines(&self) -> BTreeMap<String, String> {
            self.0.clone()
        }
    }

    /// A program that is loaded again takes the syntax of the load before ([`crate::ParsedFiles`]), and still
    /// says that a value isn't of the declared type.
    #[test]
    fn a_second_load_holds_the_values_against_their_types_too() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("package.velt"), "").unwrap();
        std::fs::write(tmp.path().join("env.d.ts"), "declare const N: number;\n").unwrap();
        let root = tmp.path().join("main.velt");
        std::fs::write(&root, "function main() { const n = N; }\n").unwrap();
        let values = Values([("N".to_string(), "\"one\"".to_string())].into());
        let mut parsed = crate::ParsedFiles::default();
        for load in ["the first", "the second"] {
            let (mut sm, mut diags) = (SourceMap::new(), vec![]);
            let opts = crate::LoadOptions {
                packages: Some(&values),
                parsed: std::mem::take(&mut parsed).into(),
                ..Default::default()
            };
            let mut loaded = crate::load_program(&mut sm, &root, opts, &mut diags).unwrap();
            let said: Vec<&str> = diags.iter().map(|d| d.message.as_str()).collect();
            assert_eq!(said.len(), 1, "{load}: {said:?}");
            assert!(said[0].contains("declared `number`"), "{load}: {said:?}");
            // (A file it took is one it didn't parse.)
            assert_eq!(loaded.state.parses, usize::from(load == "the first"));
            parsed = loaded.parsed(&sm);
        }
    }
}
