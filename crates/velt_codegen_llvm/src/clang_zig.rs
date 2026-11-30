//! The clang that compiles native IR: the pinned zig's by default, so every machine optimizes a
//! program with one LLVM (#4195).
//!
//! zig ships its clang inside the `zig` executable: `zig clang <clang's arguments>` is that clang
//! with nothing of zig's in between (unlike `zig cc`), so it takes the same flags, stdin and stdout
//! as a system clang. The command registers how to get zig ([`crate::set_zig`]); this crate
//! downloads nothing.
//!
//! `$VELT_CLANG` is final: zig isn't tried. When zig can't be had (offline on the first build, a
//! failed download, a `$VELT_ZIG` that isn't the pinned zig) or its clang doesn't answer, the
//! system clang search (`clang_search`) is used, with a one-line warning naming the clang it
//! chose. Without a registered zig (the crate used as a library, its unit tests) the search is
//! used and nothing is said.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::Duration;

use crate::clang_probe::{
    file_key, judge, memo, probe_limit, real_file, run_limited, ClangVersion, Probe, Ran,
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

/// Which clang compiles native IR.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Pick {
    Zig(ZigClang),
    /// The system clang search's: `$VELT_CLANG`, no zig registered, or `why` zig's can't be used.
    Search {
        why: Option<String>,
    },
}

/// What the zig in use answered: its version and its clang's `--version`.
#[derive(Debug)]
pub(crate) enum ZigAnswer {
    Answered { version: String, clang: String },
    Failed(String),
}

/// The pick of this process, made once. A fallback is said once, on stderr, here.
pub(crate) fn pick() -> &'static Pick {
    static PICK: OnceLock<Pick> = OnceLock::new();
    PICK.get_or_init(|| {
        let explicit = std::env::var_os("VELT_CLANG").is_some_and(|p| !p.is_empty());
        let source = crate::llc::zig_source();
        let pick = pick_with(explicit, source, &|zig| ask_zig(zig, memo(), probe_limit()));
        if let Pick::Search { why: Some(why) } = &pick {
            let using = crate::clang_search::describe_search_choice()
                .unwrap_or_else(|| "no system clang either".into());
            eprintln!("warning: {why}; compiling with {using}");
        }
        pick
    })
}

/// [`pick`], with `explicit` saying `$VELT_CLANG` is set, `source` the registered zig, and `ask`
/// asking a zig what it is.
pub(crate) fn pick_with(
    explicit: bool,
    source: Option<ZigSource>,
    ask: &dyn Fn(&Path) -> ZigAnswer,
) -> Pick {
    let source = match source {
        Some(source) if !explicit => source,
        _ => return Pick::Search { why: None },
    };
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

/// What `zig` and its clang say they are, kept in `memo` as long as the file is the same: a build
/// would otherwise start zig twice before compiling anything.
pub(crate) fn ask_zig(zig: &Path, memo: Option<&dyn CodeCache>, limit: Duration) -> ZigAnswer {
    let key = real_file(zig)
        .and_then(|file| file_key(&file, &[]))
        .map(|k| [b"velt zig clang 1-".as_slice(), &k].concat());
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
