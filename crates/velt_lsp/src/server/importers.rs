//! Who imports a name that a rename gives another: the files outside the document's program, open or
//! on disk. The rename doesn't change them, so with one it is refused, and also where that can't be told.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use velt_syntax::ast;

use super::Server;
use crate::code_actions::exports::{imports_of, names_module};
use crate::documents::uri_to_path;
use crate::imports::same_file;
use crate::workspace_symbols::SKIPPED_DIRS;
use crate::{analysis, ProgramLoader};

/// At most this many files are named in the refusal.
const NAMED: usize = 3;
/// A folder with more source files isn't looked through: the rename is refused.
const MAX_FILES: usize = if cfg!(test) { 40 } else { 50_000 };

/// The imports of files, by path.
type Files = BTreeMap<PathBuf, Vec<ast::Import>>;

impl Server<'_> {
    /// Refuses a rename to `new` that takes the names `lost` from the exports of modules, if a file other
    /// than those it reaches, `inside`, imports one, or may.
    pub(super) fn no_importer_is_left(
        &self,
        mut lost: Vec<(PathBuf, String)>,
        new: &str,
        inside: Files,
    ) -> Result<(), String> {
        let Some((module, name)) = lost.first().cloned() else {
            return Ok(());
        };
        let Some(mut files) = self.on_disk(&module, &[&name, new]) else {
            return Err(format!(
                "`{name}` is exported, and there are too many files here to say whether another one imports it"
            ));
        };
        for uri in self.docs.uris() {
            if let Some(current) = self.current(&uri) {
                files.insert(uri_to_path(&uri), imports_of(&current.module().ast));
            }
        }
        files.extend(inside.iter().map(|(p, i)| (p.clone(), i.clone())));

        // A module that exports all of another gives the name on, the old one before and the new one after:
        // who has imported another's `new` through it would get this one.
        let mut found: Vec<&Path> = vec![];
        let mut next = 0;
        while next < lost.len() {
            let (module, name) = lost[next].clone();
            next += 1;
            for (path, imports) in &files {
                for import in imports {
                    let takes = |n: &ast::ImportName| n.name.name == name || n.name.name == new;
                    let whole = import.all || import.namespace.is_some();
                    if !(whole || import.names.iter().any(takes))
                        || !may_name(self.loader, path, &import.from, &module)
                    {
                        continue;
                    }
                    let given = (path.clone(), name.clone());
                    if !import.all || import.namespace.is_some() {
                        found.push(path);
                    } else if !lost.contains(&given) {
                        lost.push(given);
                    }
                }
            }
        }
        found.sort_unstable();
        found.dedup();
        found.retain(|path| !inside.contains_key(*path));
        if !found.is_empty() {
            // What the rename reaches may have another path here, below a link.
            let real = |path: &Path| path.canonicalize().ok();
            let reached: HashSet<PathBuf> = inside.keys().filter_map(|p| real(p)).collect();
            found.retain(|path| !real(path).is_some_and(|p| reached.contains(&p)));
        }
        if found.is_empty() {
            return Ok(());
        }
        let shown = |path: &&Path| {
            let below = self.roots.iter().find_map(|r| path.strip_prefix(r).ok());
            format!("`{}`", below.unwrap_or(path).display())
        };
        let mut named: Vec<String> = found.iter().take(NAMED).map(shown).collect();
        if found.len() > NAMED {
            named.push(format!("{} more", found.len() - NAMED));
        }
        Err(format!(
            "`{name}` is exported, and a rename from here would not reach the files that import it: {}",
            named.join(", ")
        ))
    }

    /// What the source files import that have one of `names` in their text or take all of a module: those
    /// below the workspace's folders, and where `module` is in none, those of its workspace or package, or
    /// else beside it. `None`: too many.
    fn on_disk(&self, module: &Path, names: &[&str]) -> Option<Files> {
        let mut paths = vec![];
        for root in &self.roots {
            sources(root, true, &mut paths).then_some(())?;
        }
        if !self.roots.iter().any(|r| module.starts_with(r)) {
            let dir = module.parent()?;
            let package = vpm::manifest::find_package_root(dir);
            let whole = package.as_deref().map(|p| {
                let outer = vpm::workspace::find_root(p);
                outer.unwrap_or_else(|| p.to_path_buf())
            });
            sources(whole.as_deref().unwrap_or(dir), whole.is_some(), &mut paths).then_some(())?;
        }
        let imports = |path: PathBuf| {
            let text = std::fs::read_to_string(&path).ok()?;
            let may = takes_all(&text) || names.iter().any(|n| text.contains(n));
            may.then(|| {
                let parsed = analysis::parsed(&path, &text);
                (path, imports_of(&parsed.modules[0].ast))
            })
        };
        Some(paths.into_iter().filter_map(imports).collect())
    }
}

