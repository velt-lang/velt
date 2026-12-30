//! What the compiler knows of the toolchain it is part of. Choosing, installing and updating
//! toolchains is in Velt (`packages/velt-launcher`, `packages/vpm/src/toolchain/`).
//!
//! - [`requirement`]: the `velt` field of `package.velt` (`"0.1"`, `"=0.1.3"`) and which versions
//!   it accepts; [`members`]: whether a workspace lists a package;
//! - [`cli`]: the `velt` the compiler asks for packages, registry data and zig;
//! - [`zig`]: the pinned zig, whose clang compiles release builds and C sources.

pub mod cli;
pub mod members;
pub mod requirement;
mod tree;
pub mod zig;

pub use requirement::Requirement;
pub use semver::Version;

/// The machine this program runs on, as release archives name it (`velt_link::host_triple`,
/// which this crate does not depend on).
pub fn host_triple() -> String {
    let arch = std::env::consts::ARCH;
    match std::env::consts::OS {
        "windows" => format!("{arch}-pc-windows-msvc"),
        "macos" => format!("{arch}-apple-darwin"),
        _ if cfg!(target_env = "musl") => format!("{arch}-unknown-linux-musl"),
        _ => format!("{arch}-unknown-linux-gnu"),
    }
}
