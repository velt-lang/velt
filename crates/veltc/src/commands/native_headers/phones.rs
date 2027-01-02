//! The entries of phones in a package's record: the headers of Android's C library come with its NDK,
//! those of iOS with Xcode, so an author's machine may have neither. An entry made on another machine
//! is kept while the package is what it was then.

use std::path::Path;

use vpm::c_headers::{CHeaders, FILE};

use crate::driver::{BuildError, Session};
use crate::native::{header_target, headers_machine, headers_missing};
use crate::style;

/// A phone's target, and one whose entry changes when the package's declarations do.
const PHONES: [(&str, &str); 4] = [
    ("aarch64-linux-android", "aarch64-unknown-linux-gnu"),
    ("x86_64-linux-android", "x86_64-unknown-linux-gnu"),
    ("aarch64-apple-ios", "aarch64-apple-darwin"),
    ("aarch64-apple-ios-sim", "aarch64-apple-darwin"),
];

/// Adds the phones' entries to `record`, which has the other targets', for the package at `root`. `Err`
/// for a check that fails for a phone in the package's `native.targets`; one that isn't there may not be
/// meant for it, and is left out with a warning.
pub(super) fn record(root: &Path, record: &mut CHeaders) -> Result<(), String> {
    let before = CHeaders::read(root).ok().flatten().unwrap_or_default();
    let promised = vpm::manifest::Manifest::from_dir(root)?.c_targets;
    let mut missing: Vec<(&str, Vec<&str>)> = vec![];
    for (target, like) in PHONES {
        if headers_missing(target) {
            if !keep(root, &before, record, target, like) {
                let machine = headers_machine(target);
                match missing.last_mut().filter(|(m, _)| *m == machine) {
                    Some((_, targets)) => targets.push(target),
                    None => missing.push((machine, vec![target])),
                }
            }
            continue;
        }
        let mut sess = Session::new();
        let Err(e) = super::super::check::check_package_for(&mut sess, target) else {
            super::add(record, sess, root, target);
            continue;
        };
        if promised.iter().any(|t| t == target) {
            super::super::build::report(&sess, false);
            return Err(match e {
                BuildError::Failed(msg) => msg,
                _ => format!("the package's check for {target} failed; nothing was recorded"),
            });
        }
        let why = match e {
            BuildError::Failed(msg) => msg,
            _ => {
                let errors = sess.diagnostics.iter();
                let mut errors = errors.filter(|d| d.severity == velt_common::Severity::Error);
                errors
                    .next()
                    .map_or_else(String::new, |d| d.message.clone())
            }
        };
        style::warning(&format!("{FILE} has no entry for {target}: {why}"));
    }
    let nothing = record.checked.is_empty() && record.constants.is_empty();
    for (machine, targets) in missing.into_iter().filter(|_| !nothing) {
        style::note(&format!(
            "{FILE} has no entry for {}: run this on {machine} too, for those who build an app for it",
            targets.join(" and ")
        ));
    }
    Ok(())
}

/// Keeps the entry for `target` that the package's record had `before`, made where its headers are: when
/// the one for `like` is what it was, and every header that either read.
fn keep(root: &Path, before: &CHeaders, now: &mut CHeaders, target: &str, like: &str) -> bool {
    let (Some(name), Some(like)) = (header_target(target), header_target(like)) else {
        return false;
    };
    let (checked, constants) = (before.checked.get(name), before.constants.get(name));
    let declared = |r: &CHeaders| {
        let names = r.constants.get(like).map(|c| {
            let declared = c
                .values
                .iter()
                .map(|(n, c)| (n.clone(), c.declared.clone()));
            declared.collect::<Vec<_>>()
        });
        (r.checked.get(like).cloned(), names)
    };
    let libraries = checked.into_iter().flat_map(|l| l.values());
    let mut headers = (libraries.map(|l| &l.headers))
        .chain(constants.map(|c| &c.headers))
        .flatten();
    let same = (checked.is_some() || constants.is_some())
        && declared(before) == declared(now)
        && headers.all(|(file, digest)| {
            crate::native::header_digest(&root.join(file)).as_ref() == Some(digest)
        });
    if same {
        let name = name.to_string();
        now.checked
            .extend(checked.map(|l| (name.clone(), l.clone())));
        now.constants.extend(constants.map(|c| (name, c.clone())));
    }
    same
}
