//! What the texts of a program call its files: the place a panic or an uncaught error names
//! (`src/main.velt:5:39`). They are compiled into the program, so they say nothing of the machine
//! that built it, and the same sources in another folder give the same program (#7636).
//!
//! A path the build was given is shown as it was given, when it is relative: what a terminal in that
//! folder opens. An absolute one, as every file of another package has, is shown
//! - from the folder of the workspace, for a file of one of its members (`levels/src/lib.velt`);
//! - from the package's folder, for a file of the program's own package outside a workspace;
//! - with the package's name before it, for one that was fetched, a path dependency outside the
//!   workspace and an npm package (`levels/src/lib.velt`, `@acme/ui/src/index.ts`);
//! - from the root file's folder, for a file of no package; by its last folder and its name, where
//!   the way there leads through the user's own folder or the disk's root (by its name alone in a
//!   user's own folder, which has the user's name).
//!
//! Std's are the lowering's to name (`std/…`). Debug information keeps the paths as they are.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use vpm::relpath::{absolute, plain, relative};

const NPM_DIR: &str = "node_modules";

/// The names of a build's files (module docs).
pub(super) struct ShownPaths<'a> {
    packages: Option<&'a vpm::PackageGraph>,
    /// The root file's folder.
    dir: PathBuf,
    /// The user's own folder.
    home: Option<PathBuf>,
    /// By folder of a file: the folder its files are shown from, and what comes before.
    known: RefCell<HashMap<PathBuf, (PathBuf, String)>>,
}

impl<'a> ShownPaths<'a> {
    pub(super) fn new(packages: Option<&'a vpm::PackageGraph>, input: &Path) -> ShownPaths<'a> {
        let input = plain(&absolute(input));
        ShownPaths {
            packages,
            dir: input.parent().map_or_else(PathBuf::new, Path::to_path_buf),
            home: std::env::home_dir().filter(|h| h.is_absolute()),
            known: RefCell::default(),
        }
    }

    /// What `path` is called; `None` for one shown as it is.
    pub(super) fn of(&self, path: &Path) -> Option<String> {
        if !path.is_absolute() {
            return None;
        }
        let path = &plain(path);
        let dir = path.parent()?;
        let mut known = self.known.borrow_mut();
        let (from, before) = match known.get(dir) {
            Some(k) => k,
            None => known.entry(dir.to_path_buf()).or_insert(self.base(path)),
        };
        // Of another drive: nothing leads there.
        if path.components().next() != from.components().next() {
            return Some(path.file_name()?.to_string_lossy().into_owned());
        }
        let shown = relative(path, from);
        match shown.starts_with("..") && self.is_far(path, from) {
            true => Some(self.last_two(path)),
            false => Some(format!("{before}{shown}")),
        }
    }

    /// Do `file` and the folder `from` share no folder below the user's own, or none at all? The way
    /// from one to the other names folders of this machine then.
    fn is_far(&self, file: &Path, from: &Path) -> bool {
        let shared = from.ancestors().find(|a| file.starts_with(a));
        shared.is_none_or(|a| {
            a.parent().is_none() || self.home.as_ref().is_some_and(|h| h.starts_with(a))
        })
    }

    /// The last folder of `file` and its name; the name alone where that folder is a user's own, whose
    /// name is the user's, or one above it.
    fn last_two(&self, file: &Path) -> String {
        let of_a_user = |folder: &Path| {
            self.home.as_ref().is_some_and(|h| {
                h.starts_with(folder) || h.parent().is_some_and(|all| folder.parent() == Some(all))
            })
        };
        let folder = file.parent().filter(|f| !of_a_user(f));
        let last = [folder.and_then(Path::file_name), file.file_name()];
        let last = last.into_iter().flatten().map(|n| n.to_string_lossy());
        last.collect::<Vec<_>>().join("/")
    }

    /// The folder `file` is shown from, and what comes before.
    fn base(&self, file: &Path) -> (PathBuf, String) {
        let named = |dir: &Path, name: &str| (dir.to_path_buf(), format!("{name}/"));
        if let Some((dir, name)) = npm_package(file) {
            return named(&dir, &name);
        }
        let Some(package) = self.packages.and_then(|g| g.package_of(file)) else {
            return match manifest_name(file) {
                Some((dir, _)) if self.dir.starts_with(&dir) => (dir, String::new()),
                Some((dir, name)) => named(&dir, &name),
                None => (self.dir.clone(), String::new()),
            };
        };
        // As `file` spells it: the package's root may be reached through a link.
        let spelled = [
            Some(package.root.clone()),
            std::fs::canonicalize(&package.root).ok(),
        ];
        let mut spelled = spelled.into_iter().flatten().map(|r| plain(&r));
        let Some(root) = spelled.find(|r| file.starts_with(r)) else {
            return named(file.parent().unwrap_or(file), &package.name);
        };
        if package.fetched {
            return named(&root, &package.name);
        }
        let own = |p: &vpm::graph::GraphPackage| p.root == package.root;
        let listed = vpm::workspace::listing(&root).is_ok_and(|w| w.is_some());
        match vpm::workspace::find_root(&root).filter(|_| listed) {
            Some(workspace) => (workspace, String::new()),
            None if self
                .packages
                .and_then(|g| g.packages().first())
                .is_some_and(own) =>
            {
                (root, String::new())
            }
            None => named(&root, &package.name),
        }
    }
}

/// The npm package `file` is of by its path: the last `node_modules/<name>` or
/// `node_modules/@<scope>/<name>` of it, and that name.
fn npm_package(file: &Path) -> Option<(PathBuf, String)> {
    let modules = (file.ancestors()).find(|a| a.file_name().is_some_and(|n| n == NPM_DIR))?;
    let below = file.strip_prefix(modules).ok()?;
    let mut parts = below.components().map(|c| c.as_os_str().to_string_lossy());
    let first = parts.next()?.into_owned();
    let name = match first.starts_with('@') {
        true => format!("{first}/{}", parts.next()?),
        false => first,
    };
    Some((modules.join(&name), name))
}

/// The npm package `file` is of by the nearest `package.json` that names one: a member of an npm
/// workspace, which `node_modules` has a link to.
fn manifest_name(file: &Path) -> Option<(PathBuf, String)> {
    file.ancestors().skip(1).find_map(|dir| {
        let text = vpm::probe::read_to_string(&dir.join("package.json")).ok()?;
        let json: serde_json::Value = serde_json::from_str(&text).ok()?;
        let name = json.get("name")?.as_str()?;
        Some((dir.to_path_buf(), name.to_string()))
    })
}

#[cfg(test)]
#[path = "shown_paths_tests.rs"]
mod tests;
