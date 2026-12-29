//! Imports of `devDependencies` where a package may not have them
//! (docs/internals/contracts/manifest.md "`devDependencies`"): whoever uses the package doesn't get
//! them, so what it exports, its `entry` and all that these reach import only `dependencies`.
//!
//! [`Loader::check_dev_imports`] looks at the modules of one program, at every check and build;
//! [`unpublishable`] at everything the package exports, before it is published.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};

use velt_common::{Diagnostic, FileId, SourceMap, Span};
use velt_syntax::ast::{self, ItemKind};
use vpm::manifest::{Manifest, DEFAULT_ENTRY, SRC_DIR};

use super::jsx::{first_jsx, runtime_spec};
use super::locate::relative_files;
use super::Loader;

/// An import that is of a dev dependency, wherever it is.
#[derive(Clone)]
pub(super) struct DevImport {
    /// The importing module.
    module: usize,
    /// The dependency.
    name: String,
    span: Span,
}

impl Loader<'_, '_> {
    /// Remember the import `spec` of module `index` when it is of a dev dependency.
    pub(super) fn note_dev_import(
        &mut self,
        index: usize,
        importer: &Path,
        spec: &str,
        span: Span,
    ) {
        let packages = self.opts.packages;
        if let Some(name) = packages.and_then(|p| p.dev_dependency(importer, spec)) {
            self.dev_imports.push(DevImport {
                module: index,
                name,
                span,
            });
        }
    }

    /// Report the dev dependencies that modules import which the program's packages export, or
    /// which those modules reach.
    pub(super) fn check_dev_imports(&mut self) {
        let found = std::mem::take(&mut self.dev_imports);
        let Some(packages) = self.opts.packages.filter(|_| !found.is_empty()) else {
            return;
        };
        let by_path: HashMap<&str, usize> = (self.modules.iter().enumerate())
            .map(|(i, m)| (m.path.as_str(), i))
            .collect();
        let package = |i: usize| packages.package_root(&self.origins[i].0);
        // Module → the exported module it is reached from.
        let mut from: HashMap<usize, usize> = HashMap::new();
        let mut queue: VecDeque<usize> = VecDeque::new();
        for (i, m) in self.modules.iter().enumerate() {
            if !m.is_std && packages.is_exported(&self.origins[i].0) {
                from.insert(i, i);
                queue.push_back(i);
            }
        }
        while let Some(i) = queue.pop_front() {
            let m = &self.modules[i];
            let imports = m.imports.iter().map(|(_, path)| path).chain(&m.jsx_runtime);
            for t in imports.filter_map(|path| by_path.get(path.as_str()).copied()) {
                let own = !self.modules[t].is_std && !from.contains_key(&t);
                if own && package(t) == package(i) {
                    from.insert(t, from[&i]);
                    queue.push_back(t);
                }
            }
        }
        for import in found {
            let Some(&exported) = from.get(&import.module) else {
                continue;
            };
            let root = package(import.module).unwrap_or_default();
            let through =
                (exported != import.module).then(|| shown(&self.origins[exported].0, &root));
            self.diags
                .push(refusal(&import.name, import.span, through.as_deref()));
        }
    }
}

/// The error at the import of the dev dependency `name`; `through` is the exported module that
/// reaches the importing one, when that isn't exported itself.
fn refusal(name: &str, span: Span, through: Option<&str>) -> Diagnostic {
    let message = match through {
        None => format!(
            "`{name}` is a dev dependency, which whoever uses this package doesn't get, and this module is one they can import"
        ),
        Some(module) => format!(
            "`{name}` is a dev dependency, which whoever uses this package doesn't get, and `{module}`, which they can import, needs this module"
        ),
    };
    Diagnostic::error(message, span)
        .with_note(format!(
            "if only the package's own tests and tools need `{name}`, import it in test files or outside `src/`"
        ))
        .with_note(format!(
            "if this needs it, move `{name}` from `devDependencies` to `dependencies` in package.velt"
        ))
}

