//! Goldens passed by identity: a run of a golden is not built and run again when everything it
//! would build, link and run with is what a run that passed built, linked and ran with.
//!
//! A run's key is the hash of two parts. `velt` takes the first inside the run's own build, where
//! code generation would start (`VELT_VIR_KEY_OUT`, crates/veltc/src/driver/vir_key.rs): the
//! optimized VIR, the objects std's caches give the link (by their bytes), the code generation
//! options, the C libraries, the runtime's kind and the warnings it prints. This test gives it the
//! second as `VELT_VIR_KEY_SALT` ([`Skip::salt`]): the [`floor`] (the sources of what runs after
//! the key or is linked: backends, linker, runtime, this test; the toolchain, the machine and the
//! environment), the golden's own files, and the run's command line and the variables it sets.
//! With `VELT_GOLDEN_PASSED=<file>` (keys of runs that passed, one per line) a build whose key is
//! listed ends right there and the run counts as passed by identity; any other run builds and runs
//! as usual. With `VELT_GOLDEN_RECORD=<file>`, the keys of every run of each golden that passed
//! (by identity too) are written there, for the next run's `VELT_GOLDEN_PASSED`.
//!
//! Never passed by identity (always built and run): goldens that expect a compile error (no key:
//! their build fails before it); goldens in a package (C sources, dependencies, files the build
//! writes beside them); goldens that need a service (`// requires-env:`); and goldens whose
//! source, or a helper module of theirs, finds files by the script's path (`import.meta`,
//! `argv()[1]`, `__dirname`, ...), so the files beside them are inputs no key holds.

mod floor;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use velt_build_cache::KeyHasher;

/// What the goldens' runs skip and record (module docs); `None` when neither is asked for.
pub struct Skip {
    floor: String,
    root: PathBuf,
    passed: Option<PathBuf>,
    record: Option<PathBuf>,
}

/// What a run's build said about its key (`VELT_VIR_KEY_OUT`).
pub enum Key {
    /// The build found no key (it failed, or stopped before code generation).
    None,
    /// The key, of a run that goes on as usual.
    Built(String),
    /// The key, listed as passed: nothing was built or run.
    Passed(String),
}

/// What checking one golden found: its failures, and the keys of its runs with how many of them
/// passed by identity.
#[derive(Clone, Default)]
pub struct Checked {
    pub errs: Vec<String>,
    pub keys: Vec<String>,
    pub runs: usize,
    pub by_identity: usize,
}

impl Checked {
    /// Whether the run whose build wrote `key_file` passed by identity: counted, with its key.
    pub fn by_identity(&mut self, key_file: &Path) -> bool {
        match Skip::read(key_file) {
            Key::Passed(k) => {
                self.keys.push(k);
                self.by_identity += 1;
                true
            }
            _ => false,
        }
    }
}

/// Markers in a golden's source of files found by the script's own path.
const BESIDE: &[&str] = &[
    "import.meta",
    "argv()[1]",
    "argv[1]",
    "__dirname",
    "__filename",
    "VELT_SCRIPT",
];

impl Skip {
    /// From `VELT_GOLDEN_PASSED` and `VELT_GOLDEN_RECORD`, for the checkout at `root` and the
    /// `velt` at `velt`.
    pub fn from_env(root: &Path, velt: &Path) -> Option<Skip> {
        let path = |name: &str| {
            std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(|v| std::path::absolute(PathBuf::from(v)).unwrap_or_default())
        };
        let (passed, record) = (path("VELT_GOLDEN_PASSED"), path("VELT_GOLDEN_RECORD"));
        if passed.is_none() && record.is_none() {
            return None;
        }
        Some(Skip {
            floor: floor::floor(root, velt),
            root: root.to_path_buf(),
            passed: passed.filter(|p| p.is_file()),
            record,
        })
    }

