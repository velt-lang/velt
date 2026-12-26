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
//! `VELT_UNITS=2` asks and leaves none, for the tests of the unit itself.

use std::path::PathBuf;

use velt_sema::UnitPackagesAgain;

use super::{all_std, BuildOptions, CheckScope, Session};

/// The build cache's kind for the notes: a file for each root file, with how many checks have gone by
/// it. One that can't be read or written costs a check made twice.
const KIND: &str = "packages-left-out";

/// After how many checks that went by a note the next one tries the unit with the packages.
const TRIED_AGAIN: usize = 20;

pub(super) struct LeftOut {
    /// Where the note is, or would be; `None` where none is asked for.
    path: Option<PathBuf>,
    /// How many checks have gone by the note, with this one; `None` with no note.
    checks: Option<usize>,
}

impl LeftOut {
    /// What the note of the program `opts` builds says, for a check in `scope`, which it counts.
    pub(super) fn of(sess: &Session, opts: &BuildOptions, scope: &CheckScope) -> LeftOut {
        let asked = scope.units
            && !sess.generator_build
            && !all_std::by_units()
            && velt_sema::units_packages_asked();
        let path = asked.then(|| path(opts)).flatten();
        let read = |p: &PathBuf| {
            std::fs::read_to_string(p)
                .ok()?
                .trim()
                .parse::<usize>()
                .ok()
        };
        let checks = path.as_ref().and_then(read).map(|n| n.saturating_add(1));
        let noted = LeftOut { path, checks };
        if noted.left_out() {
            velt_sema::units_say(format_args!(
                "the packages are left out of the unit: they were in a check of this program before"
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

    fn write(&self, checks: usize) {
        let cache = crate::build_cache::cache();
        if let (Some(path), Some(cache)) = (&self.path, cache) {
            if cache.own_dir_for_write(KIND).is_ok() {
                let _ = std::fs::write(path, format!("{checks}\n"));
            }
        }
    }
}

/// The note of the program's root file.
fn path(opts: &BuildOptions) -> Option<PathBuf> {
    let cache = crate::build_cache::cache()?;
    let input = std::fs::canonicalize(&opts.input).ok()?;
    let mut name = velt_build_cache::KeyHasher::new();
    name.part(input.as_os_str().as_encoded_bytes());
    Some(cache.own_dir(KIND).join(name.finish().hex()))
}
