//! `velt dev --exe`: a version as an executable of its own.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::cli::{DevArgs, Emit};
use crate::commands::build_options;
use crate::dev::child::Launch;
use crate::dev::versions::Versions;
use crate::driver::{self, Artifact, BuildError, OutputPaths, Session};

/// `--exe`: links the next version where `next` says, given where a build would put it; on failure
/// also gives that path (it may hold partial files).
pub(in crate::dev) fn build_exe(
    args: &DevArgs,
    env: &[(OsString, OsString)],
    sess: &mut Session,
    manifests: &mut Vec<PathBuf>,
    next: impl FnOnce(&Path) -> PathBuf,
) -> Result<Launch, (BuildError, Option<PathBuf>)> {
    let failed = |e| (BuildError::Failed(e), None);
    let mut opts = build_options(&args.build).map_err(failed)?;
    *manifests = crate::dev::packages::edited_manifests(opts.packages.as_ref());
    opts.names_for = crate::commands::names_here(&args.build).map_err(failed)?;
    let target = opts.target();
    opts.cpu = crate::commands::cpu::for_running_here(opts.cpu.take(), &target, opts.release);
    let default = OutputPaths::new(&opts.input, opts.output.as_deref(), Emit::Exe, &target);
    let output = next(&default.executable);
    opts.output = Some(output.clone());
    opts.emit = Emit::Exe;
    // `velt dev --exe` builds what a debugger attaches to.
    opts.debug_vars = true;
    opts.supervised = true;
    match driver::build(sess, &opts) {
        Ok(Artifact::Executable(exe)) => Ok(Launch {
            program: vpm::relpath::absolute(&exe),
            args: args.args.clone(),
            env: env.to_vec(),
            output: Some(output),
            own_group: args.control,
        }),
        Ok(other) => Err((
            BuildError::Ice(format!("dev build produced {other:?}")),
            Some(output),
        )),
        Err(err) => Err((err, Some(output))),
    }
}

/// The next version's output path; `exe`: where a build would put the program.
pub(in crate::dev) fn next_output(versions: &mut Option<Versions>, exe: &Path) -> PathBuf {
    let versions = versions.get_or_insert_with(|| {
        let stem = exe
            .file_stem()
            .map_or_else(|| "program".into(), |s| s.to_string_lossy().into_owned());
        let dir = exe.parent().unwrap_or(Path::new("."));
        Versions::new(dir.join("dev"), stem)
    });
    versions.next_output()
}
