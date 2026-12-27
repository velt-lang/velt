//! `cargo fmt --check` in pieces. `cargo fmt` gives rustfmt the root file of every target in one
//! command line, and Windows starts no program with more than 32,767 characters: the workspace's 633
//! targets are just that many there. So the same files (those `cargo metadata` lists, which is what
//! `cargo fmt --all` asks too) go to `rustfmt --check` a piece at a time. Every piece runs, so that one
//! run names every file that isn't formatted.

use std::path::Path;
use std::process::Command;

use crate::check::{cargo, show};

/// The most characters of paths in one command line: well below what Windows takes, and the paths of a
/// checkout in a deep directory are longer.
const LIMIT: usize = 20_000;

/// A target's root file, and its edition.
type Target = (String, String);

/// Checks the format of the workspace's crates `only` (none: all of them). Prints rustfmt's differences.
/// False when a file isn't formatted, or nothing could be asked.
pub(crate) fn check(root: &Path, only: &[String]) -> bool {
    let mut ask = cargo(&["metadata", "--no-deps", "--format-version", "1"]);
    let said = match ask.current_dir(root).output() {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).into_owned(),
        Ok(o) => {
            println!("    {}", String::from_utf8_lossy(&o.stderr).trim_end());
            return false;
        }
        Err(e) => {
            println!("    cannot run `{}`: {e}", show(&ask));
            return false;
        }
    };
    let Some(all) = targets(&said) else {
        println!(
            "    `cargo metadata` gives a target without an edition: crates/xtask/src/rustfmt.rs"
        );
        return false;
    };
    let targets: Vec<Target> = (all.into_iter())
        .filter(|(path, _)| only.is_empty() || crate_of(path).is_some_and(|c| only.contains(&c)))
        .collect();
    let mut formatted = !targets.is_empty();
    if !formatted {
        println!("    `cargo metadata` names no target to check");
    }
    for (edition, paths) in pieces(targets, LIMIT) {
        println!(
            "    rustfmt --edition {edition} --check <{} files>",
            paths.len()
        );
        formatted &= is_formatted(root, &edition, &paths);
    }
    formatted
}

/// `rustfmt --check` of `paths`.
fn is_formatted(root: &Path, edition: &str, paths: &[String]) -> bool {
    let mut fmt = Command::new(std::env::var("RUSTFMT").unwrap_or_else(|_| "rustfmt".into()));
    fmt.args(["--edition", edition, "--check"]).args(paths);
    match fmt.current_dir(root).status() {
        Ok(status) => status.success(),
        Err(e) => {
            println!("    cannot run rustfmt: {e}");
            false
        }
    }
}

/// The targets in what `cargo metadata` says, each path once. (xtask has no JSON parser: Cargo.toml.)
/// A target has its `src_path` and then its `edition`; `None` where one hasn't, a change of cargo's.
fn targets(metadata: &str) -> Option<Vec<Target>> {
    let mut found: Vec<Target> = vec![];
    for part in metadata.split("\"src_path\":\"").skip(1) {
        let (path, rest) = part.split_once("\",\"edition\":\"")?;
        let edition = rest.split('"').next().filter(|_| !path.contains('"'))?;
        found.push((path.replace("\\\\", "\\"), edition.to_string()));
    }
    found.sort_unstable();
    found.dedup();
    Some(found)
}

/// The crate the target at `path` is of: its directory in `crates/`, which has the crate's name
/// (a test holds that).
fn crate_of(path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    let (_, inside) = path.rsplit_once("/crates/")?;
    inside.split('/').next().map(str::to_string)
}

/// `targets` in pieces of one edition whose paths have at most `limit` characters (or are one path).
fn pieces(targets: Vec<Target>, limit: usize) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = vec![];
    let mut length = 0;
    for (path, edition) in targets {
        // With the space before it and quotes around it.
        let more = path.chars().count() + 3;
        match out.last_mut() {
            Some((e, paths)) if *e == edition && length + more <= limit => {
                paths.push(path);
                length += more;
            }
            _ => {
                out.push((edition, vec![path]));
                length = more;
            }
        }
    }
    out
}

#[cfg(test)]
#[path = "rustfmt_tests.rs"]
mod tests;
