//! The generator host of std's generators that comes with the toolchain: what [`super::host`]
//! runs when the build cache has no host of its own yet, so a first build that uses `JSON.parse`
//! or `JSON.stringify` (before `velt cache warm` has run, or in CI, where it doesn't) does not
//! compile and link one (0.6-0.9 s).
//!
//! ```text
//! <prefix>/lib/generate-host/<target>/<source key>/host
//! <prefix>/lib/generate-host/<target>/<source key>/manifest
//! ```
//!
//! - One host with every generator std declares, made when a release is packaged ([`ship`], `velt
//!   cache generator-host --out <prefix>/lib/generate-host`): a program's host has the generators
//!   of the std modules it uses (`run.rs`), which are among them whichever they are. The source
//!   key is the hash of the host's source.
//! - The manifest names nothing of a machine: the compiler's version line, the host's hash, the
//!   generators it serves, and each std file the host's build read, as its content hash and its
//!   path below the std root.
//! - **Found** ([`find`]) by an installed `velt` only (`<prefix>/bin/velt` with `<prefix>/std` as
//!   its std root), for a host of std's generators (its root beside the std root), when it serves
//!   all the program needs, the manifest's version line is this compiler's, the host's bytes hash
//!   as it says, and every std file hashes as it says now (checked as hook objects are:
//!   [`Check`]): a toolchain whose std was edited builds its own host, as without a shipped one.
//!   The files become the host's inputs ([`super::host::Host`]), so the program's build stamp and
//!   the output cache see them as they see a built host's.
//! - One that doesn't run (this machine can't start it) is left for a host the cache builds
//!   ([`super::host::run`]).
//! - Never copied into the build cache: a host the cache builds later is found there first.

use std::path::{Path, PathBuf};

use crate::driver::std_cache::shipped::{host_compiler_line, relative, Check};

/// The first line of a manifest; one of another form finds nothing.
const HEADER: &str = "velt shipped generator host 2";
/// Its last line: a manifest cut short lacks it.
const END: &str = "end";

/// Set for the `velt check` [`ship`] runs: it must build the host, not run the one the
/// toolchain already carries (packaging into a prefix that has one).
const BUILD_ENV: &str = "VELT_GENERATE_HOST_BUILD";

/// The executable's name.
pub(super) const EXE: &str = if cfg!(windows) { "host.exe" } else { "host" };

/// What a manifest holds.
#[derive(Debug, PartialEq, Eq)]
struct Manifest {
    compiler: String,
    host: String,
    /// The generators: (module, function).
    serves: Vec<(String, String)>,
    /// (content hash, path below the std root).
    files: Vec<(String, String)>,
}

impl Manifest {
    fn parse(text: &str) -> Option<Manifest> {
        let mut lines = text.lines();
        if lines.next()? != HEADER {
            return None;
        }
        let compiler = lines.next()?.strip_prefix("compiler ")?.to_string();
        let host = lines.next()?.strip_prefix("host ")?.to_string();
        let (mut serves, mut files) = (vec![], vec![]);
        for line in lines {
            if line == END {
                return Some(Manifest {
                    compiler,
                    host,
                    serves,
                    files,
                });
            }
            if let Some(served) = line.strip_prefix("serves ") {
                let (module, function) = served.split_once(' ')?;
                serves.push((module.to_string(), function.to_string()));
                continue;
            }
            let (hash, rel) = line.strip_prefix("file ")?.split_once(' ')?;
            files.push((hash.to_string(), rel.to_string()));
        }
        None
    }

    fn render(&self) -> String {
        let mut s = format!("{HEADER}\ncompiler {}\nhost {}\n", self.compiler, self.host);
        for (module, function) in &self.serves {
            s.push_str(&format!("serves {module} {function}\n"));
        }
        for (hash, rel) in &self.files {
            s.push_str(&format!("file {hash} {rel}\n"));
        }
        s.push_str(END);
        s.push('\n');
        s
    }
}

/// The key a host of source `src` is shipped under.
fn source_key(src: &str) -> String {
    vpm::probe::content_hash(src.as_bytes())[..32].to_string()
}

