//! The std cache around the optimizer: std functions out of the program before it is optimized
//! (debug builds, `VELT_STD_OBJECT=1`), or after (a release build's `@noInline` functions), their
//! objects linked after (`super`'s module docs).

use std::time::Instant;

use velt_vir::vir;

use super::{no_inline, serve, Use};
use crate::driver::{
    optimize_serving, optimize_stage, BuildError, BuildOptions, OutputPaths, Session,
};

/// Optimize `program` (lowered and verified, for `target`), using the std cache as `wanted` says.
/// `VELT_STD_OBJECT=1` keeps the program as lowered to fall back on.
pub(in crate::driver) fn optimize(
    sess: &mut Session,
    opts: &BuildOptions,
    target: &str,
    wanted: Use,
    program: &mut vir::Program,
) -> Result<(), BuildError> {
    let cg = velt_codegen_cl::CodegenOptions {
        target: opts.target(),
        optimize: opts.release,
        cpu: opts.cpu.clone(),
    };
    let store = match wanted {
        Use::NoInline | Use::Carried => {
            no_inline::Store::of(program, opts, wanted == Use::NoInline)
        }
        Use::Off | Use::Release | Use::Debug => None,
    };
    let place =
        OutputPaths::new(&opts.input, opts.output.as_deref(), opts.emit, target).std_objects();
    let places = store.is_some() || matches!(wanted, Use::Release | Use::Debug);
    if places && sess.turn.is_none() {
        sess.turn = place.lock(sess.verbose);
    }
    let t = Instant::now();
    match wanted {
        Use::Off => optimize_stage(sess, opts, program),
        Use::Debug => {
            sess.std_objects = serve::serve(program, opts, &cg, &place);
            sess.record("std cache", t);
            optimize_stage(sess, opts, program)
        }
        Use::NoInline | Use::Carried => {
            let Some(store) = store else {
                return optimize_stage(sess, opts, program);
            };
            let served = no_inline::serve(program, opts, &cg, &place, &store);
            sess.record("std cache", t);
            optimize_serving(sess, opts, program, &served.symbols())?;
            served.take_out(program);
            sess.std_objects = served.linked(program);
            super::personality::add(&mut sess.std_objects, program, opts, &cg, &place);
            Ok(())
        }
        Use::Release => {
            let unsplit = program.clone();
            let plan = super::split(program, opts, &cg);
            sess.record("std cache", t);
            optimize_stage(sess, opts, program)?;
            let t = Instant::now();
            match super::link(plan, program, &cg, &place) {
                Ok(linked) => {
                    if super::stats() {
                        eprintln!(
                            "velt: std cache: {} found, {} compiled, {} no longer called",
                            linked.hits, linked.misses, linked.dropped
                        );
                    }
                    sess.std_objects = linked.objects;
                    super::personality::add(&mut sess.std_objects, program, opts, &cg, &place);
                }
                Err(why) => {
                    place.clear();
                    if super::stats() {
                        eprintln!("velt: std cache: not used for this build: {why}");
                    }
                    *program = unsplit;
                    optimize_stage(sess, opts, program)?;
                }
            }
            sess.record("std cache link", t);
            Ok(())
        }
    }
}