/// May the relative `spec` name the module at `module`, by its last part alone? Most don't, and are told
/// without a look at the disk.
fn may_end_so(spec: &str, module: &Path) -> bool {
    let last = spec.rsplit('/').next().unwrap_or(spec);
    let is = |name: Option<&std::ffi::OsStr>| {
        let name = name.unwrap_or_default().to_string_lossy().to_lowercase();
        // (On some systems `./Names` finds `names.velt`.) Any extension: that is the loader's to say.
        let last = last.to_lowercase();
        let rest = last.strip_prefix(&name);
        rest.is_some_and(|r| r.is_empty() || r.starts_with('.'))
    };
    let index = module.file_stem().is_some_and(|s| s == "index");
    is(module.file_stem())
        || index
            && (["", ".", ".."].contains(&last) || is(module.parent().and_then(Path::file_name)))
}

/// May `text` have an `import * as` or an `export * from`? Most files have a `*` for something else.
fn takes_all(text: &str) -> bool {
    text.split('*').skip(1).any(|after| {
        let after = after.trim_start();
        ["as", "from", "//"].iter().any(|w| after.starts_with(w)) || after == "/"
    })
}

/// Adds the source files in `dir`, and `below` it, to `out`; whether that is all of them.
fn sources(dir: &Path, below: bool, out: &mut Vec<PathBuf>) -> bool {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    for path in entries.map(|e| e.path()) {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.is_dir() {
            // (A link may lead back up.)
            let own = !name.starts_with('.') && !SKIPPED_DIRS.contains(&name) && !path.is_symlink();
            if below && own && !sources(&path, below, out) {
                return false;
            }
        } else if vpm::sources::is_source_file(&path) {
            if out.len() == MAX_FILES {
                return false;
            }
            out.push(path);
        }
    }
    true
}

/// Is the module at `module` what `spec` in the file at `from` names? Where the loader doesn't find any, as
/// for a package that isn't installed here, whatever it may be is.
fn may_name(loader: &dyn ProgramLoader, from: &Path, spec: &str, module: &Path) -> bool {
    if spec.starts_with('.') && !may_end_so(spec, module) {
        return false;
    }
    if let Some(file) = loader.resolve_module(spec, from) {
        return same_file(&file, module);
    }
    if spec.starts_with('.') {
        return names_module(from, spec, module);
    }
    let package = |p: &Path| p.parent().and_then(vpm::manifest::find_package_root);
    let manifest = |root: &Path| {
        vpm::manifest::Manifest::from_path(&root.join(vpm::manifest::MANIFEST_FILE)).ok()
    };
    let (Some(own), theirs) = (package(module), package(from)) else {
        return false;
    };
    if theirs.as_ref() == Some(&own) {
        // A `#name`, or an alias of `paths`.
        let alias = |m: vpm::manifest::Manifest| vpm::paths::resolve(&m.paths, spec).is_some();
        return spec.starts_with('#') || manifest(&own).is_none_or(alias);
    }
    manifest(&own).is_none_or(|m| {
        let rest = spec.strip_prefix(m.package.name.as_str());
        rest.is_some_and(|r| r.is_empty() || r.starts_with('/'))
    })
}

#[test]
fn a_relative_import_is_told_by_its_last_part() {
    let names = Path::new("src/names.velt");
    for spec in ["./names", "../src/names", "./names.js", "./Names"] {
        assert!(may_end_so(spec, names), "{spec}");
    }
    for spec in ["./name", "./names/index", "..", "./names2"] {
        assert!(!may_end_so(spec, names), "{spec}");
    }
    let index = Path::new("src/ui/index.velt");
    for spec in ["./ui", "./ui/index", ".", "..", "./"] {
        assert!(may_end_so(spec, index), "{spec}");
    }
}

#[test]
fn a_file_that_may_take_all_of_a_module_is_parsed() {
    for text in [
        "import * as a from \"./a\"",
        "export *\n  from \"./a\"",
        "export * /* all */ from \"./a\"",
        "export * // all\n from \"./a\"",
    ] {
        assert!(takes_all(text), "{text}");
    }
    assert!(!takes_all("/** Twice. */\nconst b = a * 2; // 2 * a"));
}
