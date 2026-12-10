//! The checker's passes that run on several threads (`velt_sema::par`) change nothing but the
//! time: every golden in the sample (every golden with `VELT_VIR_IDENTITY=all`), those that
//! report errors included, built with `--emit vir` with `VELT_SEMA_THREADS=1` (everything on the
//! checking thread) and with `VELT_SEMA_THREADS=4`, gives the same VIR and reports the same
//! diagnostics. A difference is a pass whose results depend on the order its threads finish in.
//!
//! Long, a part of `eager_std_identity`, which `cargo xtask affected` runs with `--ignored`.

use super::{in_sample, no_window, test_dir};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// Goldens whose VIR differs between any two runs, threads or not, each with its issue:
/// generated function names (#2226).
const VARIES: &[(&str, u32)] = &[("lang/union_erased_layout.velt", 2226)];

/// The `.velt` files under `dir`, those under `errors/` too.
fn programs(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let p = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if p.is_dir() {
            programs(&p, out);
        } else if name.ends_with(".velt") && !name.starts_with('_') {
            out.push(p);
        }
    }
}

/// `--emit vir` of `file` with `threads` sema threads: whether it built, what it printed and
/// what it reported.
fn vir(file: &Path, home: &Path, threads: usize) -> (bool, Vec<u8>, Vec<u8>) {
    let mut c = no_window::command(env!("CARGO_BIN_EXE_velt"));
    c.arg("build")
        .arg(file)
        .args(["--emit", "vir"])
        .current_dir(file.parent().unwrap())
        .env("VELT_HOME", home)
        .env("VELT_REGISTRY", home.join("registry"))
        .env("VELT_BUILD_CACHE", "off")
        .env("VELT_BUILD_STAMP", "off")
        .env("VELT_SEMA_THREADS", threads.to_string())
        .env_remove("VELT_SEMA_TIMINGS");
    let out = c.output().unwrap();
    (out.status.success(), out.stdout, out.stderr)
}

/// How `file` differs with one sema thread and with four, if it does: the first line that
/// differs. `built` counts the programs that build both ways.
fn differs(file: &Path, home: &Path, built: &AtomicUsize) -> Option<String> {
    let (one_ok, one, one_err) = vir(file, home, 1);
    let (four_ok, four, four_err) = vir(file, home, 4);
    if one_ok && four_ok {
        built.fetch_add(1, Ordering::Relaxed);
    }
    if one_ok != four_ok {
        return Some(format!("builds with 1 thread: {one_ok}; with 4: {four_ok}"));
    }
    for (what, a, b) in [("reported", &one_err, &four_err), ("VIR", &one, &four)] {
        if a == b {
            continue;
        }
        let (a, b) = (String::from_utf8_lossy(a), String::from_utf8_lossy(b));
        let found = a.lines().zip(b.lines()).find(|(x, y)| x != y);
        return Some(match found {
            Some((x, y)) => format!("{what}, 1 thread: {x}\n  4 threads: {y}"),
            None => format!("{what}: one is longer"),
        });
    }
    None
}

#[test]
#[ignore = "builds the sample of the goldens twice: `cargo xtask check` runs it with the identity above"]
fn goldens_are_the_same_with_one_sema_thread_and_with_four() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden");
    let mut files = vec![];
    programs(&root, &mut files);
    files.sort();
    assert!(files.len() > 1000, "{} goldens", files.len());
    let name_of = |p: &Path| -> String {
        let name = p.strip_prefix(&root).unwrap_or(p);
        name.to_string_lossy().replace('\\', "/")
    };
    if let Some(f) = std::env::var_os("VELT_GOLDEN") {
        let f = f.to_string_lossy().into_owned();
        files.retain(|p| p.to_string_lossy().contains(&f));
    }
    let filtered = std::env::var_os("VELT_GOLDEN").is_some();
    let sample = !super::every_golden();
    if sample {
        files.retain(|p| in_sample(&name_of(p)));
        eprintln!("the sample: {} goldens", files.len());
    }
    files.retain(|p| !VARIES.iter().any(|(n, _)| *n == name_of(p)));
    let shards = super::keep_shard(&mut files);
    let next = AtomicUsize::new(0);
    let built = AtomicUsize::new(0);
    let found = Mutex::new(vec![]);
    // Each build runs up to four threads of its own.
    let workers = std::thread::available_parallelism().map_or(2, |n| n.get().div_ceil(2));
    let home = test_dir::TestDir::new();
    std::thread::scope(|s| {
        for w in 0..workers {
            let (next, built, found, files) = (&next, &built, &found, &files);
            let home = home.path().join(w.to_string());
            let name_of = &name_of;
            s.spawn(move || {
                while let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if let Some(why) = differs(file, &home, built) {
                        found.lock().unwrap().push((name_of(file), why));
                    }
                }
            });
        }
    });
    let built = built.into_inner();
    assert!(
        filtered || built > if sample { 80 } else { 700 } / shards,
        "only {built} of {} goldens built",
        files.len()
    );
    let mut found = found.into_inner().unwrap();
    found.sort();
    let listed: Vec<String> = found
        .iter()
        .map(|(n, why)| format!("{n}\n  {why}"))
        .collect();
    assert!(
        listed.is_empty(),
        "{} goldens differ with one sema thread and with four:\n{}",
        listed.len(),
        listed.join("\n")
    );
}
