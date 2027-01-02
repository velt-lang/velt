//! `velt native headers` (docs/internals/design/c-ffi.md "Checking declarations against C
//! headers"): check the current package's `declare c` functions against their libraries'
//! headers on every target that has C headers, and record what passed in `c-headers.json`
//! ([`vpm::c_headers`]), which builds that fetch the package compare their declarations with.
//! The values of its `declare c const`s on each target are recorded there too. `velt publish`
//! runs it first for a package with C libraries. `--std` checks the standard library's own
//! `declare c("c")` functions on every target instead (`native::headers::std_check::std_headers`), and
//! records nothing: CI's `c-headers` job runs it (crates/veltc/tests/c_headers.rs).

use std::path::Path;

use vpm::c_headers::CHeaders;

use super::project::Project;
use crate::driver::{BuildError, Session};
use crate::style;

mod phones;

/// The targets checked everywhere, one per set of C headers zig has (Windows: MSVC's sizes, read from
/// zig's MinGW headers). Those of phones are [`phones`]'.
const TARGETS: &[&str] = &[
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "aarch64-unknown-linux-gnu",
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-musl",
    "x86_64-unknown-linux-musl",
    "aarch64-pc-windows-msvc",
    "x86_64-pc-windows-msvc",
];

/// `velt native headers [--std]`.
pub fn native_headers(std: bool) -> Result<(), String> {
    if std {
        return check_std();
    }
    let root = Project::current_root()?;
    let record = record(&root)?;
    if record.checked.is_empty() && record.constants.is_empty() {
        style::status(
            "Checked",
            "nothing: the package declares no C functions or constants to check",
        );
        return Ok(());
    }
    let libraries: usize = record.checked.values().map(|l| l.len()).max().unwrap_or(0);
    let constants: usize = record
        .constants
        .values()
        .map(|c| c.values.len())
        .max()
        .unwrap_or(0);
    let targets = record.checked.len().max(record.constants.len());
    let what = match (libraries, constants) {
        (l, 0) => format!("{l} C librar{}", if l == 1 { "y" } else { "ies" }),
        (0, c) => format!("{c} C constant{}", if c == 1 { "" } else { "s" }),
        (l, c) => format!(
            "{l} C librar{} and {c} constant{}",
            if l == 1 { "y" } else { "ies" },
            if c == 1 { "" } else { "s" }
        ),
    };
    style::status(
        "Checked",
        &format!(
            "{what} against its headers on {targets} targets; recorded in {}",
            vpm::c_headers::FILE
        ),
    );
    Ok(())
}

/// `velt native headers --std`: std's C declarations, as each target's build loads them (its
/// `#name` variants), against that target's C library headers. Every target is checked before
/// it fails, so one run shows what each target's headers say.
fn check_std() -> Result<(), String> {
    let mut failed = vec![];
    for target in TARGETS {
        let mut sess = Session::new();
        let result = super::check::check_std_headers_for(&mut sess, target);
        if !matches!(result, Ok(())) {
            eprintln!("velt: for {target}:");
            super::build::report(&sess, false);
            failed.push(match result {
                Err(BuildError::Failed(msg)) => format!("{target}: {msg}"),
                _ => {
                    format!("the standard library's C declarations don't match {target}'s headers")
                }
            });
        }
    }
    // A file the check lists that no target loaded would check nothing without a word.
    for file in crate::native::std_c_files_never_met() {
        failed.push(format!(
            "std/{file}: listed as checked (native/headers/std_check.rs), but no target's build loads its C functions: take it out of the list, or load it"
        ));
    }
    if !failed.is_empty() {
        return Err(failed.join("\n"));
    }
    style::status(
        "Checked",
        &format!(
            "the standard library's C declarations against the C library's headers on {} targets",
            TARGETS.len()
        ),
    );
    Ok(())
}

/// Check the package at `root` (the current directory's) on every target and write its
/// record; `Err` (with the diagnostics shown) when a check fails, and nothing is written. With
/// nothing to record there is no file: one left from before goes.
pub(super) fn record(root: &Path) -> Result<CHeaders, String> {
    let mut record = CHeaders::default();
    for target in TARGETS {
        let mut sess = Session::new();
        let result = super::check::check_package_for(&mut sess, target);
        if !matches!(result, Ok(())) {
            super::build::report(&sess, false);
            return Err(match result {
                Err(BuildError::Failed(msg)) => msg,
                _ => format!("the package's check for {target} failed; nothing was recorded"),
            });
        }
        add(&mut record, sess, root, target);
    }
    phones::record(root, &mut record)?;
    if record.checked.is_empty() && record.constants.is_empty() {
        let _ = std::fs::remove_file(root.join(vpm::c_headers::FILE));
    } else {
        record.write(root)?;
    }
    Ok(record)
}

/// Adds to `record` what the check of the package at `root` for `target`, in `sess`, found.
fn add(record: &mut CHeaders, sess: Session, root: &Path, target: &str) {
    let Some(name) = crate::native::header_target(target) else {
        return;
    };
    let canonical = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let root = canonical(root);
    let libraries = sess.c_checked.into_iter();
    if let Some((_, libraries)) = { libraries }.find(|(r, _)| canonical(r) == root) {
        record.checked.insert(name.to_string(), libraries);
    }
    let constants = sess.c_constants.into_iter();
    if let Some((_, constants)) = { constants }.find(|(r, _)| canonical(r) == root) {
        record.constants.insert(name.to_string(), constants);
    }
}