fn shown(file: &Path, root: &Path) -> String {
    vpm::relpath::relative(&vpm::relpath::absolute(file), root)
}

/// The imports for which the package at `root` can't be published, rendered: every module it
/// exports, its `entry` and what they reach are read, whatever a build's conditions are. Nothing is installed for it, and nothing outside the package read.
pub fn unpublishable(root: &Path) -> Result<Vec<String>, String> {
    let manifest = Manifest::from_dir(root)?;
    if manifest.dev_dependencies.is_empty() {
        return Ok(vec![]);
    }
    let mut walk = Walk {
        root,
        manifest: &manifest,
        seen: BTreeSet::new(),
        queue: VecDeque::new(),
    };
    let mut exported = vec![];
    modules_below(&root.join(SRC_DIR), &mut exported);
    let entry = root.join(&manifest.package.entry);
    if manifest.package.entry != DEFAULT_ENTRY && entry.is_file() {
        exported.push(entry);
    }
    for file in exported {
        walk.add(file, None);
    }
    let mut errors = vec![];
    while let Some((file, through)) = walk.queue.pop_front() {
        let text = std::fs::read_to_string(&file)
            .map_err(|e| format!("cannot read `{}`: {e}", file.display()))?;
        let mut sm = SourceMap::new();
        let name = shown(&file, root);
        let id = sm.add(Path::new(&name), text);
        for (spec, span) in walk.imports(&file, id, &sm) {
            match walk.dev_dependency(&spec) {
                Some(dev) => errors.push(refusal(&dev, span, through.as_deref()).render(&sm)),
                None => {
                    let through = through.clone().unwrap_or_else(|| name.clone());
                    if let Some(next) = walk.file(&file, &spec) {
                        walk.add(next, Some(through.clone()));
                    }
                }
            }
        }
    }
    Ok(errors)
}

/// The modules below `dir` that other packages can import.
fn modules_below(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.is_dir() {
            if vpm::sources::walks_into(&path) {
                modules_below(&path, out);
            }
        } else if vpm::sources::walk_keeps(name) && !vpm::sources::is_test_file(name) {
            out.push(path);
        }
    }
}

/// The files of a package, from the ones it exports.
struct Walk<'a> {
    root: &'a Path,
    manifest: &'a Manifest,
    seen: BTreeSet<PathBuf>,
    /// Each with the exported module that reaches it, unless it is one.
    queue: VecDeque<(PathBuf, Option<String>)>,
}

