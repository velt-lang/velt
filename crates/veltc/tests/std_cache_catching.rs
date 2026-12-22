//! A std function's object in the std cache is the same whether a program that catches panics
//! stored it or one that doesn't (#4951). The key doesn't say which kind of program compiled
//! it, and velt_opt compiles code differently where the program has cleanup pads (it keeps
//! promoted memory current on unwind edges): every object is compiled as in a program that
//! catches (veltc `std_cache::compile::as_if_catching`). Before, `pushLong` and
//! `pushLongNegative` (std/lang/number/integer) got a pad in one kind of program only, under
//! one key: a program that catches could be served the object without it, and one that doesn't
//! could link an object naming a personality nothing defined. Both programs link and run.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

mod no_window;
mod test_dir;

/// Catches a panic (cleanup pads in the program) and prints integers.
const CATCHES: &str = r#"import { catchPanic } from "velt/task";

async function main() {
  const n = await catchPanic(async () => 123456789);
  console.log(n, -987654321, 42);
}
"#;

/// Prints the same integers and catches nothing.
const PLAIN: &str = r#"async function main() {
  console.log(123456789, -987654321, 42);
}
"#;

/// Every file under `dir`, by its path relative to `dir`, with its bytes.
fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let path = e.path();
            if path.is_dir() {
                todo.push(path);
            } else if let Ok(bytes) = std::fs::read(&path) {
                out.insert(path.strip_prefix(dir).unwrap().to_path_buf(), bytes);
            }
        }
    }
    out
}

/// What of a cached std file is compared. On Windows a COFF object's header holds the time it was
/// written (`TimeDateStamp`, bytes 4..8), so two builds of the same code differ there, and so does
/// the entry's `.check`, made from the whole file: the stamp is masked and the `.check` left out.
fn comparable(path: PathBuf, mut bytes: Vec<u8>) -> Option<(PathBuf, Vec<u8>)> {
    if cfg!(windows) {
        if path.extension().is_some_and(|e| e == "check") {
            return None;
        }
        if let Some(stamp) = bytes.get_mut(4..8) {
            stamp.fill(0);
        }
    }
    Some((path, bytes))
}

#[test]
fn a_std_object_is_the_same_from_a_program_that_catches_and_one_that_does_not() {
    let tmp = test_dir::TestDir::new();
    let dir = tmp.path();
    // Build `src` in release with the std cache on, filling cache `cache`; its std objects.
    let objects = |name: &str, src: &str| {
        let cache = dir.join(format!("cache-{name}"));
        std::fs::write(dir.join(format!("{name}.velt")), src).unwrap();
        let o = crate::no_window::command(env!("CARGO_BIN_EXE_velt"))
            .args(["build", "--release", &format!("{name}.velt"), "-o", name])
            .current_dir(dir)
            .env("VELT_STD_OBJECT", "1")
            .env("VELT_BUILD_CACHE", &cache)
            .env("VELT_BUILD_STAMP", "off")
            .env("VELT_PREBUILT_HOOKS", "0")
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        let stdfn = (files(&cache).into_iter())
            .filter(|(p, _)| p.components().any(|c| c.as_os_str() == "stdfn"))
            .filter_map(|(p, bytes)| comparable(p, bytes))
            .collect::<BTreeMap<_, _>>();
        assert!(!stdfn.is_empty(), "{name}: no std objects stored");
        // It links (a program without pads gets the personality its objects name from an
        // object of its own: veltc `std_cache::personality`) and runs.
        let exe = dir
            .join(name)
            .with_extension(std::env::consts::EXE_EXTENSION);
        let run = crate::no_window::command(&exe).output().unwrap();
        assert_eq!(
            String::from_utf8_lossy(&run.stdout),
            "123456789 -987654321 42\n",
            "{name}: exit {:?}: {}",
            run.status.code(),
            String::from_utf8_lossy(&run.stderr)
        );
        stdfn
    };
    let catches = objects("catches", CATCHES);
    let plain = objects("plain", PLAIN);
    let shared: Vec<&PathBuf> = plain.keys().filter(|k| catches.contains_key(*k)).collect();
    assert!(!shared.is_empty(), "the two programs share no std function");
    let differ: Vec<&&PathBuf> = (shared.iter())
        .filter(|k| catches[**k] != plain[**k])
        .collect();
    assert!(
        differ.is_empty(),
        "{} of {} keys hold other objects: {differ:?}",
        differ.len(),
        shared.len()
    );
}
