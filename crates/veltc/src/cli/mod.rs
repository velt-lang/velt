//! Hand-rolled argument parsing for the compiler's commands (see docs/internals/contracts/cli.md).
//! `velt` (packages/velt-cli) has read the command line before it starts the compiler with it: it
//! shows help, checks options against each command's and suggests the one that was meant. Here the
//! same arguments become a [`Command`], with short errors for what `velt` would have refused.
//!
//! [`build`] parses `build` and `run`, [`check`] `check`, [`dev`] `dev`, [`test`] `test`, [`fmt`]
//! the formatter, [`tools`] `doc`, [`internal`] the questions `velt` asks the compiler.

mod build;
mod check;
mod dev;
mod fmt;
mod internal;
pub mod suggest;
mod test;
mod tools;

use std::ffi::OsString;
use std::path::PathBuf;

use crate::backend::Backend;
pub use check::{CheckArgs, FixMode};
pub use internal::Question;

/// `velt doc` arguments.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocArgs {
    /// Files or directories to document; empty → the current package's `src/`.
    pub paths: Vec<PathBuf>,
    /// `--std`: document the standard library.
    pub std: bool,
    /// `-o`: output directory (default `target/doc`, in the package root for packages); with
    /// `--format json` also a `.json` file, or `-` for stdout.
    pub output: Option<PathBuf>,
    /// `--format`: HTML pages, one JSON document, or the `velt` type package.
    pub format: DocFormat,
}

/// What `velt doc` writes (`--format`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DocFormat {
    /// HTML pages (`html`, the default).
    #[default]
    Html,
    /// One JSON document, `api.json` (`json`).
    Json,
    /// The standard library's TypeScript declarations as the `velt` type package (`types`).
    Types,
}

/// What `--emit` asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Emit {
    /// Print VIR and stop.
    Vir,
    /// Print LLVM IR and stop.
    Llvm,
    /// Object file only.
    Obj,
    /// Shared library, which a host starts and calls.
    Lib,
    /// The same as an archive, which the host links into itself.
    StaticLib,
    /// Linked executable.
    #[default]
    Exe,
}

impl Emit {
    /// A library, of either kind: a host starts the program.
    pub fn library(self) -> bool {
        matches!(self, Emit::Lib | Emit::StaticLib)
    }
}

/// Arguments shared by `build` and `run`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuildArgs {
    /// Root file; `None` → the package around the current directory.
    pub input: Option<PathBuf>,
    /// The root file belongs to a package that the one around the current directory depends on, and is
    /// built as that one's program ([`internal::Question::Tool`]).
    pub tool: bool,
    /// `-o`.
    pub output: Option<PathBuf>,
    /// `--release`.
    pub release: bool,
    /// `-g`: debug info even with `--release`.
    pub debug_info: bool,
    /// `--target`.
    pub target: Option<String>,
    /// `velt build --host <package>`: the host package to build for (`vpm::host`), whose target
    /// the build takes (`commands::host::resolve`).
    pub host: Option<String>,
    /// `--cpu`.
    pub cpu: Option<String>,
    /// `--threads`: a browser build for several threads (`commands::wasm::thread_target`).
    pub threads: bool,
    /// `--emit`.
    pub emit: Emit,
    /// `--backend`; `None` → chosen by [`Backend::resolve`].
    pub backend: Option<Backend>,
    /// `-v` (also set by `--timings`).
    pub verbose: bool,
    /// `--timings`: `-v` plus each stage's breakdown (optimizer passes, codegen steps).
    pub timings: bool,
    /// `--locked`.
    pub locked: bool,
    /// `--report numbers`: list the `number` variables in loops that stay doubles.
    pub report_numbers: bool,
    /// `velt build --json`: the result (output path, debug info, diagnostics) as one JSON
    /// document on stdout instead of text on stderr.
    pub json: bool,
    /// `--no-generators`: run no source generator; code that needs one is an error.
    pub no_generators: bool,
    /// `velt build --js`: write the file and what it imports as JavaScript modules for a page
    /// (`commands::js`).
    pub js: bool,
}

/// How `velt dev` runs each version of the program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DevMode {
    /// Supervisor starting `velt dev --host` children (default).
    Jit,
    /// Supervisor starting linked executables (`--exe`).
    Exe,
    /// `--host` (internal): compile, JIT and run the program in this process.
    Host,
}