/// Where an installed `velt` keeps its shipped hosts: `<prefix>/lib/generate-host/<target>`,
/// when the running `velt` is `<prefix>/bin/velt` and `std_root` is `<prefix>/std`.
fn dir_of(exe: &Path, std_root: &Path) -> Option<PathBuf> {
    let bin = exe.parent()?;
    if bin.file_name()? != "bin" {
        return None;
    }
    let prefix = bin.parent()?;
    if prefix.join("std") != std_root {
        return None;
    }
    let target = velt_codegen_llvm::host_triple();
    let dir = prefix.join("lib").join("generate-host").join(target);
    dir.is_dir().then_some(dir)
}

/// The shipped host that serves the std generators `needs` ((module, function)), for a host whose
/// root is `root`, with its inputs as build-stamp `file` entries of the std files as they are now
/// (module docs).
pub(super) fn find(root: &Path, needs: &[(String, String)]) -> Option<(PathBuf, Vec<String>)> {
    if std::env::var_os(BUILD_ENV).is_some() {
        return None;
    }
    let std_root = velt_loader::std_root()?;
    if root.parent()? != std_root {
        return None;
    }
    let dir = dir_of(&std::env::current_exe().ok()?, &std_root)?;
    let check = Check::new(crate::build_cache::cache());
    let compiler = host_compiler_line();
    let mut hosts: Vec<PathBuf> = (std::fs::read_dir(dir).ok()?.flatten())
        .map(|e| e.path())
        .collect();
    hosts.sort();
    (hosts.iter()).find_map(|dir| find_in(&check, dir, needs, &std_root, &compiler))
}

/// Whether this toolchain carries a host at all.
pub(super) fn carried() -> bool {
    let std_root = velt_loader::std_root();
    std::env::var_os(BUILD_ENV).is_none()
        && (std_root.zip(std::env::current_exe().ok()))
            .is_some_and(|(std_root, exe)| dir_of(&exe, &std_root).is_some())
}

/// [`find`] in the host directory `dir`, for the std at `std_root` and version line `compiler`,
/// checked by `check`.
fn find_in(
    check: &Check,
    dir: &Path,
    needs: &[(String, String)],
    std_root: &Path,
    compiler: &str,
) -> Option<(PathBuf, Vec<String>)> {
    let path = dir.join("manifest");
    let text = std::fs::read_to_string(&path).ok()?;
    let manifest = Manifest::parse(&text)?;
    if manifest.compiler != compiler || needs.iter().any(|n| !manifest.serves.contains(n)) {
        return None;
    }
    let exe = dir.join(EXE);
    let files = check.files(
        &path,
        &text,
        &exe,
        &manifest.host,
        std_root,
        &manifest.files,
    )?;
    Some((exe, files))
}

/// The generators the host of source `src` serves (`run.rs` `HostPlan::source`).
fn served(src: &str) -> Vec<(String, String)> {
    let entry = |l: &str| {
        let (key, rest) = l
            .trim()
            .strip_prefix("{ key: \"")?
            .split_once("\", fn: \"")?;
        let (function, _) = rest.split_once('"')?;
        Some((key.to_string(), function.to_string()))
    };
    src.lines().filter_map(entry).collect()
}

/// Write host `exe` (of source `src`, built from the std at `std_root` reading the files of
/// build-stamp entries `inputs`) and its manifest into `<out>/<target>/<source key>`.
fn write(
    out: &Path,
    src: &str,
    exe: &Path,
    inputs: &[String],
    std_root: &Path,
) -> Result<PathBuf, String> {
    let mut files = vec![];
    for entry in inputs.iter().filter(|e| e.starts_with("file ")) {
        files.push(relative(entry, std_root)?);
    }
    let said = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
    let bytes = std::fs::read(exe).map_err(|e| said(exe, e))?;
    let manifest = Manifest {
        compiler: host_compiler_line(),
        host: vpm::probe::content_hash(&bytes),
        serves: served(src),
        files,
    };
    let dir = out
        .join(velt_codegen_llvm::host_triple())
        .join(source_key(src));
    std::fs::create_dir_all(&dir).map_err(|e| said(&dir, e))?;
    let to = dir.join(EXE);
    std::fs::copy(exe, &to).map_err(|e| said(&to, e))?;
    let path = dir.join("manifest");
    std::fs::write(&path, manifest.render()).map_err(|e| said(&path, e))?;
    Ok(dir)
}

