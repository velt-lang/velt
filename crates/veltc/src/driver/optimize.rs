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
    #[cfg(test)]
    if sess.lowered_only {
        return Ok(());
    }
    if sess.one_go {
        sess.ready = Some(super::one_go::run(sess, opts, program)?);
        return Ok(());
    }
    let t = Instant::now();
    let level = match opts.release {
        true if velt_codegen_llvm::is_wasm(&opts.target()) => velt_opt::OptLevel::Download,
        true => velt_opt::OptLevel::Speed,
        false => velt_opt::OptLevel::None,
    };
    let mut passes = velt_opt::PassTimings::new();
    velt_opt::optimize_served(program, level, &mut passes, served);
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