/// `velt dev` arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DevArgs {
    /// Build inputs, as for `velt run`.
    pub build: BuildArgs,
    /// Program arguments (after `--`).
    pub args: Vec<OsString>,
    /// `--exe` / `--host`.
    pub mode: DevMode,
    /// `--control`: builds when a line of its input says so, and says what happened in lines of its
    /// output.
    pub control: bool,
    /// `--js <file>`: the first file of a page whose script is kept as it is now (`dev/script.rs`).
    pub js: Option<PathBuf>,
}

/// A parsed command line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    /// `velt build`.
    Build(BuildArgs),
    /// `velt run`: `build` is always `Emit::Exe`; `args` are forwarded to the program.
    Run {
        build: BuildArgs,
        args: Vec<OsString>,
    },
    /// `velt check`: parse + sema only, diagnostics without building.
    Check(CheckArgs),
    /// `velt dev`: rebuild and restart on changes.
    Dev(DevArgs),
    /// `velt test [path]`.
    Test {
        path: Option<PathBuf>,
        release: bool,
        locked: bool,
        /// `--watch`: rerun on every change.
        watch: bool,
        /// `--filter <text>`: only the tests whose name contains it.
        filter: Option<String>,
        /// `--exact`: only the test whose name is the filter.
        exact: bool,
        /// `--pass-with-no-tests`: `--filter` may match nothing.
        pass_with_no_tests: bool,
        /// `--no-run`: build the test harnesses (for a debugger) without running them.
        no_run: bool,
        /// `--json` (with `--no-run`): report the harnesses as JSON.
        json: bool,
        /// `--cpu`.
        cpu: Option<String>,
        /// `--jobs <n>`: how many test files run at once.
        jobs: Option<usize>,
        /// `--no-cache`: run every test; keep and use no results.
        no_cache: bool,
        /// `--no-fallback`: fail when the test files don't compile as one program.
        no_fallback: bool,
        /// `-v`: say all that keeps a file's result from being kept.
        verbose: bool,
    },
    /// `velt fmt [paths...] [--check]`: no paths → the current package's `src/` (or the cwd).
    Fmt { paths: Vec<PathBuf>, check: bool },
    /// `velt lsp`: language server on stdin/stdout.
    Lsp,
    /// `velt doc`: HTML API documentation.
    Doc(DocArgs),
    /// `velt cache warm [--all] [--background]`: compile std into the build cache.
    /// `--all`: also what only CI and measurements need.
    CacheWarm { background: bool, all: bool },
    /// `velt cache hooks --out <dir> [--target <triple>]`: write the prebuilt hook modules'
    /// objects into `<dir>/<target>`, as a toolchain carries them in `lib/hooks` (for packaging
    /// a release).
    CacheHooks {
        out: PathBuf,
        target: Option<String>,
    },
    /// `velt cache generator-host --out <dir>`: write the host of std's generators and its
    /// manifest into `<dir>/<target>`, as a toolchain carries it in `lib/generate-host` (for
    /// packaging a release).
    CacheGeneratorHost { out: PathBuf },
    /// `velt cache std-snapshot --out <dir>`: write the snapshot of every std file to
    /// `<dir>/std.snapshot`, as a toolchain carries it in `lib/std-snapshot` (for packaging a
    /// release).
    CacheStdSnapshot { out: PathBuf },
    /// `velt cache std-unit --out <dir>`: write std checked as a unit of its own into `<dir>`, as a
    /// toolchain carries it in `lib/std-unit` (for packaging a release).
    CacheStdUnit { out: PathBuf },
    /// `velt cache std-functions --out <dir>`: write std's functions, compiled, into
    /// `<dir>/<target>.bin`, as a toolchain carries them in `lib/std-functions` (for packaging a release).
    CacheStdFunctions { out: PathBuf },
    /// `velt cache make-std-unit --mark <file>` (internal, not in the help): make std's unit in the
    /// directory of the mark, started detached by a build that found none
    /// (`driver::units_background`).
    MakeStdUnit { mark: PathBuf },
    /// `velt cache make-packages-unit --mark <file> --program <file>` (internal): the same for the unit
    /// of std with the packages of a program.
    MakePackagesUnit { mark: PathBuf, program: PathBuf },
    /// `velt cache warm-packages [--background] [--dir <dir>]` (internal): compile what programs use of the
    /// packages the one at `dir` (here) depends on into the build cache (`commands::warm_packages`).
    WarmPackages {
        background: bool,
        dir: Option<PathBuf>,
    },
    /// `velt cache warm-package …` (internal): one of those packages, for one CPU.
    WarmPackage(crate::commands::warm_packages::PackageArgs),
    /// `velt cache hook-library --target <t> --key <hex> [--say <name>] <input>...` (internal, not in
    /// the help): link `velt dev`'s library of prebuilt hook objects and store it in the build
    /// cache, started detached by the host that found none (veltc `std_cache/prebuilt_jit.rs`);
    /// `--say`: say how the link of the library called `name` ended on the standard error (the host's `-v`). An input that is
    /// a `velt_tls_*` symbol names a thread-local value the library defines, one that is a symbol, `=` and
    /// bytes a word of state it does; the others are objects.
    CacheHookLibrary {
        target: String,
        key: String,
        say: Option<String>,
        objects: Vec<PathBuf>,
        thread_locals: Vec<String>,
        words: Vec<String>,
    },
    /// `velt native build [--target <triple>]`: build the package's native library bundle.
    NativeBuild { target: Option<String> },
    /// `velt native headers`: check the package's C declarations against their headers on every
    /// target and record the result in `c-headers.json`; `--std` (`std`): the standard library's
    /// own, recording nothing.
    NativeHeaders { std: bool },
    /// `velt manifest [--json]`: check the package's manifest, or (`json`) print it as JSON for
    /// other tools.
    Manifest { json: bool },
    /// `velt --version`.
    Version,
    /// `velt clean --cache`: remove the machine's build cache.
    CleanCache,
    /// What `velt` asks the compiler (not in the help).
    Ask(Question),
}

