//! The check of what lowering made (`velt_vir::verify`), before it is optimized.

use std::time::Instant;

use velt_vir::vir;

use super::{warm, BuildError, Session};

/// Check `program`, whose functions `dev_opt` says are done passed already: what is wrong with one
/// is the compiler's error. Of a program whose functions are each verified by who takes their bodies out
/// (`later`: the optimizer that keeps what it learns, and `one_go`) only what isn't in one function.
pub(super) fn run(
    sess: &mut Session,
    program: &vir::Program,
    dev_opt: Option<&warm::DevOpt>,
    later: bool,
) -> Result<(), BuildError> {
    // From here on the stages have work for every core: one compile of a package's C goes on beside.
    vpm::native::c_build::leave_cores(usize::MAX);
    let t = Instant::now();
    let verified = match dev_opt {
        // The functions of the last version passed already.
        Some(warm::DevOpt::Done(changed)) => velt_vir::verify_changed(program, changed),
        _ if later => velt_vir::verify_tables(program),
        _ => velt_vir::verify(program),
    };
    sess.record("verify", t);
    verified.map_err(|errs| match later {
        true => wrong(&errs),
        false => BuildError::Ice(format!(
            "VIR verification failed:\n  {}\n--- VIR ---\n{program}",
            errs.join("\n  ")
        )),
    })
}

/// The error of a program that isn't right.
pub(super) fn wrong(errs: &[String]) -> BuildError {
    BuildError::Ice(format!("VIR verification failed:\n  {}", errs.join("\n  ")))
}
