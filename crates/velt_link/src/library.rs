//! The link of a shared library (`velt build --emit lib`, [`crate::LinkRequest::library`]): the
//! functions the program gives its host and no other name, so that two libraries of one process
//! keep their own std, and memory pages of 16 KB, which Android's store asks for and every
//! system takes. ELF alone so far.

use std::ffi::OsString;
use std::path::PathBuf;

use crate::{LinkRequest, TargetOs};

/// The file beside the output that names what the library exports.
fn script(req: &LinkRequest) -> PathBuf {
    req.output.with_extension("exports")
}

/// Refuses a library for a system it has no link for yet.
pub(crate) fn check(req: &LinkRequest, os: TargetOs) -> Result<(), String> {
    if req.library.is_some() && (os != TargetOs::Linux || req.target.contains("musl")) {
        return Err(format!("`--emit lib` has no link for `{}` yet", req.target));
    }
    Ok(())
}

/// What `ld` takes in place of an executable's arguments; writes the list of exports.
pub(crate) fn elf_args(req: &LinkRequest) -> Result<Vec<OsString>, String> {
    let names = req.library.unwrap_or_default();
    let global = names.iter().map(|n| format!("{n};")).collect::<String>();
    let path = script(req);
    std::fs::write(&path, format!("{{ global: {global} local: *; }};\n"))
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    let mut list = OsString::from("--version-script=");
    list.push(path);
    // Never unloaded: the other workers and the executor's own threads sleep in its code after
    // `velt_end`, so a host's `dlclose` leaves it there.
    let mut args = ["-shared", "-z", "max-page-size=16384", "-z", "nodelete"]
        .map(OsString::from)
        .to_vec();
    args.push(list);
    Ok(args)
}

/// Takes away the list of exports, once the link is done.
pub(crate) fn done(req: &LinkRequest) {
    if req.library.is_some() {
        let _ = std::fs::remove_file(script(req));
    }
}

/// [`elf_args`] for the C compiler's driver.
pub(crate) fn cc_args(req: &LinkRequest) -> Result<Vec<OsString>, String> {
    let passed = elf_args(req)?
        .into_iter()
        .skip(1)
        .flat_map(|a| ["-Xlinker".into(), a]);
    Ok(std::iter::once("-shared".into()).chain(passed).collect())
}