/// Parse `args` (without the program name).
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, String> {
    let mut it = args.into_iter();
    let Some(sub) = it.next() else {
        return Err("missing command: this is Velt's compiler, which `velt` runs".into());
    };
    let name = sub.to_string_lossy();
    parse_command(&name, it.collect()).map_err(|e| {
        if HAVE_HELP.contains(&&*name) {
            format!("{e}\n\nFor more information, try `velt {name} --help`.")
        } else {
            e
        }
    })
}

/// The commands `velt` passes on that have a `--help` of their own (packages/velt-cli has the texts).
const HAVE_HELP: [&str; 11] = [
    "build", "run", "check", "dev", "test", "fmt", "lsp", "doc", "manifest", "native", "cache",
];

fn parse_command(sub: &str, rest: Vec<OsString>) -> Result<Command, String> {
    match sub {
        "build" => build::parse_build(rest, "build").map(|(b, _)| Command::Build(b)),
        "run" => build::parse_build(rest, "run").map(|(build, args)| Command::Run { build, args }),
        "check" => check::parse_check(rest),
        "dev" => dev::parse_dev(rest),
        "test" => test::parse_test(rest),
        "fmt" => fmt::parse_fmt(rest),
        "lsp" => parse_lsp(rest),
        "doc" => tools::parse_doc(rest),
        "manifest" => parse_manifest(rest),
        "native" => parse_native(rest),
        "cache" => parse_cache(rest),
        "clean" => match strings(rest)?.as_slice() {
            [cache] if cache == "--cache" => Ok(Command::CleanCache),
            _ => Err("the compiler only removes its cache: `velt clean --cache`".into()),
        },
        "--version" | "-V" | "version" => Ok(Command::Version),
        _ => match internal::parse(sub, strings(rest)?)? {
            Some(question) => Ok(Command::Ask(question)),
            None => Err(format!(
                "`{sub}` is no command of the compiler; run it with `velt`"
            )),
        },
    }
}

/// Error for an unknown option `flag` of `velt <cmd>`.
pub(crate) fn unknown_option(cmd: &str, flag: &str) -> String {
    format!("unknown option `{flag}` for `velt {cmd}`")
}