impl Walk<'_> {
    fn add(&mut self, file: PathBuf, through: Option<String>) {
        let file = vpm::relpath::normalize(&file);
        if self.seen.insert(file.clone()) {
            self.queue.push_back((file, through));
        }
    }

    /// What `file` imports, its JSX runtime too.
    fn imports(&self, file: &Path, id: FileId, sm: &SourceMap) -> Vec<(String, Span)> {
        let opts = vpm::sources::parse_options(file);
        let module = velt_syntax::parse_with(id, sm.get(id).text(), &opts).module;
        let mut found: Vec<(String, Span)> = (module.items.iter())
            .filter_map(|item| match &item.kind {
                ItemKind::Import(i) if !i.from.is_empty() => Some((i.from.clone(), i.from_span)),
                ItemKind::Augment(ast::Augment {
                    module: Some((spec, span)),
                    ..
                }) => Some((spec.clone(), *span)),
                _ => None,
            })
            .collect();
        if let Some(span) = first_jsx(&module) {
            let of_package = self.manifest.jsx.as_ref();
            let of_package = of_package.and_then(|j| j.import_source.as_ref());
            match (&module.jsx_import_source, of_package) {
                (Some(source), _) => found.push((runtime_spec(source), span)),
                // Relative to the package, not to the file.
                (None, Some(source)) if source.starts_with('.') => {
                    let to = self.root.join(source);
                    let from = file.parent().unwrap_or(Path::new(""));
                    let rel = vpm::relpath::relative(&vpm::relpath::normalize(&to), from);
                    found.push((runtime_spec(&format!("./{rel}")), span));
                }
                (None, Some(source)) => found.push((runtime_spec(source), span)),
                (None, None) => {}
            }
        }
        found
    }

    /// The dev dependency `spec` is a module of. An alias of the package's goes before it.
    fn dev_dependency(&self, spec: &str) -> Option<String> {
        let own = spec.starts_with(['.', '#']) || self.alias(spec).is_some();
        if own {
            return None;
        }
        let (deps, dev) = (&self.manifest.dependencies, &self.manifest.dev_dependencies);
        let named = vpm::manifest::prefixes(spec)
            .find(|name| deps.contains_key(*name) || dev.contains_key(*name));
        let name = named.or_else(|| vpm::npm::split_specifier(spec).map(|(name, _)| name))?;
        dev.contains_key(name).then(|| name.to_string())
    }

    fn alias(&self, spec: &str) -> Option<PathBuf> {
        if spec.starts_with(velt_common::std_modules::SPECIFIER_PREFIX) {
            return None;
        }
        vpm::paths::resolve(&self.manifest.paths, spec)
    }

    /// The package's own file that `spec` names in `file`. The variants of a `#name` are below `src/`,
    /// so each is exported itself.
    fn file(&self, file: &Path, spec: &str) -> Option<PathBuf> {
        let module = match spec.starts_with('.') {
            true => file.parent().unwrap_or(Path::new("")).join(spec),
            false => self.root.join(self.alias(spec)?),
        };
        let groups = relative_files(vpm::relpath::normalize(&module));
        let found = groups.into_iter().flatten().find(|f| f.is_file());
        found.filter(|f| f.starts_with(self.root))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::super::tests::{load, messages, Tree};
    use super::*;
    use crate::LoadOptions;

    /// The package `app` with the dependency `json` and the dev dependencies `kit` and `ui`.
    fn app(more: &str) -> Tree {
        let t = Tree::new();
        t.write(
            "app/package.velt",
            &format!(
                "export const pkg: Package = {{ name: \"app\", version: \"1.0.0\", dependencies: {{ json: \"1\" }}, devDependencies: {{ kit: \"1\", ui: \"1\" }}, {more} }};"
            ),
        );
        for name in ["json", "kit", "ui"] {
            t.write(&format!("{name}/src/lib.velt"), "export function f() {}\n");
        }
        t.write("ui/src/jsx-runtime.velt", "export function f() {}\n");
        t
    }

    /// The errors of the program `root` of the package.
    fn errors(t: &Tree, root: &str) -> Vec<String> {
        let mut graph = vpm::PackageGraph::default();
        let deps = ["json", "kit", "ui"].map(|n| (n.to_string(), t.path(n)));
        let added = graph.add("app", &t.path("app"), BTreeMap::from(deps));
        added.dev_dependencies = ["kit", "ui"].map(String::from).into();
        let kit = graph.add("kit", &t.path("kit"), BTreeMap::new());
        kit.dev_dependencies = ["json".to_string()].into();
        let opts = LoadOptions {
            packages: Some(&graph),
            ..Default::default()
        };
        messages(&load(&t.path(root), opts).1)
    }

    /// What [`unpublishable`] says, without the notes.
    fn refused(t: &Tree) -> Vec<String> {
        let all = unpublishable(&t.path("app")).unwrap();
        let first = |e: &String| e.lines().next().unwrap_or_default().to_string();
        all.iter().map(first).collect()
    }

    #[test]
    fn tests_and_tools_import_dev_dependencies() {
        let t = app("");
        let uses = "import { f } from \"kit\";\nimport { f as g } from \"json\";\n";
        t.write("app/src/lib.velt", "import { f } from \"json\";\n");
        for file in [
            "tests/a.velt",
            "tools/gen.velt",
            "src/lib.test.velt",
            "bench/_b.ts",
        ] {
            t.write(
                &format!("app/{file}"),
                &format!("{uses}import \"../src/lib\";\n"),
            );
            assert_eq!(errors(&t, &format!("app/{file}")), [""; 0], "{file}");
        }
        assert_eq!(refused(&t), [""; 0]);
    }

    #[test]
    fn what_a_package_exports_does_not() {
        let t = app("");
        t.write("app/src/deep/a.velt", "\nimport { f } from \"kit\";\n");
        t.write("app/tests/a.velt", "import \"../src/deep/a\";\n");
        let error = "`kit` is a dev dependency, which whoever uses this package doesn't get, and this module is one they can import";
        // Also in the program of a test that imports it.
        assert_eq!(errors(&t, "app/src/deep/a.velt"), [error]);
        assert_eq!(errors(&t, "app/tests/a.velt"), [error]);
        assert_eq!(
            refused(&t),
            [format!("src/deep/a.velt:2:19: error: {error}")]
        );
    }

    #[test]
    fn nor_does_what_that_reaches() {
        let t = app(
            "paths: { \"@in/*\": \"inner/*\" }, imports: { \"#io\": { js: \"./src/io/js.velt\", default: \"./src/io/any.velt\" } }",
        );
        t.write(
            "app/src/lib.velt",
            "export { x } from \"@in/x\";\nimport \"#io\";\n",
        );
        t.write(
            "app/inner/x.velt",
            "import \"./y\";\nexport const x: i64 = 1;\n",
        );
        t.write(
            "app/inner/y.velt",
            "import \"kit\";\nimport \"../src/lib\";\n",
        );
        t.write("app/src/io/js.velt", "import \"kit/lib\";\n");
        t.write("app/src/io/any.velt", "");
        let found = refused(&t);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].starts_with("src/io/js.velt:1:8: "), "{found:?}");
        assert!(found[1].starts_with("inner/y.velt:1:8: "), "{found:?}");
        assert!(found[1].ends_with("and `src/lib.velt`, which they can import, needs this module"));
        t.write("app/src/lib.velt", "import \"../inner/y\";\n");
        let found = errors(&t, "app/src/lib.velt");
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("and `src/lib.velt`, which"), "{found:?}");
    }

    /// A package may have all its files in its root: others import none of them, so only its
    /// `entry` counts.
    #[test]
    fn a_package_without_src_exports_its_entry() {
        let t = app("entry: \"main.velt\"");
        t.write("app/main.velt", "import \"./part\";\n");
        t.write("app/part.velt", "");
        t.write("app/tool.velt", "import \"kit\";\nimport \"./part\";\n");
        assert_eq!(refused(&t), [""; 0]);
        t.write("app/part.velt", "import \"kit\";\n");
        let found = refused(&t);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with("part.velt:1:8: "), "{found:?}");
    }

    #[test]
    fn a_jsx_runtime_is_an_import() {
        let t = app("jsx: { importSource: \"ui\" }");
        t.write(
            "app/src/page.tsx",
            "export function p() {\n  return <p />;\n}\n",
        );
        t.write("app/src/plain.tsx", "export const a: number = 1;\n");
        let found = refused(&t);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].starts_with("src/page.tsx:2:10: error: `ui` is a dev"),
            "{found:?}"
        );
        let pragma = "// @jsxImportSource json\nexport function p() {\n  return <p />;\n}\n";
        t.write("app/src/page.tsx", pragma);
        assert_eq!(refused(&t), [""; 0]);
    }

    #[test]
    fn a_dependencys_dev_dependency_is_named_as_one() {
        let t = app("");
        t.write("kit/src/lib.velt", "import { f } from \"json\";\n");
        t.write("app/tests/a.velt", "import \"kit\";\n");
        let found = errors(&t, "app/tests/a.velt");
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].starts_with("`json` is a dev dependency of `kit`"),
            "{found:?}"
        );
    }
}
