//! TRIAL: from the program of a kept state to its executable, a time for each step.

use std::path::PathBuf;
use std::time::Instant;

use velt_codegen_cl::{CodeCache, KeptReady};
use velt_vir::vir;

use super::output::{link_stage, write_file, OutputPaths};
use super::{std_cache, BuildError, BuildOptions, Emit, Session};
/// `program`, optimized, as the executable of `opts`: its functions `changed` are compiled (all:
/// `None`), the others are those of `code`.
pub fn finish_kept(
    sess: &mut Session,
    opts: &BuildOptions,
    program: &vir::Program,
    code: &mut KeptReady,
    changed: Option<&[usize]>,
) -> Result<PathBuf, BuildError> {
    let target = opts.target();
    let failed = |e: String| BuildError::Failed(format!("code generation failed: {e}"));
    let t = Instant::now();
    let cg = velt_codegen_cl::CodegenOptions {
        target: target.clone(),
        optimize: false,
        cpu: opts.cpu.clone(),
    };
    let cache = crate::build_cache::cache().map(crate::build_cache::Functions);
    let cache = cache.as_ref().map(|c| c as &dyn CodeCache);
    code.compile(program, changed, &cg, cache).map_err(failed)?;
    sess.record("end: compile", t);
    let t = Instant::now();
    let mut shell = velt_codegen_cl::declarations(program);
    let mut ready = code.ready();
    sess.record("end: copy", t);
    let t = Instant::now();
    sess.std_objects.clear();
    // From std's unit a kept lowering declares the hooks as functions (`finish_copy`): the link
    // looks for externs.
    let imported = |f: &&vir::Function| {
        f.linkage == vir::Linkage::Import && f.symbol.starts_with("velt_hook_")
    };
    for f in shell.funcs.iter().filter(imported) {
        shell.externs.push(vir::ExternFn {
            symbol: f.symbol.clone(),
            params: f.params.clone(),
            ret: f.ret,
            noreturn: false,
            host: None,
            c_decl: None,
            variadic: false,
            c_abi: None,
        });
    }
    std_cache::prebuilt_link(sess, opts, &target, &mut shell)?;
    sess.record("end: std objects", t);
    let t = Instant::now();
    if let Some(to) = velt_opt::remove_unused_noted(&mut shell, ready.notes()) {
        ready.renumbered(to);
    }
    sess.record("end: unused out", t);
    let t = Instant::now();
    let paths = OutputPaths::new(&opts.input, opts.output.as_deref(), Emit::Exe, &target);
    let mut steps = vec![];
    let (object, _) =
        velt_codegen_cl::emit_ready(&mut shell, &cg, ready, &mut steps).map_err(failed)?;
    sess.record("end: object", t);
    sess.record_details("end: object", &steps);
    let t = Instant::now();
    let path = paths.unit_object(0);
    write_file(&path, &object)?;
    sess.record("end: write", t);
    let mut linked = vec![path];
    linked.extend(sess.std_objects.iter().cloned());
    link_stage(sess, opts, &target, &linked, &paths)?;
    let t = Instant::now();
    drop((shell, object));
    sess.record("end: free", t);
    // The next build of this process takes its own turn.
    sess.turn = None;
    Ok(paths.executable)
}
