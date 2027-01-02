//! The compiler's entry point: parse arguments, dispatch to [`veltc::commands`]. cargo builds it as
//! `velt`; a toolchain has it as `bin/veltc`, beside the `velt` of packages/velt-cli that starts it.
//! See docs/internals/contracts/cli.md.

use std::process::ExitCode;

use veltc::cli;

/// Called before the constructors without a number, of which the allocator's is one.
#[cfg(target_os = "linux")]
#[used]
#[link_section = ".init_array.00099"]
static START: extern "C" fn() = veltc::small_pages::start;

fn main() -> ExitCode {
    veltc::small_pages::of_command(std::env::args_os().nth(1).as_deref());
    // First, while there is one thread.
    veltc::open_files::make_room();
    // The launcher counts launchers running one another (#948); a toolchain ends the chain, so
    // a `velt` that a program it runs starts again counts from zero. Before any thread starts.
    std::env::remove_var("VELT_LAUNCHER_HOPS");
    vpm::record::settle_named_file();
    vpm::record::set_commit(env!("VELT_GIT_HASH"));
    // Native IR compiles with a system clang of the pinned zig's LLVM version, else with that zig's
    // clang (#4195); WebAssembly with zig's clang when no `llc` and `opt` are found (#2587).
    velt_codegen_llvm::set_zig(pinned_zig);
    velt_codegen_llvm::set_pinned_llvm(velt_toolchain::zig::LLVM_VERSION);
    velt_codegen_llvm::set_installed_zig(installed_zig);
    // Which release's packages of ours are this velt's (`VELT_UNITS_RELEASE`: for tests, as if it were that).
    let as_if = std::env::var("VELT_UNITS_RELEASE");
    vpm::other_release::set_release(as_if.as_deref().unwrap_or(env!("VELT_RELEASE_TAG")));
    // The generator host the compiler starts (docs/internals/design/source-generators.md).
    let mut raw = std::env::args_os().skip(1);
    if raw
        .next()
        .is_some_and(|a| a == veltc::generate::HOST_COMMAND)
    {
        let root = raw.next().map(std::path::PathBuf::from).unwrap_or_default();
        return veltc::generate::host_main(&root);
    }
    match cli::parse(std::env::args_os().skip(1)) {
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
