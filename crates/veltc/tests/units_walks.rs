//! The walks kept in std's unit (velt_sema `body::lazy_std::live_kept`, #2943) are those of its
//! bodies: `VELT_UNITS_KEPT_CHECK=1` walks each body a check uses the kept walk of as well, and
//! stops at a difference. Without it a pass over std's code that starts to look at something new
//! could go on with what the unit keeps, and leave out code the program needs.

mod no_window;
mod test_dir;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The goldens in `dir`, by name.
fn goldens(dir: &str) -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/golden")
        .join(dir);
    let mut found: Vec<_> = (std::fs::read_dir(dir).unwrap().flatten())
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "velt"))
        .collect();
    found.sort();
    found
}

/// The modules of std `text` imports.
fn std_imports(text: &str) -> impl Iterator<Item = &str> {
    (text.lines())
        .filter(|l| l.starts_with("import") || l.starts_with('}'))
        .filter_map(|l| l.split_once("from \"velt/")?.1.split('"').next())
}

/// A program per module of std the goldens import, and one in [`EVERY`] of the language's.
fn programs() -> Vec<PathBuf> {
    let mut seen = BTreeSet::new();
    let mut picked: Vec<_> = goldens("std")
        .into_iter()
        .filter(|p| {
            let text = std::fs::read_to_string(p).unwrap_or_default();
            let new = std_imports(&text).filter(|m| seen.insert(m.to_string()));
            new.count() > 0
        })
        .collect();
    picked.extend(goldens("lang").into_iter().step_by(EVERY));
    picked
}

const EVERY: usize = 100;

/// Only std's code puts the function in `shared(...)` here, a holder of what the loop returns:
/// which closures change what they hold is asked then, as in a whole-program check (velt_sema
/// `local_async::record`).
const STD_SHARES_A_FUNCTION: &str = r#"
import { ForeignLoop, ForeignLoopWake } from "velt/task";

async function main() {
  const count = await ForeignLoop.run<() => number>(() => {
    let n = 0;
    return () => {
      n += 1;
      return n;
    };
  }, ForeignLoopWake.none());
  count();
  console.log(count());
}
"#;

#[test]
fn the_walks_std_s_unit_keeps_are_those_of_its_bodies() {
    let tmp = test_dir::TestDir::new();
    let disk = tmp.path().join("units");
    let velt = |args: &[&str], more: &[(&str, &str)]| {
        let out = no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(args)
            .current_dir(tmp.path())
            .env("VELT_BUILD_CACHE", "off")
            .env("VELT_UNITS_DISK", &disk)
            .env_remove("VELT_UNITS")
            .envs(more.iter().copied())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        (out.status.code(), said)
    };
    let (made, said) = velt(&["cache", "warm"], &[("VELT_UNITS", "auto")]);
    assert_eq!(made, Some(0), "{said}");

    let mut programs = programs();
    let shares = tmp.path().join("std_shares.velt");
    std::fs::write(&shares, STD_SHARES_A_FUNCTION).unwrap();
    programs.push(shares);
    assert!(programs.len() > 60, "{}", programs.len());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let served = std::sync::atomic::AtomicUsize::new(0);
    let order = std::sync::atomic::Ordering::Relaxed;
    let wrong = std::thread::scope(|s| {
        let work = || {
            let mut wrong = Vec::new();
            while let Some(p) = programs.get(next.fetch_add(1, order)) {
                let args = ["check", p.to_str().unwrap()];
                let whole = velt(&args, &[]);
                let units = [("VELT_UNITS", "auto"), ("VELT_UNITS_KEPT_CHECK", "1")];
                let by_units = velt(&args, &units);
                if whole != by_units {
                    wrong.push(format!("{}:\n{}\n{}", p.display(), whole.1, by_units.1));
                }
                let (_, said) = velt(&args, &[units[0], units[1], ("VELT_UNITS_SAY", "1")]);
                let loaded = said.contains("std's unit loaded from disk");
                served.fetch_add(usize::from(loaded), order);
            }
            wrong
        };
        let threads: Vec<_> = (0..3).map(|_| s.spawn(work)).collect();
        (threads.into_iter())
            .flat_map(|t| t.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    let served = served.into_inner();
    assert!(
        served * 10 > programs.len() * 9,
        "the unit served {served} of {}",
        programs.len()
    );
}
