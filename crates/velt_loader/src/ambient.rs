//! Build-time constants and ambient declarations.
//!
//! - **`define`** (the root package's, as Vite's `define`): while a module parses, every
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
//! so is a `define` whose literal is not of the declared type (`boolean`, `string`, `number`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use velt_common::{Diagnostic, FileId, SourceMap};
use velt_syntax::ast::{self, Lit};
use velt_syntax::Ambient;

use super::locate::PackageResolver;

/// Directories below a package that hold no declaration files of its own.
const SKIPPED: &[&str] = &["node_modules", "target", "dist"];

pub(super) struct Ambients {
    /// `define` name → its literal (values that are not literals were reported by the
    /// manifest reader and are left out).
    defines: HashMap<String, Lit>,
    /// The `define` entries as written, for messages.
    written: BTreeMap<String, String>,
    /// Every ambient variable declared so far, with the module it belongs to (`None`: a
    /// global one).
    declared: Vec<(Ambient, Option<FileId>)>,
    /// Package directories whose declaration files have been read.
    read: HashSet<PathBuf>,
    /// The package directory of each directory a module was loaded from ([`package_dir`]): a
    /// program's modules share a few, and finding one looks at every directory above.
    package_dirs: HashMap<PathBuf, Option<PathBuf>>,
}

impl Ambients {
    pub(super) fn new(packages: Option<&dyn PackageResolver>) -> Ambients {
        let written = packages.map(|p| p.defines()).unwrap_or_default();
        let defines = written
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), vpm::manifest::define_literal(v).ok()?)))
            .collect();
        Ambients {
            defines,
            written,
            declared: vec![],
            read: HashSet::new(),
            package_dirs: HashMap::new(),
        }
    }

    /// The defines to parse a module with (`None` when there are none).
    pub(super) fn defines(&self) -> Option<&HashMap<String, Lit>> {
        (!self.defines.is_empty()).then_some(&self.defines)
    }

    /// Record the ambient declarations of loaded module `file`: global when in
    /// `declare global` or when the file has no imports or exports (as in TypeScript), else
    /// the module's own.
    pub(super) fn declared(&mut self, ambient: Vec<Ambient>, file: FileId, is_module: bool) {
        for a in ambient {
            let owner = (!a.global && is_module).then_some(file);
            self.declared.push((a, owner));
        }
    }

    /// Read the declaration files of the package containing module `path`, once per package.
    pub(super) fn read_declarations(&mut self, sm: &mut SourceMap, path: &Path) {
        let dir = path.parent().unwrap_or(Path::new(""));
        let root = match self.package_dirs.get(dir) {
            Some(root) => root.clone(),
            None => {
                let root = package_dir(path);
                self.package_dirs.insert(dir.to_path_buf(), root.clone());
                root
            }
        };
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
            self.declared.extend(global.map(|a| (a, None)));
        }
    }

    /// The errors about ambient constants: used without a `define` (`mentioned(name, in)`:
    /// whether a module refers to `name` without declaring it, any module when `in` is
    /// `None`), or with a `define` of another type than declared. One per name and module it
    /// belongs to, at its first declaration.
    pub(super) fn check(
        &self,
        mentioned: &dyn Fn(&str, Option<FileId>) -> bool,
    ) -> Vec<Diagnostic> {
        let mut out = vec![];
        let mut seen = HashSet::new();
        for (decl, owner) in &self.declared {
            let name = decl.name.name.as_str();
            if !seen.insert((name, *owner)) {
                continue;
            }
            match self.defines.get(name) {
                Some(lit) => {
                    if let Some(declared) = decl.ty.as_ref().and_then(primitive) {
                        let actual = lit_type(lit);
                        if actual != declared && !matches!(actual, "null" | "undefined") {
                            let written = self.written.get(name).map_or("", String::as_str);
                            out.push(Diagnostic::error(
                                format!(
                                    "`{name}` is declared `{declared}`, but its `define` in package.velt is `{written}`, a {actual}"
                                ),
                                decl.span,
                            ));
                        }
                    }
                }
                None if mentioned(name, *owner) => {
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
                            "Velt has no global variables: give it one at build time with `define: {{ {name}: {example} }}` in package.velt (as Vite's `define`)"
                        )),
                    );
                }
                None => {}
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
}
