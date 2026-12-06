//! The clang that compiles native IR: one LLVM version on every machine (#4195), the version the
//! pinned zig's clang is (`velt_toolchain::zig::LLVM_VERSION`). A system clang that reports exactly
//! that version is used (the same optimizer, and LLVM's own builds compile faster than zig's on
//! macOS and Windows); else zig's clang.
//!
//! zig ships its clang inside the `zig` executable: `zig clang <clang's arguments>` is that clang
//! with nothing of zig's in between (unlike `zig cc`), so it takes the same flags, stdin and stdout
//! as a system clang. The command registers how to get zig ([`crate::set_zig`]); this crate
//! downloads nothing.
//!
//! `$VELT_CLANG` is final: neither is tried. When zig can't be had (offline on the first build, a
//! failed download, a `$VELT_ZIG` that isn't the pinned zig) or its clang doesn't answer, the
//! system clang search (`clang_search`) is used, with a one-line warning naming the clang it
//! chose. Without a registered zig (the crate used as a library, its unit tests) the search is
//! used and nothing is said.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::Duration;

use crate::clang_probe::{
    file_key, judge, memo, probe_limit, real_file, run_limited, try_compile_with, ClangVersion,
    Probe, Ran,
};
use crate::llc::ZigSource;
use velt_codegen_cl::CodeCache;

/// A clang to start: a clang executable, or zig, started as `zig clang`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Clang {
    /// The file started.
    pub(crate) path: PathBuf,
    /// It is zig: its clang is the `clang` subcommand.
    pub(crate) zig: bool,
}

impl Clang {
    /// A command starting this clang, to which clang's arguments are added.
    pub(crate) fn command(&self) -> Command {
        let mut cmd = Command::new(&self.path);
        if self.zig {
            cmd.arg("clang");
        }
        cmd
    }
}

/// The pinned zig's clang, asked what it is.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ZigClang {
    pub(crate) zig: PathBuf,
    /// `zig <version> <first line of its clang's --version>`: what keys its objects, as a zig
    /// bump is an LLVM upgrade.
    pub(crate) banner: String,
    pub(crate) version: Option<ClangVersion>,
}

impl ZigClang {
    /// What `velt doctor` says of it.
    pub(crate) fn describe(&self) -> String {
        let llvm = (self.version.as_ref()).map_or("version unknown".into(), |v| v.describe());
        format!(
            "{} ({}, {llvm}): the pinned zig's clang; $VELT_CLANG names another",
            self.zig.display(),
            self.banner.split(" clang version").next().unwrap_or("zig"),
        )
    }
}

/// A system clang of exactly the pinned LLVM version.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct PinnedClang {
    pub(crate) path: PathBuf,
    /// The first line of its `--version`.
    pub(crate) banner: String,
    pub(crate) version: Option<ClangVersion>,
}

impl PinnedClang {
    /// What `velt doctor` says of it.
    pub(crate) fn describe(&self) -> String {
        let llvm = (self.version.as_ref()).map_or("version unknown".into(), |v| v.describe());
        format!(
            "{} ({llvm}): the pinned LLVM version, as the pinned zig's clang; $VELT_CLANG names \
             another",
            self.path.display()
        )
    }
}

/// Which clang compiles native IR.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Pick {
    /// A system clang of the pinned version.
    Pinned(PinnedClang),
    Zig(ZigClang),
    /// The system clang search's: `$VELT_CLANG`, no zig registered, or `why` zig's can't be used.
    Search {
        why: Option<String>,
    },
    /// `velt doctor`, which downloads nothing, with no zig installed yet: the first release build
    /// downloads it. Meanwhile the search's clang is what can compile.
    ZigLater,
}

/// What the zig in use answered: its version and its clang's `--version`.
#[derive(Debug)]
pub(crate) enum ZigAnswer {
    Answered { version: String, clang: String },
    Failed(String),
}

/// The LLVM version of the pinned zig's clang, registered by the command ([`set_pinned_llvm`]).
static PINNED_LLVM: OnceLock<&'static str> = OnceLock::new();

/// Registers the LLVM version the pinned zig's clang reports (`22.1.8`): a system clang of that
/// version compiles in its place. Called once by the command, with [`crate::set_zig`].
pub fn set_pinned_llvm(version: &'static str) {
    let _ = PINNED_LLVM.set(version);
}

/// Gives the pinned zig if it is installed, without downloading: see [`set_installed_zig`].
pub type InstalledZig = fn() -> Option<PathBuf>;

static INSTALLED: OnceLock<InstalledZig> = OnceLock::new();
static INSTALLED_PATH: OnceLock<PathBuf> = OnceLock::new();

/// Registers how to find the pinned zig without downloading it, for `velt doctor`
/// ([`crate::ask_every_clang`]), which describes what a release build would use and downloads
/// nothing. Called once by the command, with [`crate::set_zig`].
pub fn set_installed_zig(installed: InstalledZig) {
    let _ = INSTALLED.set(installed);
}

/// The zig [`set_installed_zig`] found, as a [`ZigSource`].
fn installed_path() -> Result<PathBuf, String> {
    INSTALLED_PATH
        .get()
        .cloned()
        .ok_or_else(|| "ICE: no installed zig".into())
}