    /// Why the golden `file` is always built and run, if it is (module docs).
    pub fn always_runs(&self, file: &Path) -> Option<&'static str> {
        if file
            .parent()
            .and_then(vpm::manifest::find_package_root)
            .is_some()
        {
            return Some("in a package");
        }
        let src = std::fs::read_to_string(file).unwrap_or_default();
        if src
            .lines()
            .take(10)
            .any(|l| l.trim().starts_with("// requires-env:"))
        {
            return Some("needs a service");
        }
        if sources_of(file)
            .iter()
            .any(|s| BESIDE.iter().any(|m| s.contains(m)))
        {
            return Some("reads files beside it");
        }
        None
    }

    /// The salt of a run of the golden `file` (`rel` in the checkout) whose build is `build` and
    /// whose program runs with `vars` (`exe`: as its own command, after `velt build`), with paths
    /// in `work` and the checkout written as names that don't depend on where they are.
    pub fn salt(
        &self,
        file: &Path,
        rel: &str,
        build: &Command,
        exe: bool,
        vars: &[(String, String)],
        work: &Path,
    ) -> String {
        let local = |s: &str| {
            s.replace(&*work.to_string_lossy(), "<work>")
                .replace(&*self.root.to_string_lossy(), "<checkout>")
        };
        let mut h = KeyHasher::new();
        h.part(b"velt golden run 1");
        h.part(self.floor.as_bytes());
        h.part(rel.replace('\\', "/").as_bytes());
        for ext in ["velt", "out", "stderr", "code"] {
            h.part(ext.as_bytes());
            h.part(&std::fs::read(file.with_extension(ext)).unwrap_or_default());
        }
        h.part(
            build
                .get_program()
                .to_string_lossy()
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or("")
                .as_bytes(),
        );
        for arg in build.get_args() {
            h.part(local(&arg.to_string_lossy()).as_bytes());
        }
        let mut env: Vec<_> = (build.get_envs())
            .map(|(n, v)| {
                let v = v.map(|v| local(&v.to_string_lossy()));
                (n.to_string_lossy().into_owned(), v)
            })
            .collect();
        env.sort();
        h.part(format!("{env:?} exe={exe}").as_bytes());
        for (name, value) in vars {
            h.part(name.as_bytes());
            h.part(local(value).as_bytes());
        }
        h.finish().hex()
    }

    /// Make `build` (a `velt build` or `velt run`) take its key, write it to `out` and stop at a
    /// key that passed.
    pub fn arm(&self, build: &mut Command, salt: &str, out: &Path) {
        let _ = std::fs::remove_file(out);
        build
            .env("VELT_VIR_KEY_OUT", out)
            .env("VELT_VIR_KEY_SALT", salt);
        if let Some(passed) = &self.passed {
            build.env("VELT_VIR_KEY_PASSED", passed);
        }
    }

    /// What the build armed with `out` ([`Skip::arm`]) wrote.
    pub fn read(out: &Path) -> Key {
        let text = std::fs::read_to_string(out).unwrap_or_default();
        let mut lines = text.lines();
        match (lines.next().map(str::trim), lines.next().map(str::trim)) {
            (Some(k), Some("passed")) if !k.is_empty() => Key::Passed(k.to_string()),
            (Some(k), _) if !k.is_empty() => Key::Built(k.to_string()),
            _ => Key::None,
        }
    }

    /// List the goldens `by_identity` (each with how many of its runs) and write `keys` (of the
    /// runs of goldens that passed) to `VELT_GOLDEN_RECORD`, if asked.
    pub fn report(&self, by_identity: &[String], keys: &BTreeSet<String>) {
        for g in by_identity {
            println!("golden: passed by identity {g} runs");
        }
        println!(
            "golden: {} goldens passed by identity, wholly or in part (crates/veltc/tests/golden_skip)",
            by_identity.len()
        );
        self.record(keys);
    }

    fn record(&self, keys: &BTreeSet<String>) {
        let Some(path) = &self.record else { return };
        let text: String = keys.iter().map(|k| format!("{k}\n")).collect();
        if let Err(e) = std::fs::write(path, text) {
            println!(
                "golden: cannot write the passed keys to {}: {e}",
                path.display()
            );
        }
    }
}

/// The source of the golden `file` and of the helper modules of its directory it names
/// (`_name.velt`, `_name/` with its files), and of theirs.
fn sources_of(file: &Path) -> Vec<String> {
    let dir = file.parent().unwrap_or(Path::new("."));
    let mut seen: BTreeSet<PathBuf> = BTreeSet::new();
    let mut todo = vec![file.to_path_buf()];
    let mut out = vec![];
    while let Some(f) = todo.pop() {
        if !seen.insert(f.clone()) {
            continue;
        }
        let Ok(src) = std::fs::read_to_string(&f) else {
            continue;
        };
        for helper in helpers_named(dir, &src) {
            if helper.is_dir() {
                let files = std::fs::read_dir(&helper).into_iter().flatten().flatten();
                todo.extend(
                    files
                        .map(|e| e.path())
                        .filter(|p| p.extension().is_some_and(|e| e == "velt")),
                );
            } else {
                todo.push(helper);
            }
        }
        out.push(src);
    }
    out
}

/// The helper modules of `dir` (names starting with `_`) that `src` names.
fn helpers_named(dir: &Path, src: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return vec![];
    };
    (entries.flatten())
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_stem().unwrap_or_default().to_string_lossy();
            name.starts_with('_') && src.contains(&*name)
        })
        .collect()
}
