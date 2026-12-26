//! An import of a std module is resolved once: what a specifier names there depends on the
//! importer only by its directory, and only for a relative one, so the second module that imports
//! it gets the same module without the candidates, the directory listings and the paths' keys being
//! looked at again (std's modules import each other thousands of times per load, a few hundred
//! modules).

use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::path::Path;

use velt_common::Span;

use super::locate::Origin;
use super::Loader;

/// The module each specifier std's modules import names, by the importer's directory (empty for a
/// specifier that isn't relative).
#[derive(Default)]
pub(super) struct StdImports(
    HashMap<OsString, HashMap<String, usize>, foldhash::fast::RandomState>,
);

#[cfg(test)]
thread_local! {
    /// How many imports of std's modules were resolved (tests).
    static RESOLVED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Loader<'_, '_> {
    /// Load what module `index` imports as `spec`, unless it is loaded, and queue it: its index,
    /// or `None` with the error reported. `written`: the import is the source's, not one the
    /// compiler adds.
    pub(super) fn import(
        &mut self,
        index: usize,
        spec: &str,
        span: Span,
        written: bool,
        queue: &mut VecDeque<usize>,
    ) -> Option<usize> {
        let (importer, from) = &self.origins[index];
        if !matches!(from, Origin::Std(_)) {
            return self.import_anew(index, spec, span, written, queue);
        }
        let dir = match spec.starts_with('.') {
            true => importer.parent().unwrap_or(Path::new("")).as_os_str(),
            false => Default::default(),
        };
        if let Some(&found) = self.std_imports_done.0.get(dir).and_then(|m| m.get(spec)) {
            return Some(found);
        }
        let dir = dir.to_os_string();
        #[cfg(test)]
        RESOLVED.with(|n| n.set(n.get() + 1));
        let said = self.diags.len();
        let found = self.import_anew(index, spec, span, written, queue)?;
        // One with a warning gives it at each import.
        if self.diags.len() == said {
            let of_dir = self.std_imports_done.0.entry(dir).or_default();
            of_dir.insert(spec.to_string(), found);
        }
        Some(found)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{load, messages, paths, Tree};
    use super::RESOLVED;
    use crate::LoadOptions;

    /// Four modules in two folders import one by its `velt/` path, and `./part`, which is another
    /// file in each folder: each is resolved once, and each folder's modules get their own `part`.
    #[test]
    fn std_s_modules_resolve_what_they_import_once() {
        let t = Tree::new();
        let import = "import { x } from \"velt/x\";\nimport { part } from \"./part\";\n";
        t.write("std/prelude/index.velt", "import \"./core\";\n");
        t.write(
            "std/prelude/core.velt",
            "export function id(): i64 { return 0; }\n",
        );
        t.write("std/x.velt", "export function x() {}\n");
        for dir in ["a", "b"] {
            t.write(
                &format!("std/{dir}/part.velt"),
                "export function part() {}\n",
            );
            t.write(
                &format!("std/{dir}/two.velt"),
                &format!("{import}export function two() {{}}\n"),
            );
            t.write(
                &format!("std/{dir}/index.velt"),
                &format!("{import}import {{ two }} from \"./two\";\nexport function one() {{}}\n"),
            );
        }
        let main = "import { one } from \"velt/a\";\nimport { one as other } from \"velt/b\";\n\
            function main() {}\n";
        let root = t.write("p/main.velt", main);
        let opts = LoadOptions {
            std_root: Some(t.path("std")),
            ..Default::default()
        };
        let before = RESOLVED.with(|n| n.get());
        let (l, diags, _) = load(&root, opts);
        assert!(diags.is_empty(), "{:?}", messages(&diags));
        // `velt/x`, and `./part` and `./two` in each folder.
        assert_eq!(RESOLVED.with(|n| n.get()) - before, 5);
        let mut loaded = paths(&l);
        loaded.sort();
        let want = [
            "main",
            "std/a",
            "std/a/part",
            "std/a/two",
            "std/b",
            "std/b/part",
            "std/b/two",
            "std/prelude/core",
            "std/x",
        ];
        assert_eq!(loaded, want);
        for m in l.modules.iter().filter(|m| m.path.ends_with("/two")) {
            let part = m.imports.iter().find(|(spec, _)| spec == "./part");
            let own = m.path.replace("/two", "/part");
            assert_eq!(part.map(|(_, path)| path), Some(&own));
        }
    }
}
