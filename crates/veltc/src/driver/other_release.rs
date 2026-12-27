//! What is said before the errors of a program when some are in a package of velt's repository that
//! is at another release's tag than this velt's: such a package was written for that release's
//! language, and after an update of velt it is its tag in package.velt that has to change, not the
//! files the errors name.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use velt_common::Diagnostic;
use vpm::graph::GraphPackage;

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
            let vpm::with_std::OtherRelease { tag, velt } = p.other_release.as_ref()?;
            let name = &p.name;
            let says = match needed_through(packages, &p.root) {
                None => format!(
                    "`{name}` is the package of velt {tag}, and this is velt {velt}: write \
                     `tag: \"{velt}\"` for it in package.velt"
                ),
                Some(by) => format!(
                    "`{name}`, which `{by}` needs, is the package of velt {tag}, and this is velt \
                     {velt}: name a `{by}` made for velt {velt} in package.velt"
                ),
            };
            let root = p.root.clone();
            Some(OtherRelease { root, says })
        })
        .collect()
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