/// `velt cache warm [--all] [--background]`.
fn parse_cache(rest: Vec<OsString>) -> Result<Command, String> {
    let args = strings(rest)?;
    match args.split_first() {
        Some((action, rest)) if action == "warm" => {
            let (mut background, mut all) = (false, false);
            for arg in rest {
                match arg.as_str() {
                    "--background" => background = true,
                    "--all" => all = true,
                    flag if flag.starts_with('-') => {
                        return Err(unknown_option("cache warm", flag))
                    }
                    other => {
                        return Err(format!(
                            "unexpected argument `{other}` for `velt cache warm`"
                        ))
                    }
                }
            }
            Ok(Command::CacheWarm { background, all })
        }
        Some((action, rest)) if action == "hooks" => {
            let (mut out, mut target) = (None, None);
            let mut rest = rest.iter();
            while let Some(arg) = rest.next() {
                let value = |name: &str, v: Option<&String>| {
                    v.cloned()
                        .ok_or_else(|| format!("`{name}` needs a value (`velt cache hooks`)"))
                };
                match arg.as_str() {
                    "--out" => out = Some(PathBuf::from(value("--out", rest.next())?)),
                    "--target" => target = Some(value("--target", rest.next())?),
                    flag if flag.starts_with('-') => {
                        return Err(unknown_option("cache hooks", flag))
                    }
                    other => {
                        return Err(format!(
                            "unexpected argument `{other}` for `velt cache hooks`"
                        ))
                    }
                }
            }
            let out = out.ok_or("`velt cache hooks` needs `--out <dir>`")?;
            Ok(Command::CacheHooks { out, target })
        }
        Some((action, rest)) if action == "generator-host" => match rest {
            [o, out] if o == "--out" => Ok(Command::CacheGeneratorHost {
                out: PathBuf::from(out),
            }),
            _ => Err("usage: `velt cache generator-host --out <dir>`".into()),
        },
        Some((action, rest)) if action == "std-snapshot" => match rest {
            [o, out] if o == "--out" => Ok(Command::CacheStdSnapshot {
                out: PathBuf::from(out),
            }),
            _ => Err("usage: `velt cache std-snapshot --out <dir>`".into()),
        },
        Some((action, rest)) if action == "std-unit" => match rest {
            [o, out] if o == "--out" => Ok(Command::CacheStdUnit {
                out: PathBuf::from(out),
            }),
            _ => Err("usage: `velt cache std-unit --out <dir>`".into()),
        },
        Some((action, rest)) if action == "std-functions" => match rest {
            [o, out] if o == "--out" => Ok(Command::CacheStdFunctions {
                out: PathBuf::from(out),
            }),
            _ => Err("usage: `velt cache std-functions --out <dir>`".into()),
        },
        // Internal: started by a build with arguments it made (`MakeStdUnit`).
        Some((action, rest)) if action == "make-std-unit" => match rest {
            [m, mark] if m == "--mark" => Ok(Command::MakeStdUnit {
                mark: PathBuf::from(mark),
            }),
            _ => Err("usage: `velt cache make-std-unit --mark <file>`".into()),
        },
        Some((action, rest)) if action == "make-packages-unit" => match rest {
            [m, mark, p, program] if m == "--mark" && p == "--program" => {
                Ok(Command::MakePackagesUnit {
                    mark: PathBuf::from(mark),
                    program: PathBuf::from(program),
                })
            }
            _ => {
                Err("usage: `velt cache make-packages-unit --mark <file> --program <file>`".into())
            }
        },
        Some((action, rest)) if action == "warm-packages" => {
            crate::commands::warm_packages::parse_all(rest)
        }
        Some((action, rest)) if action == "warm-package" => {
            crate::commands::warm_packages::parse_one(rest).map(Command::WarmPackage)
        }
        // Internal: started by `velt dev`'s host with arguments it made (`CacheHookLibrary`).
        Some((action, rest)) if action == "hook-library" => match rest {
            [t, target, k, key, rest @ ..] if t == "--target" && k == "--key" => {
                let (say, inputs) = match rest {
                    [say, name, rest @ ..] if say == crate::driver::PREBUILT_SAY => {
                        (Some(name.clone()), rest)
                    }
                    rest => (None, rest),
                };
                let tls = |a: &&String| velt_vir::tls::TlsCall::of_symbol(a).is_some();
                let word = |a: &&String| a.starts_with("velt_") && a.contains('=');
                Ok(Command::CacheHookLibrary {
                    target: target.clone(),
                    key: key.clone(),
                    say,
                    objects: inputs
                        .iter()
                        .filter(|a| !tls(a) && !word(a))
                        .map(PathBuf::from)
                        .collect(),
                    thread_locals: inputs.iter().filter(tls).cloned().collect(),
                    words: inputs.iter().filter(word).cloned().collect(),
                })
            }
            _ => Err(
                "usage: velt cache hook-library --target <t> --key <hex> [--say <name>] <object>..."
                    .into(),
            ),
        },
        Some((other, _)) => Err(format!(
            "unknown action `{other}`: `velt cache warm` (`velt clean --cache` removes the cache)"
        )),
        None => Err("missing action: `velt cache warm`".into()),
    }
}