/// The program [`ship`] checks to have the host built: it uses a function of every std module
/// that declares generated ones (`shipped_tests.rs` compares it with std).
const PROBE: &str = include_str!("shipped_probe.velt");

/// `velt cache generator-host --out <dir>`: build the host of std's generators (by checking a program
/// that uses them all, with a build cache of its own) and write it with its manifest into
/// `<dir>/<target>/<source key>`, as a toolchain carries it in `lib/generate-host`. The user's
/// build cache is neither read nor written.
pub(crate) fn ship(out: &Path) -> Result<PathBuf, String> {
    let std_root = velt_loader::std_root().ok_or("no std root")?;
    let tmp =
        Temp(std::env::temp_dir().join(format!("velt-generator-host-{}", std::process::id())));
    std::fs::create_dir_all(&tmp.0).map_err(|e| format!("{}: {e}", tmp.0.display()))?;
    let probe = tmp.0.join("probe.velt");
    std::fs::write(&probe, PROBE).map_err(|e| e.to_string())?;
    let cache = tmp.0.join("cache");
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let status = std::process::Command::new(exe)
        .arg("check")
        .arg(&probe)
        .env("VELT_BUILD_CACHE", &cache)
        .env("VELT_STD", &std_root)
        .env(BUILD_ENV, "1")
        // A check that knows std's functions without their bodies asks for no code of JSON's.
        .env("VELT_STD_KNOWN", "off")
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err("the program that builds the generator host does not check".into());
    }
    let homes: Vec<PathBuf> = std::fs::read_dir(cache.join("generate-host"))
        .map_err(|e| format!("no generator host was built: {e}"))?
        .flatten()
        .map(|e| e.path())
        .collect();
    // Code a generator wrote may ask for more in a round of its own, with a host of only those.
    let source = |home: &PathBuf| std::fs::read_to_string(home.join(super::host::SOURCE));
    let sources = homes.iter().filter_map(|h| Some((h, source(h).ok()?)));
    let (home, src) = sources
        .max_by_key(|(_, src)| served(src).len())
        .ok_or("no generator host was built")?;
    // One that lacks any fits few programs, and each first build of the others makes its own.
    let serves = served(&src);
    let missing: Vec<String> = (declared(&std_root)?.into_iter())
        .filter(|g| !serves.contains(g))
        .map(|(module, function)| format!("{module} {function}"))
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "the generator host lacks generators std declares: {} (`shipped_probe.velt` uses each)",
            missing.join(", ")
        ));
    }
    let host = home.join(EXE);
    let stamp = std::fs::read_to_string(crate::driver::stamp::path(&host))
        .map_err(|e| format!("the host's build stamp: {e}"))?;
    let inputs = crate::driver::stamp::generator_inputs_of(&stamp, &host);
    write(out, &src, &host, &inputs, &std_root)
}

/// The generators std declares (`export declare generated("<module>") function <name>`).
fn declared(std_root: &Path) -> Result<Vec<(String, String)>, String> {
    let mut found = vec![];
    let mut dirs = vec![std_root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        let said = |e: std::io::Error| format!("{}: {e}", dir.display());
        for entry in std::fs::read_dir(&dir).map_err(said)? {
            let path = entry.map_err(said)?.path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            let name = path.to_string_lossy();
            if !name.ends_with(".velt") || name.ends_with(".test.velt") {
                continue;
            }
            let text = std::fs::read_to_string(&path).map_err(said)?;
            found.extend(text.lines().filter_map(|line| {
                let line = line.strip_prefix("export declare generated(\"")?;
                let (module, rest) = line.split_once("\") function ")?;
                let function = rest.split(['<', '(']).next()?;
                Some((module.to_string(), function.to_string()))
            }));
        }
    }
    Ok(found)
}

/// A directory of this process's, removed when dropped.
struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
#[path = "shipped_tests.rs"]
mod tests;
