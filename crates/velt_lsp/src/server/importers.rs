//! Who imports a name that a rename gives another: the files outside the programs it has been made in, open or
//! on disk. It is made in theirs next ([`super::renames`]).
//!
//! A file is known by its real path, whatever links lead to it, and every source file of the workspace is
//! looked at ([`super::sources`]). What can't be told is a no: a folder that can't be read, a module that a
//! link leads to, an import that isn't resolved here and may be of the module, a file that doesn't parse and
//! has the name as a word.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use velt_syntax::ast;

use super::sources::{real, Sources};
use super::Server;
use crate::code_actions::exports::{imports_of, is_path_of, named_path};
use crate::imports::same_file;
use crate::rename::parsed_as;
use crate::ProgramLoader;

/// At most this many files are named in the refusal.
const NAMED: usize = 3;

/// What a file imports: its imports, or its text where that has errors.
enum Says {
    Imports(Vec<ast::Import>),
    Words(String),
}

impl Server<'_> {
    /// The files, other than those `inside`, that import one of the names `lost`, which modules no longer
    /// export after a rename to `new`, or may; or why they can't be told.
    pub(super) fn importers(
        &self,
        mut lost: Vec<(PathBuf, String)>,
        new: &str,
        inside: Vec<(PathBuf, Vec<ast::Import>)>,
    ) -> Result<Vec<PathBuf>, String> {
        let Some((module, name)) = lost.first().cloned() else {
            return Ok(vec![]);
        };
        let unknown = |why: String| {
            format!("`{name}` is exported, and which files import it can't be told: {why}")
        };
        let sources = Sources::of(&self.roots, &module).map_err(unknown)?;
        let reached: HashSet<PathBuf> = inside.iter().map(|(p, _)| real(p)).collect();
        let open: HashMap<PathBuf, (PathBuf, String)> = (self.docs.overlay().into_iter())
            .map(|(path, text)| (real(&path), (path, text)))
            .collect();
        let mut files: BTreeMap<PathBuf, Says> = BTreeMap::new();
        for path in &sources.files {
            // (A file that is no link is at its real path.)
            let is_open =
                open.contains_key(path) || path.is_symlink() && open.contains_key(&real(path));
            if !is_open {
                let text = match std::fs::read_to_string(path) {
                    Ok(text) => text,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(e) => return Err(unknown(format!("`{}`: {e}", self.shown(path)))),
                };
                files.extend(says(path, text, &[&name, new]).map(|s| (path.clone(), s)));
            }
        }
        for (path, text) in open.into_values() {
            files.extend(says(&path, text, &[&name, new]).map(|s| (path, s)));
        }
        for (path, imports) in inside {
            files.entry(path).or_insert(Says::Imports(imports));
        }

        // A module that exports all of another gives the name on, the old one before and the new one after:
        // who has imported another's `new` through it would get this one.
        let mut found: BTreeMap<PathBuf, &Path> = BTreeMap::new();
        let mut next = 0;
        while next < lost.len() {
            let (module, name) = lost[next].clone();
            next += 1;
            if let Some(link) = sources.link_to(&module) {
                return Err(unknown(format!(
                    "`{}` is also reached through the link `{}`",
                    self.shown(&module),
                    self.shown(link)
                )));
            }
            let ends = sources.ends(&module);
            for (path, says) in &files {
                let names = |spec: &str| {
                    let may = !spec.starts_with('.') || may_end_so(spec, &ends);
                    let from = || sources.places(path).into_iter();
                    may && from().any(|from| may_name(self.loader, &from, spec, &module))
                };
                let imports = match says {
                    Says::Imports(imports) => imports,
                    Says::Words(text) => {
                        if has_word(text, &name) && !reached.contains(&real(path)) {
                            return Err(unknown(format!(
                                "`{}` has a syntax error and names `{name}`",
                                self.shown(path)
                            )));
                        }
                        let has = takes_all(text) || text.contains(new);
                        if has && specs(text).any(names) {
                            found.insert(real(path), path);
                        }
                        continue;
                    }
                };
                for import in imports {
                    let takes = |n: &ast::ImportName| n.name.name == name || n.name.name == new;
                    let whole = import.all || import.namespace.is_some();
                    if !(whole || import.names.iter().any(takes)) || !names(&import.from) {
                        continue;
                    }
                    let given = (path.clone(), name.clone());
                    if !import.all || import.namespace.is_some() {
                        found.insert(real(path), path);
                    } else if !lost.contains(&given) {
                        lost.push(given);
                    }
                }
            }
        }
        found.retain(|real, _| !reached.contains(real));
        Ok(found.into_values().map(Path::to_path_buf).collect())
    }

    /// Why a rename of `name` is refused: it would leave `files` behind, which import it.
    pub(super) fn left_behind(&self, name: &str, files: &[PathBuf]) -> String {
        let mut named: Vec<String> = (files.iter().take(NAMED))
            .map(|path| format!("`{}`", self.shown(path)))
            .collect();
        if files.len() > NAMED {
            named.push(format!("{} more", files.len() - NAMED));
        }
        format!(
            "`{name}` is exported, and a rename from here would not reach the files that import it: {}",
            named.join(", ")
        )
    }

    /// `path` below the workspace's folder that has it.
    pub(super) fn shown(&self, path: &Path) -> String {
        let below = |root: &PathBuf| {
            let below = path.strip_prefix(root).ok().map(Path::to_path_buf);
            below.or_else(|| Some(path.strip_prefix(real(root)).ok()?.to_path_buf()))
        };
        let below = self.roots.iter().find_map(below);
        below.as_deref().unwrap_or(path).display().to_string()
    }
}