/// `velt lsp [--stdio]` (editors' LSP clients pass `--stdio`; stdio is the only transport).
fn parse_lsp(args: Vec<OsString>) -> Result<Command, String> {
    match strings(args)?.iter().find(|a| *a != "--stdio") {
        Some(other) => Err(format!("unexpected argument `{other}` for `velt lsp`")),
        None => Ok(Command::Lsp),
    }
}

/// `velt manifest [--json]`.
fn parse_manifest(args: Vec<OsString>) -> Result<Command, String> {
    let args = strings(args)?;
    let mut json = false;
    for arg in &args {
        match arg.as_str() {
            "--json" if !json => json = true,
            a if a.starts_with('-') && a != "--json" => return Err(unknown_option("manifest", a)),
            a => return Err(format!("unexpected argument `{a}` for `velt manifest`")),
        }
    }
    Ok(Command::Manifest { json })
}

/// `velt native build [--target <triple>]` and `velt native headers [--std]`.
fn parse_native(args: Vec<OsString>) -> Result<Command, String> {
    const USAGE: &str =
        "usage: velt native build [--target <triple>] | velt native headers [--std]";
    let args = strings(args)?;
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["build"] => Ok(Command::NativeBuild { target: None }),
        ["build", "--target", triple] => Ok(Command::NativeBuild {
            target: Some(triple.to_string()),
        }),
        ["build", target] if target.starts_with("--target=") => Ok(Command::NativeBuild {
            target: Some(target["--target=".len()..].to_string()),
        }),
        ["headers"] => Ok(Command::NativeHeaders { std: false }),
        ["headers", "--std"] => Ok(Command::NativeHeaders { std: true }),
        _ => Err(USAGE.into()),
    }
}

