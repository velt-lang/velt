//! Hand-rolled argument parsing for the `velt` CLI (see docs/internals/contracts/cli.md). No
//! clap: keeps the binary small and startup fast. [`build`] parses `build`/`run`, [`check`] `check`, [`package`]
//! the vpm and test subcommands plus `new`/`init`, [`fmt`] the formatter, [`tools`] the servers
//! and `doc`; `lsp` takes no arguments besides the conventional `--stdio`, `doctor` and `clean`
//! none.
//! [`help`] holds every command's help text (also the source of [`completions`] and of the flag
//! lists behind [`suggest`]'s "did you mean").

mod build;
mod check;
pub mod completions;
mod dev;
mod fmt;
pub mod help;
mod package;
pub mod registry;
pub mod suggest;
pub mod target;
mod tools;

use std::ffi::OsString;
use std::path::PathBuf;

use crate::backend::Backend;
use crate::playground::PlaygroundArgs;
use crate::templates::{Editor, Template};
pub(crate) use build::run_options;
pub use check::{CheckArgs, FixMode};
use completions::Shell;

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

/// `velt registry serve` arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegistryArgs {
    /// Registry directory (`None`: `$VELT_REGISTRY` when it is a directory, else
    /// `$VELT_HOME/registry`; never the public registry).
    pub dir: Option<PathBuf>,
    /// Address to listen on.
    pub addr: String,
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
    /// Linked executable.
    #[default]
    Exe,
}

/// Arguments shared by `build` and `run`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuildArgs {
    /// Root file; `None` → the package around the current directory.
    pub input: Option<PathBuf>,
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
    },
    /// `velt fmt [paths...] [--check]`: no paths → the current package's `src/` (or the cwd).
    Fmt { paths: Vec<PathBuf>, check: bool },
    /// `velt lsp`: language server on stdin/stdout.
    Lsp,
    /// `velt playground`: the browser playground server.
    Playground(PlaygroundArgs),
    /// `velt doc`: HTML API documentation.
    Doc(DocArgs),
    /// `velt registry serve`: the package registry server.
    RegistryServe(RegistryArgs),
    /// `velt doctor`: diagnose the installation.
    Doctor,
    /// `velt new <name> [--template <t>]` (`--lib` = `--template lib`).
    New { name: String, template: Template },
    /// `velt init [--template <t>] [--name <n>] [--force]`: a package in the current directory.
    Init {
        /// Package name; `None` → the directory's name.
        name: Option<String>,
        template: Template,
        /// Overwrite existing files.
        force: bool,
    },
    /// `velt init --editor <e> [--dir <d>]`: only the editor's files, in `dir`, else at the root
    /// of the current package (or in the current directory).
    InitEditor {
        editor: Editor,
        dir: Option<PathBuf>,
    },
    /// `velt clean`: remove the package's `target/`; `--cache`: the machine's build cache instead.
    Clean { cache: bool },
    /// `velt cache warm [--background]`: compile std into the build cache.
    CacheWarm { background: bool },
    /// `velt cache hooks --out <dir> [--target <triple>]`: write the prebuilt hook modules'
    /// objects into `<dir>/<target>`, as a toolchain carries them in `lib/hooks` (for packaging
    /// a release).
    CacheHooks {
        out: PathBuf,
        target: Option<String>,
    },
    /// `velt cache generator-host --out <dir>`: write the host of std's JSON generators and its
    /// manifest into `<dir>/<target>`, as a toolchain carries it in `lib/generate-host` (for
    /// packaging a release).
    CacheGeneratorHost { out: PathBuf },
    /// `velt cache std-snapshot --out <dir>`: write the snapshot of every std file to
    /// `<dir>/std.snapshot`, as a toolchain carries it in `lib/std-snapshot` (for packaging a
    /// release).
    CacheStdSnapshot { out: PathBuf },
    /// `velt cache hook-library --target <t> --key <hex> [--say] <input>...` (internal, not in
    /// the help): link `velt dev`'s library of prebuilt hook objects and store it in the build
    /// cache, started detached by the host that found none (veltc `std_cache/prebuilt_jit.rs`);
    /// `--say`: say how the link ended on the standard error (the host's `-v`). An input that is
    /// a `velt_tls_*` symbol names a thread-local value the library defines; the others are
    /// objects.
    CacheHookLibrary {
        target: String,
        key: String,
        say: bool,
        objects: Vec<PathBuf>,
        thread_locals: Vec<String>,
    },
    /// `velt completions <shell>`.
    Completions(Shell),
    /// `velt add <name>[@<req>] [--path <dir>]`.
    Add {
        name: String,
        version: Option<String>,
        path: Option<String>,
    },
    /// `velt add <url> [--path <dir>]`: a release archive, its hash written by `velt add`.
    AddUrl { url: String, path: Option<String> },
    /// `velt install [--locked]`.
    Install { locked: bool },
    /// `velt update`: re-resolve ignoring the lockfile.
    Update,
    /// `velt publish [--native-artifacts <dir>] [--native-only]`.
    Publish {
        /// Where prebuilt native bundles are collected from (`<dir>/<triple>/`).
        native_artifacts: Option<PathBuf>,
        /// Add native libraries for new targets to the already published version.
        native_only: bool,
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
    /// `velt yank <pkg>@<version> [--undo]`.
    Yank {
        name: String,
        version: String,
        undo: bool,
    },
    /// `velt owner list|add|remove <pkg> [<user>]`.
    Owner {
        action: registry::OwnerAction,
        package: String,
    },
    /// `velt search <text>`.
    Search { query: String, json: bool },
    /// `velt login [<registry-url>] [--device | --token-stdin]`: sign in (through the browser, or
    /// with a token read from stdin) and store the token for that registry (`None`: the current
    /// package's, as `velt publish` picks it).
    Login {
        url: Option<String>,
        how: registry::LoginHow,
    },
    /// `velt logout [<registry-url>]`: forget the stored token of that registry.
    Logout { url: Option<String> },
    /// `velt registry owner add|remove <pkg> <user> [--dir <d>]`: an administrator's change.
    RegistryOwner {
        add: bool,
        package: String,
        user: String,
        /// Registry directory (`None`: as for [`RegistryArgs::dir`]).
        dir: Option<PathBuf>,
    },
    /// `velt registry user add|remove|token <name> [--dir <d>] [--open]`.
    RegistryUser {
        action: registry::UserAction,
        name: String,
        /// Registry directory (`None`: as for [`RegistryArgs::dir`]).
        dir: Option<PathBuf>,
    },
    /// `velt target list|add|remove`: target packs for cross-compiling.
    Target(target::TargetAction),
    /// `velt toolchain …`: the launcher's command (#948); a toolchain started directly only
    /// says so.
    Toolchain,
    /// `velt --version`.
    Version,
    /// `velt --help` or no arguments (`None`), `velt help <cmd>` / `velt <cmd> --help` (`Some`).
    Help(Option<String>),
}

