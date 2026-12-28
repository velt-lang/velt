//! Cargo fmt passes the absolute paths of the selected targets to one rustfmt.
//! On Windows the whole command, including the executable and flags, must fit in
//! 32,767 UTF-16 code units. Keep packages together and leave room for the rest.

use std::collections::BTreeSet;
use std::io;
use std::path::Path;
use std::time::Instant;

use super::{cargo, show, Gate};
use crate::graph::Graph;

const BUDGET: usize = 24_000;
const WARN: usize = 30_000;

impl Gate<'_> {
    pub(super) fn rustfmt(&mut self, graph: &Graph) -> Result<(), String> {
        let start = Instant::now();
        let result = check(self.root, graph, None, self.dry_run);
        if self.dry_run {
            return result;
        }
        let secs = start.elapsed().as_secs();
        self.timings.push(("cargo fmt --check".into(), secs));
        if let Err(fix) = result {
            self.summary();
            return Err(format!("FAILED: cargo fmt --check: {fix}"));
        }
        println!("\x1b[32m    ok ({secs}s)\x1b[0m");
        Ok(())
    }
}

/// Include a separator and both quotes even for a path without spaces.
fn cost(path: &Path) -> usize {
    path.to_string_lossy().encode_utf16().count() + 3
}

/// The workspace uses Cargo's standard target paths, including directory
/// targets such as tests/example/main.rs. A module inside a target costs no
/// argument of its own.
fn target_cost(dir: &Path) -> io::Result<usize> {
    let mut total = 0;
    for file in ["src/lib.rs", "src/main.rs", "build.rs"] {
        let path = dir.join(file);
        if path.try_exists()? {
            total += cost(&path);
        }
    }
    for sub in ["src/bin", "tests", "examples", "benches"] {
        let path = dir.join(sub);
        if !path.try_exists()? {
            continue;
        }
        for entry in path.read_dir()? {
            let path = entry?.path();
            if path.is_dir() {
                let main = path.join("main.rs");
                if main.try_exists()? {
                    total += cost(&main);
                }
            } else if path.extension().is_some_and(|s| s == "rs") {
                total += cost(&path);
            }
        }
    }
    Ok(total)
}

fn groups<'a>(packages: impl IntoIterator<Item = (&'a str, usize)>) -> Vec<Vec<&'a str>> {
    let mut out = vec![];
    let mut group = vec![];
    let mut used = 0;
    for (name, size) in packages {
        if size > WARN {
            eprintln!(
                "warning: {name} alone needs about {size} characters of target paths. \
                 Windows may need a shorter checkout path to run rustfmt."
            );
        }
        if !group.is_empty() && used + size > BUDGET {
            out.push(std::mem::take(&mut group));
            used = 0;
        }
        group.push(name);
        used += size;
    }
    if !group.is_empty() {
        out.push(group);
    }
    out
}

/// One timed step in both gates. Report every failing group before returning.
pub fn check(
    root: &Path,
    graph: &Graph,
    selected: Option<&BTreeSet<String>>,
    dry_run: bool,
) -> Result<(), String> {
    println!("\x1b[36m==> cargo fmt --check\x1b[0m");
    let mut packages = vec![];
    for (dir, name) in &graph.dirs {
        if selected.is_some_and(|names| !names.contains(name)) {
            continue;
        }
        let size = target_cost(&root.join("crates").join(dir))
            .map_err(|e| format!("cannot count targets of {name}: {e}"))?;
        packages.push((name.as_str(), size));
    }
    if packages.is_empty() {
        return Err("cargo fmt: no packages found".into());
    }
    let mut failed = vec![];
    for group in groups(packages) {
        let mut cmd = cargo(&["fmt", "--check"]);
        for name in group {
            cmd.args(["-p", name]);
        }
        println!("    {}", show(&cmd));
        if dry_run {
            continue;
        }
        match cmd.current_dir(root).status() {
            Ok(status) if status.success() => continue,
            Ok(_) => {}
            Err(e) => eprintln!("    cannot run cargo fmt: {e}"),
        }
        failed.push(show(&cmd).replace(" --check", ""));
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!("run {}", failed.join(" and ")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_package_once_even_at_the_limit_and_after_an_oversized_one() {
        let packages = [
            ("a", 9_000),
            ("b", 15_000),
            ("c", 1),
            ("d", 30_001),
            ("e", 0),
            ("f", 24_000),
        ];
        assert_eq!(
            groups(packages),
            [vec!["a", "b"], vec!["c"], vec!["d"], vec!["e", "f"]]
        );
        assert!(groups([]).is_empty());
    }

    #[test]
    fn the_checkout_prefix_counts_at_every_target() {
        let root = Path::new("long path/🦀");
        let file = Path::new("src/main.rs");
        assert_eq!(cost(&root.join(file)), cost(file) + 13);
    }
}
