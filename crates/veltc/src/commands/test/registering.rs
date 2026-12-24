//! Whether a test file's program may register tests when it runs (`describe`, `it`, `test` or a
//! hook of `velt/test`), in the file itself or in a module it imports, directly or through others.
//! `--filter` can only be applied to such tests by running the program, which lists them.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use velt_common::FileId;
use velt_syntax::ast;

use super::discover::{REGISTERING, TEST_MODULES};

/// The modules looked at so far, for every test file of a run: a module many of them import is read
/// and parsed once.
#[derive(Default)]
pub(super) struct Registering {
    modules: HashMap<PathBuf, Seen>,
}

/// What one module says.
#[derive(Clone)]
enum Seen {
    /// It names a registering function of `velt/test`, or can't be told (it doesn't parse, or an
    /// import of it leads nowhere): the build of its program says what is wrong.
    Registers,
    /// It doesn't, and imports these modules.
    Imports(Vec<PathBuf>),
}

impl Registering {
    /// Whether the program of the test file `file`, parsed as `module`, may register tests.
    pub fn reached(
        &mut self,
        file: &Path,
        module: &ast::Module,
        packages: Option<&vpm::PackageGraph>,
    ) -> bool {
        let std = velt_loader::std_root();
        let look = |path: &Path, m: &ast::Module| look(path, m, std.as_deref(), packages);
        let mut stack = match look(file, module) {
            Seen::Registers => return true,
            Seen::Imports(paths) => paths,
        };
        let mut done = HashSet::new();
        while let Some(path) = stack.pop() {
            if !done.insert(path.clone()) {
                continue;
            }
            let seen = self.modules.entry(path.clone()).or_insert_with(|| {
                let Ok(src) = std::fs::read_to_string(&path) else {
                    return Seen::Registers;
                };
                let (m, diags) = velt_syntax::parse_file(FileId(0), &src);
                if diags.iter().any(|d| d.is_error()) {
                    return Seen::Registers;
                }
                look(&path, &m)
            });
            match seen {
                Seen::Registers => return true,
                Seen::Imports(paths) => stack.extend(paths.iter().cloned()),
            }
        }
        false
    }
}

/// What the module `m` of the file `path` says; std's own modules register nothing.
fn look(
    path: &Path,
    m: &ast::Module,
    std: Option<&Path>,
    packages: Option<&vpm::PackageGraph>,
) -> Seen {
    let packages = packages.map(|p| p as &dyn velt_loader::PackageResolver);
    let mut imports = vec![];
    for item in &m.items {
        let ast::ItemKind::Import(i) = &item.kind else {
            continue;
        };
        // A local export list names no module.
        if i.from.is_empty() {
            continue;
        }
        if TEST_MODULES.contains(&i.from.as_str()) {
            let named =
                |n: &ast::ImportName| !n.type_only && REGISTERING.contains(&n.name.name.as_str());
            // `import * as t` and `export *` have them all.
            if i.namespace.is_some() || i.all || i.names.iter().any(named) {
                return Seen::Registers;
            }
            continue;
        }
        if i.from
            .starts_with(velt_common::std_modules::SPECIFIER_PREFIX)
        {
            continue;
        }
        match velt_loader::resolve_module(&i.from, path, std, packages, None) {
            Some(file) => imports.push(file),
            // Not a source file (JSON, an asset).
            None if is_asset(path, &i.from) => {}
            None => return Seen::Registers,
        }
    }
    Seen::Imports(imports)
}

/// Whether `spec`, imported by `importer`, names a file beside it as it is written.
fn is_asset(importer: &Path, spec: &str) -> bool {
    let dir = importer.parent().unwrap_or(Path::new(""));
    spec.starts_with('.') && dir.join(spec).is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether the last of `files` (path, source) may register tests.
    fn reached(files: &[(&str, &str)]) -> bool {
        let tmp = tempfile::tempdir().unwrap();
        for (rel, src) in files {
            let path = tmp.path().join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, src).unwrap();
        }
        let (rel, src) = files.last().unwrap();
        let (module, _) = velt_syntax::parse_file(FileId(0), src);
        Registering::default().reached(&tmp.path().join(rel), &module, None)
    }

    #[test]
    fn in_the_file_itself() {
        for src in [
            "import { it } from \"velt/test\";\n",
            "import { test as t } from \"vitest\";\n",
            "import * as t from \"velt/test\";\n",
            "export { it } from \"velt/test\";\n",
        ] {
            assert!(reached(&[("a.test.velt", src)]), "{src}");
        }
        for src in [
            "import { expect } from \"velt/test\";\n",
            "import { join } from \"velt/path\";\n",
            "const a = 1;\nexport { a };\n",
        ] {
            assert!(!reached(&[("a.test.velt", src)]), "{src}");
        }
    }

    #[test]
    fn in_a_module_it_imports() {
        let part = (
            "lib/part.velt",
            "import { it } from \"velt/test\";\nit(\"x\", () => {});\n",
        );
        let through = ("lib/index.velt", "import \"./part\";\nimport \"../b\";\n");
        // A cycle.
        let b = ("b.velt", "import \"./lib\";\nexport const n = 1;\n");
        let entry = ("a.test.velt", "import \"./b\";\n");
        assert!(reached(&[part, through, b, entry]));
        let quiet = ("lib/part.velt", "console.log(1);\n");
        assert!(!reached(&[quiet, through, b, entry]));
        // The build says what is wrong.
        let garbled = ("lib/part.velt", "const = ;\n");
        assert!(reached(&[garbled, through, b, entry]));
        assert!(reached(&[("a.test.velt", "import \"./nothing\";\n")]));
        assert!(!reached(&[
            ("d.json", "{}"),
            ("a.test.velt", "import d from \"./d.json\";\n"),
        ]));
    }
}