/// Parse `args` (without the program name). Errors about a command end with a pointer to its
/// `--help`.
pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, String> {
    let mut it = args.into_iter();
    let Some(sub) = it.next() else {
        return Ok(Command::Help(None));
    };
    let rest: Vec<OsString> = it.collect();
    let name = sub.to_string_lossy().into_owned();
    // `velt run file.velt --help` passes `--help` to the program.
    let own = if name == "run" {
        build::run_options(&rest)
    } else {
        &rest[..]
    };
    if help::find(&name).is_some() && wants_help(own) {
        return Ok(Command::Help(Some(name)));
    }
    parse_command(&name, rest).map_err(|e| match help::find(&name) {
        Some(_) => format!("{e}\n\nFor more information, try `velt {name} --help`."),
        None => e,
    })
}

/// `-h`/`--help` among the arguments before `--` (after it they belong to the program).
fn wants_help(rest: &[OsString]) -> bool {
    rest.iter()
        .take_while(|a| *a != "--")
        .any(|a| a == "-h" || a == "--help")
}

fn parse_command(sub: &str, rest: Vec<OsString>) -> Result<Command, String> {
    match sub {
        "build" => build::parse_build(rest, "build").map(|(b, _)| Command::Build(b)),
        "run" => build::parse_build(rest, "run").map(|(build, args)| Command::Run { build, args }),
        "check" => check::parse_check(rest),
        "dev" => dev::parse_dev(rest),
        "fmt" => fmt::parse_fmt(rest),
        "lsp" => parse_lsp(rest),
        "manifest" => parse_manifest(rest),
        "playground" => tools::parse_playground(rest),
        "doc" => tools::parse_doc(rest),
        "registry" => tools::parse_registry(rest),
        "doctor" => no_arguments(sub, rest),
        "clean" => parse_clean(rest),
        "cache" => parse_cache(rest),
        "completions" => parse_completions(rest),
        "help" => parse_help(rest),
        "--version" | "-V" | "version" => Ok(Command::Version),
        "--help" | "-h" => Ok(Command::Help(None)),
        "test" | "new" | "init" | "add" | "install" | "update" | "publish" | "native" => {
            package::parse(sub, rest)
        }
        "yank" => registry::parse_yank(rest),
        "owner" => registry::parse_owner(rest),
        "search" => registry::parse_search(rest),
        "target" => target::parse_target(rest),
        "toolchain" => Ok(Command::Toolchain),
        "login" | "logout" => registry::parse_login(sub, rest),
        _ => Err(unknown_command(sub)),
    }
}

