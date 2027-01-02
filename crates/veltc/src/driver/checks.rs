//! The checks of a program that nothing lowers (`velt check`, lints), each on the pipeline's thread.

use super::pipeline::on_pipeline_thread;
use super::{
    load_stage, loader, recover, sema_stage, stamp, BuildError, BuildOptions, CheckScope, Session,
};

/// Parse + sema only (`velt check`), on a large-stack thread: every diagnostic the front end
/// reports, no lowering, codegen or link. The root need not define `main` (a library module).
pub fn check(sess: &mut Session, opts: &BuildOptions) -> Result<(), BuildError> {
    check_with(sess, opts, &CheckScope::default())
}

/// [`check`] of `opts.input` and `scope`'s extra roots in one front-end run (`velt check` in a
/// package), with `main` required of the root when `scope` says so.
pub fn check_with(
    sess: &mut Session,
    opts: &BuildOptions,
    scope: &CheckScope,
) -> Result<(), BuildError> {
    let _at_work = crate::build_cache::at_work();
    on_pipeline_thread(sess, |sess| recover::check_recovering(sess, opts, scope))
}

/// [`check_with`], with what the check looked at, as a stamped build notes it, and separately the
/// project files (manifests, lockfile, workspace) it noted: for `velt check`, which keeps its answer
/// until something of that changes, but not when a project file changed near the run's start
/// (`commands/check_kept.rs`).
pub fn check_noted(
    sess: &mut Session,
    opts: &BuildOptions,
    scope: &CheckScope,
) -> (Result<(), BuildError>, vpm::probe::Seen, vpm::probe::Seen) {
    let mut seen = vpm::probe::Seen::default();
    let mut project = vpm::probe::Seen::default();
    let checked = on_pipeline_thread(sess, |sess| {
        let (checked, noted) = vpm::probe::record(|| {
            // The project files on their own, then folded back in so the stamp still has them.
            let (_, noted) = vpm::probe::record(|| stamp::note_project(opts));
            vpm::probe::merge(noted.clone());
            project = noted;
            recover::check_recovering(sess, opts, scope)
        });
        seen = noted;
        checked
    });
    (checked, seen, project)
}

/// [`check_with`] that also returns the loaded modules, for a lint of them (`velt check
/// --perf`, `--fix`): the same diagnostics as [`check_with`]; `Err` when loading failed.
pub fn check_with_modules(
    sess: &mut Session,
    opts: &BuildOptions,
    scope: &CheckScope,
) -> Result<(loader::Loaded, Result<(), BuildError>), BuildError> {
    let mut scope = scope.whole.as_deref().unwrap_or(scope).clone();
    scope.modules_read = true;
    on_pipeline_thread(sess, |sess| {
        recover::check_recovering_loaded(sess, opts, &scope)
    })
}

/// [`check_with`] for a lint of the checked modules (`velt check --ts-compat`): the loaded
/// modules once the type checker ran, with its outcome (whose errors are in the session).
/// `Err` when loading or parsing failed, so nothing was type-checked.
pub fn check_for_lint(
    sess: &mut Session,
    opts: &BuildOptions,
    scope: &CheckScope,
) -> Result<(loader::Loaded, Result<(), BuildError>), BuildError> {
    on_pipeline_thread(sess, |sess| {
        let mut loaded = load_stage(sess, opts, scope)?;
        let checked = sema_stage(sess, opts, scope, &mut loaded).map(drop);
        Ok((loaded, checked))
    })
}
