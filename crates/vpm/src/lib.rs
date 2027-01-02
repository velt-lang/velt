//! vpm's read side: what the compiler, the editor and the linter read of packages. The package
//! manager itself is in Velt (`packages/vpm`): it resolves, fetches, checks and publishes packages,
//! and leaves an install record for the compiler (docs/internals/contracts/install-record.md).
//! Manifest format is a contract: docs/internals/contracts/manifest.md.
//!
//! - [`manifest`]: the `package.velt` model, read by [`manifest::read`] without running anything
//!   ([`paths`]: its import aliases, [`imports`]: its conditional imports, [`git`] and
//!   [`url_source`]: its dependencies from elsewhere); [`workspace`]: the members of a
//!   `velt.workspace.velt`.
//! - [`record`]: the packages of a build → [`PackageGraph`] for the module loader; [`local`]: the
//!   same for a package whose dependencies are all directories; [`tree_stamp`]: checking fetched
//!   packages against the lock.
//! - [`npm`]: npm packages as imports resolve them; [`sources`] and [`probe`]: finding modules;
//!   [`steady`]: what a build asks the disk once.
//! - [`native`]: C libraries of packages, and building them.
//! - [`registry`]: what a registry knows, for the editor.

pub mod c_headers;
pub mod contents;
pub mod file_state;
pub mod git;
pub mod graph;
pub mod host;
pub mod host_modules;
pub mod imports;
pub mod json_file;
mod license_names;
pub mod local;
pub mod locations;
pub mod lockfile;
pub mod manifest;
pub mod native;
pub mod npm;
pub mod other_release;
pub mod package_files;
pub mod paths;
pub mod probe;
pub mod record;
pub mod registry;
pub mod relpath;
mod rights;
pub mod source_url;
pub mod sources;
pub mod steady;
pub mod tree_stamp;
pub mod url_host;
pub mod url_source;
pub mod workspace;

pub use graph::PackageGraph;
pub use locations::Locations;
pub use manifest::{BuildConfig, Dependency, DetailedDependency, Manifest, Package, WorkersConfig};
pub use record::{open, OpenOptions, Opened};
