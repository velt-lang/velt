//! Workspaces (docs/internals/design/workspaces.md): a `velt.workspace.velt` at a repository's root
//! lists member packages by glob. The members share one resolution and one `velt.lock.json` at the
//! workspace root, one `velt` pin and one `registry`, and refer to each other, and to the
//! requirements the workspace writes for them, with `"workspace"`:
//!
//! ```ts ignore
//! import type { Workspace } from "velt/package";
//!
//! export const workspace: Workspace = {
//!   members: ["packages/*", "apps/*"],
//!   velt: "0.2",
//!   dependencies: { json: "1.2" },
//! };
//! ```
//!
//! Everything here reads through [`crate::probe`], so the build stamp sees a workspace file, a
//! member's manifest or a directory a glob listed change.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use velt_common::{Diagnostics, FileId, SourceMap};

use crate::manifest::{Dependency, DetailedDependency, Manifest, INHERITED_VERSION, MANIFEST_FILE};
use crate::npm::workspace::{dirs_with, MAX_DIRS};
use crate::relpath;
use crate::rights::not_to_follow;

mod check;
#[cfg(test)]
mod tests;

/// File name of the workspace file at a workspace root.
pub const WORKSPACE_FILE: &str = "velt.workspace.velt";

/// How member globs are walked: directories with a `package.velt`, never entering build output.
const MEMBER_WALK: (&str, &[&str]) = (MANIFEST_FILE, &["target"]);

/// The decoded `velt.workspace.velt` ([`crate::manifest::read::read_workspace`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceFile {
    /// `members`: globs relative to the workspace root, `!` in front to exclude.
    pub members: Vec<String>,
    /// Where each of `members` is written in the file (byte ranges).
    pub member_spans: Vec<std::ops::Range<u32>>,
    /// `version`: that of every member that says `version: "workspace"`.
    pub version: Option<String>,
    /// `velt`: the toolchain requirement of every member.
    pub toolchain: Option<String>,
    /// `registry`: the registry of every member.
    pub registry: Option<String>,
    /// `registries`: the registry of each root's packages, of every member.
    pub registries: BTreeMap<String, String>,
    /// `dependencies`: the requirements a member's `"workspace"` refers to.
    pub dependencies: BTreeMap<String, Dependency>,
}

/// One member package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// Its root directory (absolute, normalized).
    pub dir: PathBuf,
    /// Its `package.velt`, as written, with the number of its version.
    pub manifest: Manifest,
    /// The text of its `package.velt`, for messages that point into it.
    pub src: String,
}

impl Member {
    /// The member's name.
    pub fn name(&self) -> &str {
        &self.manifest.package.name
    }
}

/// A loaded and checked workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    /// The directory holding `velt.workspace.velt` (absolute, normalized), and the lockfile.
    pub root: PathBuf,
    pub file: WorkspaceFile,
    /// The text of `velt.workspace.velt`, for messages that point into it.
    pub src: String,
    /// The members, sorted by directory.
    pub members: Vec<Member>,
}

/// The nearest directory at or above `start` (absolute) holding a `velt.workspace.velt`. The search ends
/// at one above where another user has a say in the file.
pub fn find_root(start: &Path) -> Option<PathBuf> {
    let root = (start.ancestors()).find(|d| crate::probe::is_file(&d.join(WORKSPACE_FILE)))?;
    let ends = root != start && not_to_follow(start, &root.join(WORKSPACE_FILE));
    (!ends).then(|| root.to_path_buf())
}

/// The directories of the members `file` lists in the workspace at `root`, sorted.
pub(crate) fn member_dirs(root: &Path, file: &WorkspaceFile) -> Vec<PathBuf> {
    let listed = dirs_with(root, &file.members, MEMBER_WALK, MAX_DIRS).dirs;
    let mut dirs: Vec<PathBuf> = listed.iter().map(|d| relpath::normalize(d)).collect();
    dirs.sort();
    dirs
}

/// The file of the workspace that lists the package rooted at `root` as a member (by its globs
/// alone, as an install decides membership), or `None` for a package on its own.
pub fn listing(root: &Path) -> Result<Option<WorkspaceFile>, String> {
    let root = relpath::normalize(&relpath::absolute(root));
    let Some(ws_root) = find_root(&root) else {
        return Ok(None);
    };
    let file = WorkspaceFile::from_path(&ws_root.join(WORKSPACE_FILE))?;
    let listed = velt_toolchain::members::lists(&file.members, &relpath::relative(&root, &ws_root));
    Ok(listed.then_some(file))
}

/// The version of the package in `dir`, whose manifest leaves it to the workspace, or why there is none.
/// The package manager finds it by the same rule (packages/vpm/src/workspace/member_version.velt).
pub fn member_version(dir: &Path) -> Result<String, String> {
    let written = format!("`version` is `\"{INHERITED_VERSION}\"`");
    let at = relpath::normalize(&relpath::absolute(dir));
    // Where there is one all the same, another user has a say in it (`find_root`).
    let none = match (at.ancestors().map(|d| d.join(WORKSPACE_FILE))).find(|f| f.is_file()) {
        Some(file) if find_root(&at).is_none() => format!(
            "{} is not used, as other users of this machine may change it",
            file.display()
        ),
        _ => format!("no folder above has a {WORKSPACE_FILE}"),
    };
    let mut why = format!("{written}, but {none}: write the version here");
    // A link (npm's `node_modules/x`) is no member; what it leads to may be.
    let real = std::fs::canonicalize(&at).map(|d| relpath::plain(&d));
    let real = real.ok().filter(|real| *real != at);
    let mut without: Option<PathBuf> = None;
    for at in std::iter::once(at).chain(real) {
        let Some(root) = find_root(&at) else {
            continue;
        };
        // The same workspace by another name has the same answer, said of the path that was given.
        let same = |w: &PathBuf| std::fs::canonicalize(w).ok() == std::fs::canonicalize(&root).ok();
        if without.as_ref().is_some_and(same) {
            continue;
        }
        let path = root.join(WORKSPACE_FILE);
        let file = WorkspaceFile::from_path(&path)?;
        let shown = path.display();
        if !velt_toolchain::members::lists(&file.members, &relpath::relative(&at, &root)) {
            why = format!("{written}, but {shown} does not list this package in its `members`");
            without = Some(root);
            continue;
        }
        return file.version.ok_or_else(|| {
            format!(
                "{written}, but {shown} has no `version`: add one there, or write the version here"
            )
        });
    }
    Err(why)
}