/// Split into strings; non-UTF-8 arguments are rejected for these commands.
fn strings(args: Vec<OsString>) -> Result<Vec<String>, String> {
    args.into_iter()
        .map(|a| {
            a.into_string()
                .map_err(|a| format!("argument `{}` is not valid UTF-8", a.to_string_lossy()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn p(args: &[&str]) -> Result<Command, String> {
        parse(args.iter().map(OsString::from))
    }

    #[test]
    fn manifest_args() {
        assert_eq!(
            p(&["manifest", "--json"]).unwrap(),
            Command::Manifest { json: true }
        );
        assert_eq!(p(&["manifest"]).unwrap(), Command::Manifest { json: false });
        let err = p(&["manifest", "foo", "--json"]).unwrap_err();
        assert!(err.contains("unexpected argument `foo`"), "{err}");
        let err = p(&["manifest", "--jsn"]).unwrap_err();
        assert!(
            err.contains("unknown option `--jsn` for `velt manifest`"),
            "{err}"
        );
        assert!(p(&["manifest", "--json", "--json"]).is_err());
    }

    #[test]
    fn misc_commands() {
        assert_eq!(p(&["--version"]).unwrap(), Command::Version);
        assert!(p(&[]).unwrap_err().contains("missing command"));
        assert_eq!(p(&["clean", "--cache"]).unwrap(), Command::CleanCache);
        assert!(p(&["clean"]).is_err(), "`velt` removes `target/` itself");
        assert_eq!(
            p(&["cache", "warm"]).unwrap(),
            Command::CacheWarm {
                background: false,
                all: false
            }
        );
        assert_eq!(
            p(&["cache", "warm", "--background"]).unwrap(),
            Command::CacheWarm {
                background: true,
                all: false
            }
        );
        assert_eq!(
            p(&["cache", "warm", "--all"]).unwrap(),
            Command::CacheWarm {
                background: false,
                all: true
            }
        );
        assert_eq!(
            p(&["cache"]).unwrap_err(),
            "missing action: `velt cache warm`\n\nFor more information, try `velt cache --help`."
        );
        // Not for what only `velt` asks, or a command that isn't the compiler's.
        assert!(!p(&["new"]).unwrap_err().contains("For more information"));
        assert!(p(&["cache", "cool"])
            .unwrap_err()
            .contains("unknown action"));
        assert!(p(&["cache", "warm", "x"]).is_err());
        assert_eq!(
            p(&["cache", "hooks", "--out", "lib/hooks/t", "--target", "t"]).unwrap(),
            Command::CacheHooks {
                out: PathBuf::from("lib/hooks/t"),
                target: Some("t".into())
            }
        );
        assert_eq!(
            p(&["cache", "hooks", "--out", "d"]).unwrap(),
            Command::CacheHooks {
                out: PathBuf::from("d"),
                target: None
            }
        );
        assert_eq!(
            p(&["cache", "generator-host", "--out", "d"]).unwrap(),
            Command::CacheGeneratorHost {
                out: PathBuf::from("d")
            }
        );
        assert_eq!(
            p(&["cache", "std-snapshot", "--out", "d"]).unwrap(),
            Command::CacheStdSnapshot {
                out: PathBuf::from("d")
            }
        );
        assert_eq!(
            p(&["cache", "std-unit", "--out", "d"]).unwrap(),
            Command::CacheStdUnit {
                out: PathBuf::from("d")
            }
        );
        for bad in [
            &["cache", "std-unit"][..],
            &["cache", "std-unit", "--out", "d", "x"],
            &["cache", "std-snapshot"],
            &["cache", "std-snapshot", "--out", "d", "x"],
            &["cache", "make-std-unit", "--mark"],
            &["cache", "generator-host"],
            &["cache", "generator-host", "--out"],
            &["cache", "generator-host", "--out", "d", "x"],
            &["cache", "generator-host", "d"],
            &["cache", "hooks"],
            &["cache", "hooks", "--out"],
            &["cache", "hooks", "--out", "d", "--target"],
            &["cache", "hooks", "--out", "d", "x"],
            &["cache", "hooks", "--out", "d", "--cpu", "native"],
            &["cache", "hook-library", "--key", "k", "--target", "t"],
            &["cache", "hook-library", "--target", "t"],
        ] {
            assert!(p(bad).is_err(), "{bad:?}");
        }
        assert_eq!(
            p(&[
                "cache",
                "hook-library",
                "--target",
                "t",
                "--key",
                "k",
                "a.o",
                "b.o"
            ])
            .unwrap(),
            Command::CacheHookLibrary {
                target: "t".into(),
                key: "k".into(),
                say: None,
                objects: vec![PathBuf::from("a.o"), PathBuf::from("b.o")],
                thread_locals: vec![],
                words: vec![],
            }
        );
        assert_eq!(
            p(&[
                "cache",
                "hook-library",
                "--target",
                "t",
                "--key",
                "k",
                "--say",
                "the library",
                "a.o",
                "velt_tls_get_7_64_0"
            ])
            .unwrap(),
            Command::CacheHookLibrary {
                target: "t".into(),
                key: "k".into(),
                say: Some("the library".into()),
                objects: vec![PathBuf::from("a.o")],
                thread_locals: vec!["velt_tls_get_7_64_0".into()],
                words: vec![],
            }
        );
        assert!(p(&["frobnicate"])
            .unwrap_err()
            .contains("no command of the compiler"));
    }

    #[test]
    fn native_args() {
        let triple = "aarch64-apple-darwin";
        let build = |target: Option<&str>| Command::NativeBuild {
            target: target.map(str::to_string),
        };
        assert_eq!(p(&["native", "build"]).unwrap(), build(None));
        assert_eq!(
            p(&["native", "build", "--target", triple]).unwrap(),
            build(Some(triple))
        );
        assert_eq!(
            p(&["native", "build", "--target=aarch64-apple-darwin"]).unwrap(),
            build(Some(triple))
        );
        assert_eq!(
            p(&["native", "headers"]).unwrap(),
            Command::NativeHeaders { std: false }
        );
        assert_eq!(
            p(&["native", "headers", "--std"]).unwrap(),
            Command::NativeHeaders { std: true }
        );
        for bad in [
            &["native"][..],
            &["native", "test"],
            &["native", "build", "x"],
        ] {
            assert!(p(bad).unwrap_err().contains("usage: velt native build"));
        }
    }

    #[test]
    fn lsp_args() {
        assert_eq!(p(&["lsp"]).unwrap(), Command::Lsp);
        assert_eq!(p(&["lsp", "--stdio"]).unwrap(), Command::Lsp);
        assert!(p(&["lsp", "--tcp"])
            .unwrap_err()
            .contains("unexpected argument"));
    }
}
