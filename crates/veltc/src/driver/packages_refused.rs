//! The packages that were found to be nothing for std's unit (velt_sema `units::fit`, #7066), for what
//! their own code does: a function made of an `any`, a field without a written type, code for the
//! graphics card. The maker of a unit (`units_background`) finds that of the packages of a program
//! together. Then it makes a unit of each alone, with what that one depends on ([`single_out`]), and
//! leaves a note for each that is refused. The next check has the others in its unit.
//!
//! A note is of the package's contents, not of its name, and of this compiler; it stands for a day, as
//! the mark of a unit that can't be made does.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;

use super::units_background::REFUSED_FOR;

/// The build cache's kind for the notes.
const KIND: &str = "packages-refused";

/// The packages, by name and with commas between them, that alone go into the unit of a process.
const ONLY: &str = "VELT_UNITS_ONLY";

/// The packages of the program a maker's process checked.
static OF_PROGRAM: Mutex<Option<vpm::PackageGraph>> = Mutex::new(None);

/// The packages of `graph` that may be in std's unit, but for the refused ones (`vpm::PackageGraph::stored`),
/// and why each of the others is checked with the program.
pub(super) fn stored(graph: &vpm::PackageGraph) -> (BTreeSet<String>, Vec<(&str, &'static str)>) {
    if velt_sema::makes_only_packages() {
        *OF_PROGRAM.lock().unwrap_or_else(|e| e.into_inner()) = Some(graph.clone());
    }
    let refused = noted(graph);
    let mut stored = graph.stored(&refused);
    if let Ok(only) = std::env::var(ONLY) {
        let only: BTreeSet<&str> = only.split(',').collect();
        stored.retain(|name| only.contains(name.as_str()));
    }
    let said = match velt_sema::units_packages_say() {
        true => graph.said_kept_out(&refused),
        false => vec![],
    };
    (stored, said)
}

/// The packages of `graph` that a note stands for.
fn noted(graph: &vpm::PackageGraph) -> BTreeSet<String> {
    let Some(cache) = crate::build_cache::cache() else {
        return BTreeSet::new();
    };
    let dir = cache.own_dir(KIND);
    let stands = |contents: &str| {
        let written = std::fs::metadata(dir.join(name(contents))).and_then(|m| m.modified());
        written.is_ok_and(|w| w.elapsed().is_ok_and(|age| age < REFUSED_FOR))
    };
    (graph.fixed_contents().into_iter())
        .filter(|(_, contents)| stands(contents))
        .map(|(name, _)| name)
        .collect()
}

/// The name of the note for `contents`.
fn name(contents: &str) -> String {
    let mut name = velt_build_cache::KeyHasher::new();
    name.part(crate::commands::version::version_line().as_bytes());
    name.part(contents.as_bytes());
    name.finish().hex()
}

/// The unit of the packages of `program` was refused: makes one of each of them alone, in a
/// directory below `dir` that goes afterwards, and notes those that are refused. Gives their names.
pub(super) fn single_out(program: &Path, dir: &Path) -> Vec<String> {
    let found = || -> Option<Vec<String>> {
        if std::env::var_os(ONLY).is_some() {
            return None;
        }
        let graph = OF_PROGRAM.lock().ok()?.take()?;
        let stored = graph.stored(&noted(&graph));
        if stored.len() < 2 {
            return None;
        }
        let cache = crate::build_cache::cache()?;
        let notes = cache.own_dir_for_write(KIND).ok()?;
        let contents = graph.fixed_contents();
        let mut out = vec![];
        for package in &stored {
            let with = graph.with_dependencies(package);
            // One that needs a refused one is left out with it.
            if out.iter().any(|o| with.contains(o)) {
                continue;
            }
            let (Some(why), Some(contents)) = (refused(program, dir, &with), contents.get(package))
            else {
                continue;
            };
            let _ = std::fs::write(notes.join(name(contents)), format!("{package}: {why}\n"));
            out.push(package.clone());
        }
        Some(out)
    };
    found().unwrap_or_default()
}

/// Why no unit has the packages `with` of `program`, if so.
fn refused(program: &Path, dir: &Path, with: &BTreeSet<String>) -> Option<String> {
    let dir = Apart::new(dir)?;
    let mark = dir.0.join("one.mark");
    std::fs::write(&mark, "started\n").ok()?;
    let with: Vec<&str> = with.iter().map(String::as_str).collect();
    let mut cmd = Command::new(std::env::current_exe().ok()?);
    cmd.args(["cache", "make-packages-unit", "--mark"])
        .arg(&mark)
        .arg("--program")
        .arg(program)
        .env(ONLY, with.join(","))
        .env("VELT_UNITS_DISK", &dir.0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd.status().ok()?;
    let said = std::fs::read_to_string(&mark).ok()?;
    let mut lines = said.lines();
    (lines.next() == Some("refused")).then(|| lines.nth(1).unwrap_or_default().to_string())
}

/// A directory that goes with this.
struct Apart(PathBuf);

impl Apart {
    fn new(below: &Path) -> Option<Apart> {
        let dir = below.join(format!("warm-apart-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok()?;
        Some(Apart(dir))
    }
}

impl Drop for Apart {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