impl WorkspaceFile {
    /// Read and validate the workspace file at `path`, never past
    /// [`crate::manifest::read::MAX_BYTES`].
    pub fn from_path(path: &Path) -> Result<WorkspaceFile, String> {
        WorkspaceFile::read(path).map(|(file, _)| file)
    }

    /// [`WorkspaceFile::from_path`], with the file's text.
    fn read(path: &Path) -> Result<(WorkspaceFile, String), String> {
        let src = crate::probe::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        if src.len() > crate::manifest::read::MAX_BYTES {
            return Err(format!(
                "{}: the workspace file is larger than {} KiB",
                path.display(),
                crate::manifest::read::MAX_BYTES / 1024
            ));
        }
        let file = crate::manifest::read::read_workspace(FileId(0), &src)
            .map_err(|d| render(path, &src, &d))?;
        Ok((file, src))
    }
}

fn render(path: &Path, src: &str, diags: &Diagnostics) -> String {
    let mut sm = SourceMap::new();
    sm.add(path, src);
    let parts: Vec<String> = diags.iter().map(|d| d.render(&sm)).collect();
    parts.join("\n\n")
}

impl Workspace {
    /// The workspace enclosing `start` (absolute), if there is one.
    pub fn find(start: &Path) -> Result<Option<Workspace>, String> {
        find_root(start)
            .map(|root| Workspace::load(&root))
            .transpose()
    }

    /// Load the workspace rooted at `root`: its file, its members' manifests, and the checks that
    /// need all of them ([`check`]: every glob matches, names are distinct, members leave `velt`
    /// and `registry` to the workspace, depend on each other with `"workspace"` and not in a
    /// cycle). Each problem is reported where it is written.
    pub fn load(root: &Path) -> Result<Workspace, String> {
        let root = relpath::normalize(&relpath::absolute(root));
        let (file, src) = WorkspaceFile::read(&root.join(WORKSPACE_FILE))?;
        let mut report = check::Report::default();
        check::globs(&root, &file, &src, &mut report);
        let mut members = vec![];
        let mut unread = false;
        for dir in member_dirs(&root, &file) {
            let text = crate::probe::read_to_string(&dir.join(MANIFEST_FILE)).unwrap_or_default();
            match Manifest::from_dir(&dir) {
                Ok(manifest) => members.push(Member {
                    dir,
                    manifest,
                    src: text,
                }),
                Err(e) => {
                    unread = true;
                    report.push(e);
                }
            }
        }
        let ws = Workspace {
            root,
            file,
            src,
            members,
        };
        // Who depends on one that can't be read is not to blame.
        if !unread {
            check::members(&ws, &mut report);
        }
        report.finish().map(|()| ws)
    }

    /// `dir` relative to the workspace root, for messages.
    fn shown(&self, dir: &Path) -> String {
        relpath::relative(dir, &self.root)
    }

    /// The member whose root is `dir`.
    pub fn member_at(&self, dir: &Path) -> Option<&Member> {
        let dir = relpath::normalize(&relpath::absolute(dir));
        self.members.iter().find(|m| m.dir == dir)
    }

    /// The member named `name`.
    pub fn member(&self, name: &str) -> Option<&Member> {
        self.members.iter().find(|m| m.name() == name)
    }

    /// `member`'s manifest as resolution and builds use it: `"workspace"` replaced by the member's
    /// directory or the workspace's requirement (paths made absolute), and the workspace's `velt`
    /// and `registry`. [`Workspace::load`] checked that every `"workspace"` has a meaning.
    pub fn effective_manifest(&self, member: &Member) -> Manifest {
        let mut manifest = member.manifest.clone();
        manifest.toolchain = self.file.toolchain.clone();
        manifest.registry = self.file.registry.clone();
        manifest.registries = self.file.registries.clone();
        let dev = manifest.dev_dependencies.iter_mut();
        for (name, dep) in manifest.dependencies.iter_mut().chain(dev) {
            if !dep.is_workspace() {
                continue;
            }
            *dep = match self.member(name) {
                Some(target) => Dependency::Detailed(DetailedDependency {
                    version: None,
                    path: Some(target.dir.to_string_lossy().into_owned()),
                    ..Default::default()
                }),
                None => match &self.file.dependencies[name] {
                    // A local `path` is made absolute here. One beside `git` or `url` names a
                    // directory inside the repository or archive, so it takes the arm below and
                    // stays as written.
                    Dependency::Detailed(d)
                        if d.path.is_some() && d.git.is_none() && d.url.is_none() =>
                    {
                        let path = self.root.join(d.path.as_deref().unwrap_or_default());
                        Dependency::Detailed(DetailedDependency {
                            version: d.version.clone(),
                            path: Some(relpath::normalize(&path).to_string_lossy().into_owned()),
                            ..Default::default()
                        })
                    }
                    other => other.clone(),
                },
            };
        }
        manifest
    }
}