/// The pick of this process, made once. A fallback is said once, on stderr, here (not by `velt
/// doctor`, whose clang line says it).
pub(crate) fn pick() -> &'static Pick {
    static PICK: OnceLock<Pick> = OnceLock::new();
    PICK.get_or_init(|| {
        let explicit = std::env::var_os("VELT_CLANG").is_some_and(|p| !p.is_empty());
        let mut source = crate::llc::zig_source();
        let diagnosing = crate::clang_probe::asks_every_clang();
        let mut later = false;
        if source.is_some() && diagnosing {
            match INSTALLED.get().and_then(|installed| installed()) {
                Some(zig) => {
                    let _ = INSTALLED_PATH.set(zig);
                    source = Some(installed_path);
                }
                None => later = true,
            }
        }
        let pin = PINNED_LLVM.get().copied();
        let pinned = |pin: &str| crate::clang_search::clang_of_version(pin);
        let ask = |zig: &Path| ask_zig(zig, memo(), probe_limit());
        let pick = pick_with(explicit, source, later, pin, &pinned, &ask);
        if let (Pick::Search { why: Some(why) }, false) = (&pick, diagnosing) {
            let using = crate::clang_search::describe_search_choice()
                .unwrap_or_else(|| "no system clang either".into());
            eprintln!("warning: {why}; compiling with {using}");
        }
        pick
    })
}

/// [`pick`], with `explicit` saying `$VELT_CLANG` is set, `source` the registered zig, `later`
/// that zig isn't installed and isn't to be downloaded now (`velt doctor`), `pin` the registered
/// LLVM version, `pinned` finding a system clang of a version, and `ask` asking a zig what it is.
pub(crate) fn pick_with(
    explicit: bool,
    source: Option<ZigSource>,
    later: bool,
    pin: Option<&str>,
    pinned: &dyn Fn(&str) -> Option<PinnedClang>,
    ask: &dyn Fn(&Path) -> ZigAnswer,
) -> Pick {
    let source = match source {
        Some(source) if !explicit => source,
        _ => return Pick::Search { why: None },
    };
    if let Some(found) = pin.and_then(pinned) {
        return Pick::Pinned(found);
    }
    if later {
        return Pick::ZigLater;
    }
    let cannot = |e: &str| Pick::Search {
        why: Some(format!(
            "the pinned zig's clang can't be used ({})",
            e.lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("")
                .trim()
        )),
    };
    let zig = match source() {
        Ok(zig) => zig,
        Err(e) => return cannot(&e),
    };
    let (version, clang) = match ask(&zig) {
        ZigAnswer::Answered { version, clang } => (version, clang),
        ZigAnswer::Failed(e) => return cannot(&e),
    };
    match judge(&clang) {
        Probe::Usable { banner, version: v } => Pick::Zig(ZigClang {
            banner: zig_banner(&version, &banner),
            version: v,
            zig,
        }),
        Probe::TooOld(v) => cannot(&format!("`{}` has {v}", zig.display())),
        _ => cannot(&format!("`{} clang --version` failed", zig.display())),
    }
}

/// What keys the objects of zig `version`'s clang, which says `clang` (its first line).
pub(crate) fn zig_banner(version: &str, clang: &str) -> String {
    format!(
        "zig {} {}",
        version.trim(),
        clang.lines().next().unwrap_or("").trim()
    )
}

/// What `zig` and its clang say they are, once its clang compiled for this machine, kept in `memo`
/// as long as the file is the same: a build would otherwise start zig three times before
/// compiling anything.
pub(crate) fn ask_zig(zig: &Path, memo: Option<&dyn CodeCache>, limit: Duration) -> ZigAnswer {
    let key = real_file(zig)
        .and_then(|file| file_key(&file, &[]))
        .map(|k| [b"velt zig clang 2-".as_slice(), &k].concat());
    let key = key.as_ref().zip(memo);
    if let Some(kept) = key.and_then(|(k, m)| m.get(k)) {
        let kept = String::from_utf8_lossy(&kept);
        if let Some((version, clang)) = kept.split_once('\n') {
            return ZigAnswer::Answered {
                version: version.into(),
                clang: clang.into(),
            };
        }
    }
    let ask = |args: &[&str]| -> Result<String, String> {
        let mut cmd = Command::new(zig);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let what = format!("`{} {}`", zig.display(), args.join(" "));
        match run_limited(cmd, limit) {
            Ran::Exited(status, out, _) if status.success() => {
                Ok(String::from_utf8_lossy(&out).into_owned())
            }
            Ran::Exited(status, _, err) => Err(format!(
                "{what} failed ({status}): {}",
                String::from_utf8_lossy(&err).trim()
            )),
            Ran::NotStarted(e) => Err(format!("cannot run {what}: {e}")),
            Ran::TimedOut => Err(format!("{what} took longer than {} s", limit.as_secs())),
        }
    };
    let answer = ask(&["version"]).and_then(|v| Ok((v, ask(&["clang", "--version"])?)));
    // Compiling for this machine, as the system candidates are asked: a damaged install can
    // answer `--version` and fail every compile, and then a system clang is better than an error.
    let answer = answer.and_then(|answered| {
        let mut cmd = Command::new(zig);
        cmd.arg("clang");
        let target = format!("--target={}", velt_codegen_cl::host_triple());
        let args = [
            "-c",
            "-x",
            "ir",
            "-Wno-override-module",
            &target,
            "-",
            "-o",
            "-",
        ];
        match try_compile_with(cmd, &args, limit) {
            Ok(()) => Ok(answered),
            Err(f) => Err(format!(
                "`{} clang` can't compile for this machine: {}",
                zig.display(),
                f.into_text()
            )),
        }
    });
    match answer {
        Ok((version, clang)) => {
            let version = version.trim().to_string();
            let clang = clang.lines().next().unwrap_or("").to_string();
            if let Some((k, m)) = key {
                m.put(k, format!("{version}\n{clang}").as_bytes());
            }
            ZigAnswer::Answered { version, clang }
        }
        Err(e) => ZigAnswer::Failed(e),
    }
}

#[cfg(test)]
#[path = "clang_zig_tests.rs"]
mod tests;
