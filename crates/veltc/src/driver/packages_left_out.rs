//! Whether a program is known to have its packages left out of std's unit (velt_sema `units::at`,
//! #7066). It is where it changes what a package's code was checked with: it extends a package's
//! class, makes proxies, stores what throws in a package's function type. Only its check tells, and
//! then the program is checked once more over std's unit alone. So such a check leaves a note in the
//! build cache, and the program's next ones have the packages left out from the start.
//!
//! An edit may take the reason away, which a check without the packages in its unit doesn't see: each
//! [`TRIED_AGAIN`]th check tries the unit again. A program left out for its errors has no note, as
//! its next check is of another program.
//!
//! A package that can be edited (by its path, a workspace member) is left out alone first, with what depends on it
//! ([`PATHS`]): where the program changes one of those, or one can be in no unit, the fetched ones still are.
//!
//! `VELT_UNITS=2` asks and leaves none, for the tests of the unit itself.

use std::collections::BTreeSet;
use std::path::PathBuf;

use velt_sema::{PackagesFit, UnitPackagesAgain};

use super::{all_std, BuildOptions, CheckScope, Session};

/// The build cache's kind for the notes: a file for each root file, with how many checks have gone by
/// it. One that can't be read or written costs a check made twice.
const KIND: &str = "packages-left-out";

/// The same for its packages that can be edited.
const PATHS: &str = "packages-by-path-left-out";

/// After how many checks that went by a note the next one tries the unit with the packages.
const TRIED_AGAIN: usize = 20;

pub(super) struct LeftOut {
    kind: &'static str,
    /// Where the note is, or would be; `None` where none is asked for.
    path: Option<PathBuf>,
    /// How many checks have gone by the note, with this one; `None` with no note.
    checks: Option<usize>,
}

impl LeftOut {
    /// What the note of the program `opts` builds says, for a check in `scope`, which it counts.
    pub(super) fn of(sess: &Session, opts: &BuildOptions, scope: &CheckScope) -> LeftOut {
        LeftOut::noted(KIND, sess, opts, scope)
    }

    /// The same for those of its packages that can be edited.
    pub(super) fn paths(sess: &Session, opts: &BuildOptions, scope: &CheckScope) -> LeftOut {
        LeftOut::noted(PATHS, sess, opts, scope)
    }

    fn noted(
        kind: &'static str,
        sess: &Session,
        opts: &BuildOptions,
        scope: &CheckScope,
    ) -> LeftOut {
        let asked = scope.units
            && !sess.generator_build
            && !all_std::by_units()
            && velt_sema::units_packages_asked();
        let path = asked.then(|| path_in(kind, opts)).flatten();
        let read = |p: &PathBuf| {
            std::fs::read_to_string(p)
                .ok()?
                .trim()
                .parse::<usize>()
                .ok()
        };
        let checks = path.as_ref().and_then(read).map(|n| n.saturating_add(1));
        let noted = LeftOut { kind, path, checks };
        if noted.left_out() {
            let which = match kind {
                PATHS => "packages that can be edited",
                _ => "packages",
            };
            velt_sema::units_say(format_args!(
                "the {which} are left out of the unit: they were in a check of this program before"
            ));
            noted.write(checks.unwrap_or(0));
        }
        noted
    }

    /// Is the program checked with its packages left out from the start?
    pub(super) fn left_out(&self) -> bool {
        self.checks.is_some_and(|n| n <= TRIED_AGAIN)
    }

    /// Notes what a check of it, with the packages `left_out` or not, found.
    pub(super) fn after(&self, next: UnitPackagesAgain, left_out: bool) {
        match next {
            UnitPackagesAgain::ForTheProgram => self.write(0),
            // The reason is gone.
            UnitPackagesAgain::No if !left_out && self.checks.is_some() => {
                if let Some(path) = &self.path {
                    let _ = std::fs::remove_file(path);
                }
            }
            _ => {}
        }
    }

    /// They are left out from the next check on.
    pub(super) fn leave_out(&self) {
        self.write(0);
    }

    fn write(&self, checks: usize) {
        let cache = crate::build_cache::cache();
        if let (Some(path), Some(cache)) = (&self.path, cache) {
            if cache.own_dir_for_write(self.kind).is_ok() {
                let _ = std::fs::write(path, format!("{checks}\n"));
            }
        }
    }
}

