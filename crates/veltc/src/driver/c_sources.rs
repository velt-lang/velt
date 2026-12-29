//! The C libraries packages build from sources, in a build: begun once the program's files are
//! loaded, beside the check (`crate::native::ahead`), and waited for by the link or the dev host.

use std::time::Instant;

use super::{BuildOptions, Emit, Session, VirFor};
use crate::native::ahead::{self, Ahead};

/// Begins those that `loaded` calls, for a program that is to run. Dropped, they are ended.
pub(super) fn begin(
    sess: &Session,
    opts: &BuildOptions,
    dest: VirFor,
    loaded: &velt_loader::Loaded,
) -> Ahead {
    let runs = match dest {
        VirFor::Link => opts.emit == Emit::Exe,
        VirFor::Jit => true,
        VirFor::Other => false,
    };
    let begins = runs
        && !sess.generator_build
        && !sess.has_errors()
        && crate::dev::ahead::refuse("compile or load C code").is_ok();
    let modules = if begins { &loaded.modules[..] } else { &[] };
    Ahead::start(opts.packages.as_ref(), (&sess.sm, modules), &opts.target())
}

/// Notes that the build waited for them since `asked`, and how long they took beside it.
pub(crate) fn record(sess: &mut Session, asked: Instant) {
    const STAGE: &str = "c sources";
    if crate::native::c_are_built(&sess.c_libs) {
        sess.record_time(STAGE, asked.elapsed());
        if let Some(took) = ahead::took() {
            sess.record_details(STAGE, &[("beside", took)]);
        }
    }
}
