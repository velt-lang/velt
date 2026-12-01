//! `velt` CLI entry point: parse arguments, dispatch to [`veltc::commands`].
//! See docs/internals/contracts/cli.md.

use std::process::ExitCode;

use veltc::cli;

fn main() -> ExitCode {
    // The launcher counts launchers running one another (#948); a toolchain ends the chain, so
    // a `velt` that a program it runs starts again counts from zero. Before any thread starts.
    std::env::remove_var("VELT_LAUNCHER_HOPS");
    // Native IR compiles with a system clang of the pinned zig's LLVM version, else with that zig's
    // clang (#4195); WebAssembly with zig's clang when no `llc` and `opt` are found (#2587).
    velt_codegen_llvm::set_zig(pinned_zig);
    velt_codegen_llvm::set_pinned_llvm(velt_toolchain::zig::LLVM_VERSION);
    velt_codegen_llvm::set_installed_zig(installed_zig);
    // `--workspace`, `-p` and `--affected` choose the members a command runs on (#1855).
    // The generator host the compiler starts (docs/internals/design/source-generators.md).
    let mut raw = std::env::args_os().skip(1);
    if raw
        .next()
        .is_some_and(|a| a == veltc::generate::HOST_COMMAND)
    {
        let root = raw.next().map(std::path::PathBuf::from).unwrap_or_default();
        return veltc::generate::host_main(&root);
    }
    let args = match veltc::commands::members::intercept(std::env::args_os().skip(1).collect()) {
        veltc::commands::members::Intercept::Done(code) => return code,
        veltc::commands::members::Intercept::Continue(args) => args,
    };
    match cli::parse(args) {
        Ok(cmd) => veltc::commands::execute(cmd),
        Err(e) => {
            veltc::style::error(&e);
            ExitCode::from(2)
        }
    }
}

/// The pinned zig if it is installed, without downloading (`velt doctor`).
fn installed_zig() -> Option<std::path::PathBuf> {
    velt_toolchain::zig::installed(&vpm::locations::velt_home().ok()?)
}

/// The pinned zig, downloaded into `$VELT_HOME/cache/zig` on first use.
fn pinned_zig() -> Result<std::path::PathBuf, String> {
    velt_toolchain::zig::zig(&vpm::locations::velt_home()?)
}