/// Does the program leave out those of its packages that can be edited?
pub(super) fn paths_out(opts: &BuildOptions) -> bool {
    let text = path_in(PATHS, opts).and_then(|p| std::fs::read_to_string(p).ok());
    let checks = text.and_then(|t| t.trim().parse::<usize>().ok());
    checks.is_some_and(|n| n < TRIED_AGAIN)
}

/// The build cache's kind for which units with packages that can be edited the last checks of a program lacked: a
/// file for each root file, with their names.
const LACKED: &str = "packages-lacked";

/// How many of them are kept: a unit's name isn't the same for each command.
const LACKED_KEPT: usize = 4;

/// Did a check of the program lack the unit `name` before, or none any unit? It is noted. So while somebody edits a
/// package each check lacks another unit, and none is made; for the first check of a program it is.
pub(super) fn lacked_before(opts: &BuildOptions, name: &str) -> bool {
    let (Some(path), Some(cache)) = (path_in(LACKED, opts), crate::build_cache::cache()) else {
        return false;
    };
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    if text.lines().any(|l| l == name) {
        return true;
    }
    let all: Vec<&str> = (std::iter::once(name).chain(text.lines()))
        .take(LACKED_KEPT)
        .collect();
    if cache.own_dir_for_write(LACKED).is_ok() {
        let _ = std::fs::write(path, all.join("\n") + "\n");
    }
    text.is_empty()
}

/// The build cache's kind for what the last check of a program with much source of fetched packages
/// found of them (`velt_sema::PackagesFit`): a file for each root file, `fit` or `not` and what it was found
/// of ([`found_of`]). Its next check goes by that when it looks how large the program is
/// ([`super::units_pay`]), unless it is of other packages or another velt.
const FIT: &str = "packages-fit";

/// What a note is of: this compiler, the std it has, and the packages that may be in the unit.
pub(super) fn found_of(graph: &vpm::PackageGraph, stored: &BTreeSet<String>) -> String {
    let mut of = velt_build_cache::KeyHasher::new();
    of.part(&crate::build_cache::compiler_identity().0);
    let std = velt_loader::std_root().unwrap_or_default();
    of.part(std.as_os_str().as_encoded_bytes());
    of.part(graph.which(stored).as_bytes());
    of.finish().hex()
}

/// Are the packages of the program, `of` which the note has to be ([`found_of`]), known to be in no unit with it (`false`), or that nothing is against it? `None`
/// too where this program leaves them out, which it doesn't for their sake.
pub(super) fn known(opts: &BuildOptions, of: &str) -> Option<bool> {
    let text = std::fs::read_to_string(path_in(FIT, opts)?).ok()?;
    let (is, _) = text.trim().split_once(' ').filter(|(_, o)| *o == of)?;
    match is {
        "fit" => (!path(opts).is_some_and(|p| p.is_file())).then_some(true),
        "not" => Some(false),
        _ => None,
    }
}

/// Notes that for the next check.
pub(super) fn note_fit(opts: &BuildOptions, of: &str, fit: PackagesFit) {
    let is = match fit {
        PackagesFit::Unknown => return,
        PackagesFit::Known => "fit",
        PackagesFit::Not(_) => "not",
    };
    let is = format!("{is} {of}\n");
    let (Some(path), Some(cache)) = (path_in(FIT, opts), crate::build_cache::cache()) else {
        return;
    };
    let same = std::fs::read_to_string(&path).is_ok_and(|t| t == is);
    if !same && cache.own_dir_for_write(FIT).is_ok() {
        let _ = std::fs::write(path, is);
    }
}

/// The note of the program's root file.
fn path(opts: &BuildOptions) -> Option<PathBuf> {
    path_in(KIND, opts)
}

/// The file of the program's root file in the cache's directory of `kind`.
fn path_in(kind: &str, opts: &BuildOptions) -> Option<PathBuf> {
    let cache = crate::build_cache::cache()?;
    let input = std::fs::canonicalize(&opts.input).ok()?;
    let mut name = velt_build_cache::KeyHasher::new();
    name.part(input.as_os_str().as_encoded_bytes());
    Some(cache.own_dir(kind).join(name.finish().hex()))
}
