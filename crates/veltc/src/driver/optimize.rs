//! The optimizer's stage of a build.

use std::time::Instant;

use velt_vir::vir;

use super::{BuildError, BuildOptions, Session};

/// `velt_opt` over `program` (release builds: `Speed`), then verification.
pub(super) fn optimize_stage(
    sess: &mut Session,
    opts: &BuildOptions,
    program: &mut vir::Program,
) -> Result<(), BuildError> {
    optimize_serving(sess, opts, program, &std::collections::HashSet::new())
}

/// [`optimize_stage`] of a program whose functions `served` names become declarations once it is
/// optimized (`std_cache::no_inline`): the optimizer leaves their bodies to the inliner
/// (`velt_opt::optimize_served`).
pub(super) fn optimize_serving(
    sess: &mut Session,
    opts: &BuildOptions,
    program: &mut vir::Program,
    served: &std::collections::HashSet<String>,
) -> Result<(), BuildError> {
    // Kept functions' callers and callees are looked at side by side.
    if sess.one_go && !super::kept_fns::keeps(sess) {
        sess.ready = Some(super::one_go::run(sess, opts, program)?);
        return Ok(());
    }
    let t = Instant::now();
    let level = if opts.release {
        velt_opt::OptLevel::Speed
    } else {
        velt_opt::OptLevel::None
    };
    let mut passes = velt_opt::PassTimings::new();
    let kept = super::kept_fns::optimize(sess, program, &mut passes);
    let kept = kept.map_err(|why| super::kept_fns::failed(sess, why))?;
    if !kept {
        velt_opt::optimize_served(program, level, &mut passes, served);
    }
    let verify_start = Instant::now();
    let verified = velt_vir::verify(program);
    let mut steps = passes.entries().to_vec();
    steps.push(("verify", verify_start.elapsed()));
    sess.record("optimize", t);
    sess.record_details("optimize", &steps);
    verified.map_err(|errs| {
        BuildError::Ice(format!(
            "VIR verification failed after optimization:\n  {}",
            errs.join("\n  ")
        ))
    })
}