/// What the file at `path` with `text` imports, if it may import all of a module or has one of `names` in it.
fn says(path: &Path, text: String, names: &[&str]) -> Option<Says> {
    if !takes_all(&text) && !names.iter().any(|n| text.contains(n)) {
        return None;
    }
    Some(match parsed_as(path, &text) {
        (module, 0) => Says::Imports(imports_of(&module)),
        _ => Says::Words(text),
    })
}

/// Is the module at `module` what `spec` in the file at `from` names? Where the loader doesn't find any, as
/// for a package that isn't installed here, whatever it may be is.
fn may_name(loader: &dyn ProgramLoader, from: &Path, spec: &str, module: &Path) -> bool {
    if let Some(file) = loader.resolve_module(spec, from) {
        return same_file(&file, module);
    }
    if spec.starts_with('.') {
        // (`./other` may be a link to the folder of an `index`.)
        let folder = from.parent().map(|dir| real(&dir.join(spec)));
        let index = module.file_stem().is_some_and(|s| s == "index");
        // The one may be known by a path with a link in it and the other by its real one.
        let is_named =
            |path: PathBuf| is_path_of(&path, module) || is_path_of(&real(&path), &real(module));
        return named_path(from, spec).is_some_and(is_named)
            || index && folder.as_deref() == real(module).parent();
    }
    let package = |p: &Path| p.parent().and_then(vpm::manifest::find_package_root);
    let manifest = |root: &Path| {
        vpm::manifest::Manifest::from_path(&root.join(vpm::manifest::MANIFEST_FILE)).ok()
    };
    let (Some(own), theirs) = (package(&real(module)), package(&real(from))) else {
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

/// May the relative `spec` name a module that `ends` ([`Sources::ends`]) are the names of, by its last part alone? Most don't,
/// and are told without a look at the disk.
fn may_end_so(spec: &str, ends: &HashSet<String>) -> bool {
    // (On some systems `./Names` finds `names.velt`.) Any extension: that is the loader's to say.
    let last = spec.rsplit('/').next().unwrap_or(spec).to_lowercase();
    let mut cuts = last.match_indices('.').map(|(at, _)| &last[..at]);
    ends.contains(&last) || cuts.any(|stem| ends.contains(stem))
}

/// Is `word` in `text`, and no part of a longer name?
fn has_word(text: &str, word: &str) -> bool {
    let of_name = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    text.match_indices(word).any(|(at, _)| {
        !text[..at].ends_with(of_name) && !text[at + word.len()..].starts_with(of_name)
    })
}

/// May `text` have an `import * as` or an `export * from`? Most files have a `*` for something else.
fn takes_all(text: &str) -> bool {
    text.split('*').skip(1).any(|after| {
        let after = after.trim_start();
        ["as", "from", "//"].iter().any(|w| after.starts_with(w)) || after == "/"
    })
}

/// What stands in quotes in `text` and may name a module.
fn specs(text: &str) -> impl Iterator<Item = &str> {
    let quoted = text.split(['"', '\'']);
    quoted.filter(|s| !s.is_empty() && !s.contains(char::is_whitespace))
}

#[test]
fn a_relative_import_is_told_by_its_last_part() {
    let ends = |of: &[&str]| of.iter().map(|e| e.to_string()).collect::<HashSet<_>>();
    let names = ends(&["names", "a.test"]);
    for spec in [
        "./names",
        "../src/names",
        "./names.js",
        "./Names",
        "./a.test",
    ] {
        assert!(may_end_so(spec, &names), "{spec}");
    }
    for spec in ["./name", "./names/index", "..", "./names2", "./a"] {
        assert!(!may_end_so(spec, &names), "{spec}");
    }
    let index = ends(&["index", "ui", "", ".", ".."]);
    for spec in ["./ui", "./ui/index", ".", "..", "./"] {
        assert!(may_end_so(spec, &index), "{spec}");
    }
}

#[test]
fn a_word_is_no_part_of_a_name() {
    for text in ["make", "x.make()", "{make}", "remake make"] {
        assert!(has_word(text, "make"), "{text}");
    }
    for text in ["", "remake", "makes", "make_", "$make", "make2"] {
        assert!(!has_word(text, "make"), "{text}");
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