fn unknown_command(sub: &str) -> String {
    if sub.starts_with('+') {
        return format!(
            "`velt {sub} …` picks a toolchain, which the velt launcher does (<root>/bin/velt, \
             which the installer puts on PATH); this velt was started directly"
        );
    }
    let mut msg = format!("unknown command `{sub}`");
    if sub.starts_with('-') {
        msg = format!("unknown option `{sub}`");
    }
    match suggest::closest(sub, &help::command_names()) {
        Some(c) => msg.push_str(&format!("; did you mean `velt {c}`?")),
        None if vpm::sources::is_source_name(sub) => {
            msg.push_str(&format!(" (to run a file: `velt run {sub}`)"))
        }
        None => {}
    }
    msg.push_str("\n\nRun `velt --help` for the list of commands.");
    msg
}

/// Error for an unknown option `flag` of `velt <cmd>`, with the closest known flag.
pub(crate) fn unknown_option(cmd: &str, flag: &str) -> String {
    let command = cmd.split(' ').next().unwrap_or(cmd);
    let flags = help::find(command).map(|c| c.flags()).unwrap_or_default();
    let flag_name = flag.split_once('=').map_or(flag, |(f, _)| f);
    format!(
        "unknown option `{flag}` for `velt {cmd}`{}",
        suggest::hint(flag_name, &flags)
    )
}

/// Commands without arguments (`doctor`).
fn no_arguments(sub: &str, rest: Vec<OsString>) -> Result<Command, String> {
    if let Some(other) = strings(rest)?.first() {
        return Err(format!("unexpected argument `{other}` for `velt {sub}`"));
    }
    Ok(Command::Doctor)
}

