//! Library side of Velt's compiler: argument parsing ([`cli`]), the compilation pipeline
//! ([`driver`], with [`backend`] selection and the [`link`] step), command execution ([`commands`],
//! with `velt test`), the `velt dev` supervisor and JIT host ([`dev`]) and terminal colors
//! ([`style`]).
//! The binary (`src/main.rs`) is a thin wrapper so tests can drive everything directly.

mod allocator;
pub mod backend;
pub mod build_cache;
pub mod cli;
pub mod commands;
pub mod debugger;
pub mod dev;
pub mod driver;
pub mod generate;
pub mod link;
pub mod native;
mod numbers_report;
pub mod open_files;
pub mod small_pages;

pub mod style;
