//! What is said after the errors of a program when some are in a package of velt's repository that
//! is at another release's tag than this velt's: such a package was written for that release's
//! language, and after an update of velt it is its tag in package.velt that has to change, not the
//! files the errors name.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use velt_common::Diagnostic;
use vpm::graph::GraphPackage;
use vpm::other_release::{Now, DATABASES};

use super::{BuildOptions, Session};

/// A package at another release's tag: where its files are, and what is said when one has errors.
pub struct OtherRelease {
    root: PathBuf,
    says: String,
}

/// Those of the packages of `opts`.
pub(super) fn of(opts: &BuildOptions) -> Vec<OtherRelease> {
    let packages = opts.packages.as_ref().map_or(&[][..], |g| g.packages());
    (packages.iter())
        .filter_map(|p| {
            let vpm::other_release::OtherRelease { tag, velt, now } = p.other_release.as_ref()?;
            let name = &p.name;
            let file = written_in(packages, name);
            // By its `velt` field the project may be an older velt's, which a plain `velt update` is then.
            let update = format!("velt +{} update", velt.trim_start_matches('v'));
            let of = format!("is the package of velt {tag}, and this is velt {velt}");
            let says = match (needed_through(packages, &p.root), now) {
                (None, Now::Released) => {
                    format!("`{name}` {of}: write `tag: \"{velt}\"` for it in {file}, or run `{update}`")
                }
                (None, Now::Renamed(to)) => format!(
                    "`{name}` of velt {tag} is now `{to}`: write that name for it in {file} and in \
                     the imports, then run `{update}`"
                ),
                (None, Now::Moved(to)) => format!(
                    "`{name}` of velt {tag} has moved to {DATABASES} and is now `{to}`: take this \
                     entry out of {file}, run `{update}`, then `velt add {to}`, and import from \"{to}\""
                ),
                (None, Now::Gone) => format!("`{name}` {of}, which has no such package"),
                (Some(by), _) => format!(
                    "`{name}`, which `{by}` needs, {of}: name a `{by}` made for velt {velt} in package.velt"
                ),
            };
            let root = p.root.clone();
            Some(OtherRelease { root, says })
        })
        .collect()
}

/// The file that names the program's own dependency `name`: its workspace's, for one it calls `"workspace"`.
fn written_in(packages: &[GraphPackage], name: &str) -> &'static str {
    let of_workspace = || {
        let root = &packages.first()?.root;
        let workspace = vpm::workspace::Workspace::find(root).ok()??;
        let member = workspace.member_at(root)?;
        let (_, dependency) = (member.manifest.own_dependencies()).find(|(n, _)| *n == name)?;
        Some(dependency.is_workspace())
    };
    match of_workspace() {
        Some(true) => vpm::workspace::WORKSPACE_FILE,
        _ => vpm::manifest::MANIFEST_FILE,
    }
}

/// The dependency in the program's own package.velt that brings the package at `root` with it;
/// `None` when that is named there itself.
fn needed_through<'a>(packages: &'a [GraphPackage], root: &Path) -> Option<&'a str> {
    // The program's own package is the first.
    let own = &packages.first()?.dependencies;
    if own.values().any(|d| d == root) {
        return None;
    }
    let brings = |from: &PathBuf| {
        let (mut seen, mut next) = (BTreeSet::new(), vec![from]);
        while let Some(at) = next.pop() {
            if at == root {
                return true;
            }
            if seen.insert(at) {
                let here = packages.iter().filter(|p| p.root == *at);
                next.extend(here.flat_map(|p| p.dependencies.values()));
            }
        }
        false
    };
    let (name, _) = own.iter().find(|(_, from)| brings(from))?;
    Some(name)
}

/// A line for each of these packages that one of the session's errors is in.
pub(super) fn said(sess: &Session) -> Vec<String> {
    let file = |d: &Diagnostic| {
        let at = d.labels.first()?.span.file;
        sess.sm
            .files()
            .nth(at.0 as usize)
            .map(|(_, f)| f.path.as_path())
    };
    let has_errors = |p: &&OtherRelease| {
        let mut errors = sess.diagnostics.iter().filter(|d| d.is_error());
        errors.any(|d| file(d).is_some_and(|f| f.starts_with(&p.root)))
    };
    (sess.other_releases.iter())
        .filter(has_errors)
        .map(|p| format!("note: {}", p.says))
        .collect()
}