/// `velt cache warm [--background]`.
fn parse_cache(rest: Vec<OsString>) -> Result<Command, String> {
    let args = strings(rest)?;
    match args.split_first() {
        Some((action, rest)) if action == "warm" => {
            let mut background = false;
            for arg in rest {
                match arg.as_str() {
                    "--background" => background = true,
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
            Ok(Command::CacheWarm { background })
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
        // Internal: started by `velt dev`'s host with arguments it made (`CacheHookLibrary`).
        Some((action, rest)) if action == "hook-library" => match rest {
            [t, target, k, key, rest @ ..] if t == "--target" && k == "--key" => {
                let say = rest
                    .first()
                    .is_some_and(|a| a == crate::driver::PREBUILT_SAY);
                let inputs = &rest[usize::from(say)..];
                let tls = |a: &&String| velt_vir::tls::TlsCall::of_symbol(a).is_some();
                Ok(Command::CacheHookLibrary {
                    target: target.clone(),
                    key: key.clone(),
                    say,
                    objects: inputs
                        .iter()
                        .filter(|a| !tls(a))
                        .map(PathBuf::from)
                        .collect(),
                    thread_locals: inputs.iter().filter(tls).cloned().collect(),
                })
            }
            _ => Err(
                "usage: velt cache hook-library --target <t> --key <hex> [--say] <object>..."
                    .into(),
            ),
        },
        Some((other, _)) => Err(format!(
            "unknown action `{other}`: `velt cache warm` (`velt clean --cache` removes the cache)"
        )),
        None => Err("missing action: `velt cache warm`".into()),
    }
}

/// `velt clean [--cache]`.
fn parse_clean(rest: Vec<OsString>) -> Result<Command, String> {
    let mut cache = false;
    for arg in strings(rest)? {
        match arg.as_str() {
            "--cache" => cache = true,
            flag if flag.starts_with('-') => return Err(unknown_option("clean", flag)),
            other => return Err(format!("unexpected argument `{other}` for `velt clean`")),
        }
    }
    Ok(Command::Clean { cache })
}

/// `velt completions <shell>`.
fn parse_completions(rest: Vec<OsString>) -> Result<Command, String> {
    match strings(rest)?.as_slice() {
        [shell] => Shell::parse(shell).map(Command::Completions),
        [] => {
            Err("missing shell (e.g. `velt completions bash`; also zsh, fish, powershell)".into())
        }
        [_, extra, ..] => Err(format!(
            "unexpected argument `{extra}` for `velt completions`"
        )),
    }
}

/// `velt help [<command>]`.
fn parse_help(rest: Vec<OsString>) -> Result<Command, String> {
    match strings(rest)?.as_slice() {
        [] => Ok(Command::Help(None)),
        [cmd] if help::find(cmd).is_some() => Ok(Command::Help(Some(cmd.clone()))),
        [cmd] => Err(unknown_command(cmd)),
        [_, extra, ..] => Err(format!("unexpected argument `{extra}` for `velt help`")),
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
            err.contains("unknown option `--jsn`") && err.contains("--json"),
            "{err}"
        );
        assert!(p(&["manifest", "--json", "--json"]).is_err());
    }

    #[test]
    fn misc_commands() {
        assert_eq!(p(&["--version"]).unwrap(), Command::Version);
        assert_eq!(p(&[]).unwrap(), Command::Help(None));
        assert_eq!(p(&["doctor"]).unwrap(), Command::Doctor);
        assert_eq!(p(&["toolchain", "list"]).unwrap(), Command::Toolchain);
        assert!(p(&["+0.2", "build"]).unwrap_err().contains("velt launcher"));
        assert_eq!(p(&["clean"]).unwrap(), Command::Clean { cache: false });
        assert_eq!(
            p(&["clean", "--cache"]).unwrap(),
            Command::Clean { cache: true }
        );
        assert!(p(&["clean", "--cash"]).unwrap_err().contains("--cache"));
        assert_eq!(
            p(&["cache", "warm"]).unwrap(),
            Command::CacheWarm { background: false }
        );
        assert_eq!(
            p(&["cache", "warm", "--background"]).unwrap(),
            Command::CacheWarm { background: true }
        );
        assert!(p(&["cache"]).unwrap_err().contains("missing action"));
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
        for bad in [
            &["cache", "std-snapshot"][..],
            &["cache", "std-snapshot", "--out", "d", "x"],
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
                say: false,
                objects: vec![PathBuf::from("a.o"), PathBuf::from("b.o")],
                thread_locals: vec![],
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
                "a.o",
                "velt_tls_get_7_64_0"
            ])
            .unwrap(),
            Command::CacheHookLibrary {
                target: "t".into(),
                key: "k".into(),
                say: true,
                objects: vec![PathBuf::from("a.o")],
                thread_locals: vec!["velt_tls_get_7_64_0".into()],
            }
        );
        assert!(p(&["doctor", "-x"])
            .unwrap_err()
            .contains("unexpected argument"));
        assert!(p(&["clean", "all"])
            .unwrap_err()
            .contains("unexpected argument"));
        assert!(p(&["frobnicate"]).unwrap_err().contains("unknown command"));
    }

    #[test]
    fn help_for_every_command() {
        for c in help::COMMANDS {
            assert_eq!(
                p(&[c.name, "--help"]).unwrap(),
                Command::Help(Some(c.name.into()))
            );
            assert_eq!(
                p(&["help", c.name]).unwrap(),
                Command::Help(Some(c.name.into()))
            );
        }
        assert_eq!(
            p(&["build", "a.velt", "-h"]).unwrap(),
            Command::Help(Some("build".into()))
        );
        assert_eq!(p(&["-h"]).unwrap(), Command::Help(None));
        // After `--` or the file, `--help` is the program's.
        assert!(matches!(
            p(&["run", "a.velt", "--", "--help"]).unwrap(),
            Command::Run { .. }
        ));
        assert!(matches!(
            p(&["run", "a.velt", "--help"]).unwrap(),
            Command::Run { .. }
        ));
        assert_eq!(
            p(&["run", "-h", "a.velt"]).unwrap(),
            Command::Help(Some("run".into()))
        );
        assert!(p(&["help", "biuld"])
            .unwrap_err()
            .contains("did you mean `velt build`?"));
    }

    #[test]
    fn typo_suggestions() {
        let err = p(&["biuld"]).unwrap_err();
        assert!(
            err.contains("unknown command `biuld`; did you mean `velt build`?"),
            "{err}"
        );
        assert!(p(&["tset"]).unwrap_err().contains("`velt test`"));
        assert!(p(&["hello.velt"])
            .unwrap_err()
            .contains("`velt run hello.velt`"));
        let err = p(&["build", "--relase"]).unwrap_err();
        assert!(
            err.contains("unknown option `--relase` for `velt build`; did you mean `--release`?"),
            "{err}"
        );
        assert!(err.contains("try `velt build --help`"), "{err}");
        assert!(p(&["test", "--wach"]).unwrap_err().contains("`--watch`"));
        assert!(p(&["fmt", "--chek"]).unwrap_err().contains("`--check`"));
        assert!(p(&["new", "x", "--templat", "api"])
            .unwrap_err()
            .contains("`--template`"));
        assert!(p(&["doc", "--sdt"]).unwrap_err().contains("`--std`"));
        assert!(p(&["run", "--emit=vir"])
            .unwrap_err()
            .contains("unknown option"));
    }

    #[test]
    fn completions_args() {
        assert_eq!(
            p(&["completions", "zsh"]).unwrap(),
            Command::Completions(Shell::Zsh)
        );
        assert!(p(&["completions"]).unwrap_err().contains("missing shell"));
        assert!(p(&["completions", "fsh"]).unwrap_err().contains("`fish`"));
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
