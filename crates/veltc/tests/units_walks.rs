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

/// A program per module of std the goldens import, one in [`EVERY`] of the language's, and one in
/// [`EVERY_LOCKED`] of those that change a value under a lock, whose checks look into what the
/// functions called there do.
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
    let locked = |p: &PathBuf| std::fs::read_to_string(p).is_ok_and(|text| text.contains(".with("));
    let locked = goldens("lang").into_iter().filter(locked);
    picked.extend(locked.step_by(EVERY_LOCKED));
    picked.sort();
    picked.dedup();
    picked
}

const EVERY: usize = 100;
const EVERY_LOCKED: usize = 10;

/// What a std class's functions do under a lock depends on what the program extends it with.
const EXTENDS_UNDER_A_LOCK: &str = r#"
class Stamp extends Date {
  tags: string[] = [];
}

class Log {
  at: Stamp = new Stamp(0);
  lines: string[] = [];
}

function note(log: Log, from: Stamp, line: string[]): string {
  log.at.setTime(from.getTime());
  log.at.tags = line.slice();
  log.lines.push(...line);
  return log.at.toISOString();
}

function main() {
  const log = shared(new Mutex(new Log()));
  const from = new Stamp(86400000);
  const lines = ["a", "b"];
  console.log(log.with((l) => note(l, from, lines)));
  console.log(log.with((l) => l.lines.join() + l.at.tags.length));
  const out: Stamp[] = [];
  log.with((l) => {
    const copy = new Stamp(l.at.getTime());
    copy.setUTCHours(3);
    out.push(copy);
  });
  console.log(out[0].toISOString());
}
main();
"#;

/// Values with iterators a lock's callback goes through: the functions it runs there are read in the
/// program, though most of std's come with what the unit keeps of them, and a `new` in one makes an
/// object of the type its constructor gives `this`, which no other expression read need have. A
/// program each: one of them would tell the next.
const ITERATES_UNDER_A_LOCK: [(&str, &str); 3] = [
    (
        "Map<string, number>([[\"a\", 1]])",
        "find((x) => x > 0) ?? 0",
    ),
    (
        "Map<string, number>([[\"a\", 1]])",
        "reduce((a, x) => a + x, 0)",
    ),
    ("Set<number>([1])", "some((x) => x > 0) ? 1 : 0"),
];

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
    let extends = tmp.path().join("extends.velt");
    std::fs::write(&extends, EXTENDS_UNDER_A_LOCK).unwrap();
    programs.push(extends);
    for (i, (value, call)) in ITERATES_UNDER_A_LOCK.into_iter().enumerate() {
        let iterates = tmp.path().join(format!("iterates{i}.velt"));
        let text = format!(
            "const m = new Mutex(new {value});\nlet got = 0;\n\
             m.with((v) => {{ got = v.values().{call}; }});\nconsole.log(got);\n"
        );
        std::fs::write(&iterates, text).unwrap();
        programs.push(iterates);
    }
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
                // `2`: also the programs whose check costs less without the unit.
                let units = [("VELT_UNITS", "2"), ("VELT_UNITS_KEPT_CHECK", "1")];
                let (code, said) = velt(&args, &units);
                let own = |l: &&str| !l.starts_with("velt-units:");
                let errors: String = said.split_inclusive('\n').filter(own).collect();
                if whole != (code, errors) {
                    wrong.push(format!("{}:\n{}\n{said}", p.display(), whole.1));
                }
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
