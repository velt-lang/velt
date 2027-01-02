//! The first stage: the program loaded and parsed.

use std::time::Instant;

use super::{all_std, loader, other_release, stamp, BuildError, BuildOptions, CheckScope, Session};

/// Load and parse the program; stops if that reported errors.
pub(super) fn load_stage(
    sess: &mut Session,
    opts: &BuildOptions,
    scope: &CheckScope,
) -> Result<loader::Loaded, BuildError> {
    let loaded = load_modules(sess, opts, scope)?;
    all_std::settled(sess)?;
    Ok(loaded)
}

/// Load and parse the program, recovering from syntax errors (they are in the session). The
/// fetched packages are checked first ([`stamp::check_fetched`]): every build that compiles and
/// every `velt check` comes here.
pub(super) fn load_modules(
    sess: &mut Session,
    opts: &BuildOptions,
    scope: &CheckScope,
) -> Result<loader::Loaded, BuildError> {
    crate::small_pages::end();
    stamp::check_fetched(opts).map_err(BuildError::Failed)?;
    sess.other_releases = other_release::of(opts);
    let t = Instant::now();
    let reported = sess.diagnostics.len();
    let loaded = all_std::load(sess, opts, scope)?;
    sess.load_reported = reported..sess.diagnostics.len();
    sess.record("parse", t);
    Ok(loaded)
}
