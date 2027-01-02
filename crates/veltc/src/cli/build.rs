//! `velt build` / `velt run` argument parsing.

use std::ffi::OsString;
use std::path::PathBuf;

use super::{BuildArgs, Emit};
use crate::backend::Backend;

/// Parse the build options of `velt <cmd>` (`build`, `run` or `dev`); for the commands that run
/// the program, everything after `--` is returned as program args. `velt run` also passes
/// everything after the file to the program, as `node file.js a b` does: options before the
/// file are Velt's, the ones after it the program's (a `--` right after the file is optional).
pub(super) fn parse_build(
    args: Vec<OsString>,
    cmd: &str,
) -> Result<(BuildArgs, Vec<OsString>), String> {
    let is_run = cmd != "build";
    let mut b = BuildArgs::default();
    let mut prog_args = vec![];
    let mut static_link = false;
    let mut it = args.into_iter().peekable();
    while let Some(arg) = it.next() {
        let Some(s) = arg.to_str() else {
            set_input(&mut b.input, PathBuf::from(arg))?;
            if cmd == "run" {
                take_program_args(&mut it, &mut prog_args);
                break;
            }
            continue;
        };
        // `--flag=value` form.
        let (flag, inline) = match s.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v.to_string())),
            _ => (s, None),
        };
        match flag {
            "--" if is_run => {
                prog_args.extend(it.by_ref());
                break;
            }
            "--release" => b.release = true,
            "-g" => b.debug_info = true,
            "--locked" => b.locked = true,
            "--no-generators" => b.no_generators = true,
            "--json" if cmd == "build" => b.json = true,
            "-v" | "--verbose" => b.verbose = true,
            "--timings" => {
                b.verbose = true;
                b.timings = true;
            }
            "-o" | "--output" if !is_run => {
                b.output = Some(PathBuf::from(take_value(inline.as_deref(), &mut it, flag)?));
                b.objects_away = true;
            }
            "--target" => b.target = Some(take_value(inline.as_deref(), &mut it, flag)?),
            "--static" if cmd != "dev" => static_link = true,
            "--threads" if cmd != "dev" => b.threads = true,
            "--host" if cmd == "build" => {
                b.host = Some(take_value(inline.as_deref(), &mut it, flag)?)
            }
            "--host" if cmd == "run" => {
                return Err(
                    "`velt run` cannot run a `--host` build: build it with `velt build --host \
                     <package>` and run it with the tools of the platform its host package is for"
                        .into(),
                )
            }
            "--cpu" => b.cpu = Some(take_cpu(inline.as_deref(), &mut it)?),
            "--report" => match take_value(inline.as_deref(), &mut it, flag)?.as_str() {
                "numbers" => b.report_numbers = true,
                other => {
                    return Err(format!(
                        "unknown --report kind `{other}` (expected numbers)"
                    ))
                }
            },
            "--backend" => {
                b.backend = Some(Backend::parse(&take_value(
                    inline.as_deref(),
                    &mut it,
                    flag,
                )?)?)
            }
            "--js" if !is_run => b.js = true,
            "--emit" if !is_run => {
                b.emit = parse_emit(&take_value(inline.as_deref(), &mut it, flag)?)?
            }
            _ if s.starts_with('-') && s.len() > 1 => {
                return Err(super::unknown_option(cmd, s));
            }
            _ => {
                set_input(&mut b.input, PathBuf::from(s))?;
                if cmd == "run" {
                    take_program_args(&mut it, &mut prog_args);
                    break;
                }
            }
        }
    }
    if b.js {
        refuse_with_js(&b, static_link)?;
    }
    if static_link {
        if b.host.is_some() {
            return Err(
                "`--static` builds a Linux executable; a `--host` build is for its host \
                 package's platform"
                    .into(),
            );
        }
        b.target = Some(static_target(
            b.target.as_deref(),
            is_run,
            std::env::consts::OS,
            std::env::consts::ARCH,
        )?);
    }
    Ok((b, prog_args))
}

/// What says how a program is compiled means nothing to modules that are written as they stand.
fn refuse_with_js(b: &BuildArgs, static_link: bool) -> Result<(), String> {
    let given = [
        (b.target.is_some(), "--target"),
        (b.host.is_some(), "--host"),
        (static_link, "--static"),
        (b.cpu.is_some(), "--cpu"),
        (b.threads, "--threads"),
        (b.backend.is_some(), "--backend"),
        (b.emit != Emit::Exe, "--emit"),
        (b.debug_info, "-g"),
        (b.report_numbers, "--report"),
    ];
    match given.iter().find(|(given, _)| *given) {
        Some((_, flag)) => Err(format!(
            "`{flag}` says how a program is compiled; `velt build --js` writes JavaScript modules"
        )),
        None if b.input.is_none() => Err(
            "`velt build --js` needs the page's first file: `velt build --js src/page.tsx -o <dir>`"
                .into(),
        ),
        None => Ok(()),
    }
}

/// The target of `--static` (with `--target <target>`, if given, on a `host_os`/`host_arch`
/// machine): the musl target of the Linux architecture, whose executables are linked statically
/// (docs/internals/linking.md). Without `--target`, the host's architecture on a Linux host; a
/// target that isn't Linux is an error (macOS and Windows link their C library dynamically).
/// `velt run` can't run one elsewhere, so its error names `velt build`.
fn static_target(
    target: Option<&str>,
    is_run: bool,
    host_os: &str,
    host_arch: &str,
) -> Result<String, String> {
    let arch = match target {
        None if host_os == "linux" => host_arch,
        None if is_run => {
            return Err(format!(
                "`--static` builds a static Linux executable, and this machine runs {host_os}: \
                 `velt build --static --target {host_arch}-unknown-linux-musl` builds one to run \
                 on Linux"
            ))
        }
        None => {
            return Err(format!(
                "`--static` builds a static Linux executable, and this machine runs {host_os}: \
                 add `--target {host_arch}-unknown-linux-musl` to build one for Linux"
            ))
        }
        Some(t) => match t
            .strip_suffix("-unknown-linux-gnu")
            .or_else(|| t.strip_suffix("-unknown-linux-musl"))
        {
            Some(arch) => arch,
            None => {
                return Err(format!(
                    "`--static` is for Linux targets (`<arch>-unknown-linux-gnu` or `-musl`), \
                     not `{t}`"
                ))
            }
        },
    };
    Ok(format!("{arch}-unknown-linux-musl"))
}

/// `velt run <file> ...`: the rest belongs to the program, without a leading `--`.
fn take_program_args(
    it: &mut std::iter::Peekable<impl Iterator<Item = OsString>>,
    prog_args: &mut Vec<OsString>,
) {
    if it.peek().is_some_and(|a| a == "--") {
        it.next();
    }
    prog_args.extend(it);
}

fn parse_emit(kind: &str) -> Result<Emit, String> {
    match kind {
        "vir" => Ok(Emit::Vir),
        "llvm" => Ok(Emit::Llvm),
        "obj" => Ok(Emit::Obj),
        "lib" => Ok(Emit::Lib),
        "staticlib" => Ok(Emit::StaticLib),
        "exe" => Ok(Emit::Exe),
        other => Err(format!(
            "unknown --emit kind `{other}` (expected vir, llvm, obj, lib, staticlib or exe)"
        )),
    }
}

/// The value of `name`: inline (`--x=v`) or the next argument.
pub(super) fn take_value(
    inline: Option<&str>,
    it: &mut impl Iterator<Item = OsString>,
    name: &str,
) -> Result<String, String> {
    match inline {
        Some(v) => Ok(v.to_string()),
        None => it
            .next()
            .map(|v| v.to_string_lossy().into_owned())
            .ok_or_else(|| format!("`{name}` expects a value")),
    }
}

/// `--cpu`'s value, which is not a source file: `velt build --cpu a.velt` lacks the CPU.
pub(super) fn take_cpu(
    inline: Option<&str>,
    it: &mut impl Iterator<Item = OsString>,
) -> Result<String, String> {
    let cpu = take_value(inline, it, "--cpu")?;
    let file =
        [".velt", ".ts", ".tsx"].iter().any(|e| cpu.ends_with(e)) || cpu.contains(['/', '\\']);
    if file {
        return Err(format!(
            "`--cpu` expects a CPU name (such as `x86-64-v3` or `native`), not the file `{cpu}`"
        ));
    }
    Ok(cpu)
}

fn set_input(slot: &mut Option<PathBuf>, p: PathBuf) -> Result<(), String> {
    if let Some(prev) = slot {
        return Err(format!(
            "unexpected argument `{}` (input is already `{}`; program arguments go after `--`)",
            p.display(),
            prev.display()
        ));
    }
    *slot = Some(p);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::tests::p;
    use super::super::Command;
    use super::*;

    fn build(args: &[&str]) -> BuildArgs {
        match p(args).unwrap() {
            Command::Build(b) => b,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn build_defaults() {
        let b = build(&["build", "main.velt"]);
        assert_eq!(b.input, Some(PathBuf::from("main.velt")));
        assert_eq!(
            (b.output, b.release, b.target, b.emit, b.verbose, b.locked),
            (None, false, None, Emit::Exe, false, false)
        );
        assert_eq!(b.backend, None);
        assert_eq!(build(&["build"]).input, None, "no file → package mode");
    }

    #[test]
    fn build_all_flags() {
        let b = build(&[
            "build",
            "-o",
            "out/x",
            "--release",
            "-g",
            "a.velt",
            "--target",
            "x86_64-unknown-linux-gnu",
            "--emit",
            "vir",
            "-v",
            "--locked",
            "--backend",
            "llvm",
        ]);
        assert_eq!(b.input, Some(PathBuf::from("a.velt")));
        assert_eq!(b.output, Some(PathBuf::from("out/x")));
        assert!(b.release && b.debug_info && b.verbose && b.locked);
        assert_eq!(b.target.as_deref(), Some("x86_64-unknown-linux-gnu"));
        assert_eq!(b.emit, Emit::Vir);
        assert_eq!(b.backend, Some(Backend::Llvm));
        let b = build(&["build", "a.velt", "--emit=llvm", "--backend=cranelift"]);
        assert_eq!((b.emit, b.backend), (Emit::Llvm, Some(Backend::Cranelift)));
        let b = build(&["build", "a.velt", "--report", "numbers"]);
        assert!(b.report_numbers);
        assert!(p(&["build", "a.velt", "--report=speed"]).is_err());
        assert!(build(&["build", "--json"]).json);
        assert!(
            p(&["run", "--json", "a.velt"]).is_err(),
            "only `build` prints JSON"
        );
        let b = build(&["build", "a.velt", "--cpu", "x86-64-v3"]);
        assert_eq!(b.cpu.as_deref(), Some("x86-64-v3"));
        assert_eq!(
            build(&["build", "--cpu=native"]).cpu.as_deref(),
            Some("native")
        );
        let err = p(&["build", "--cpu", "a.velt"]).unwrap_err();
        assert!(err.contains("not the file `a.velt`"), "{err}");
        assert!(p(&["run", "--cpu=src/main.velt"]).is_err());
        let b = build(&[
            "build",
            "a.velt",
            "--target",
            "wasm32-unknown-unknown",
            "--threads",
        ]);
        assert!(b.threads && !build(&["build", "a.velt"]).threads);
        assert!(p(&["run", "--threads", "a.velt"]).is_ok());
        assert!(p(&["dev", "--threads", "a.velt"]).is_err());
        let b = build(&["build", "a.velt", "--timings"]);
        assert!(b.timings && b.verbose, "--timings implies -v");
        match p(&["run", "--target", "wasm32-wasip1", "a.velt"]).unwrap() {
            Command::Run { build, .. } => {
                assert_eq!(build.target.as_deref(), Some("wasm32-wasip1"))
            }
            other => panic!("{other:?}"),
        }
        let b = build(&["build", "a.velt", "--emit=obj", "--target=t", "--output=o"]);
        assert_eq!(
            (b.emit, b.target.as_deref(), b.output),
            (Emit::Obj, Some("t"), Some(PathBuf::from("o")))
        );
    }

    #[test]
    fn static_builds_for_linux_musl() {
        let musl = |t: Option<&str>, os: &str, arch: &str| static_target(t, false, os, arch);
        assert_eq!(
            musl(None, "linux", "x86_64").as_deref(),
            Ok("x86_64-unknown-linux-musl")
        );
        assert_eq!(
            musl(None, "linux", "aarch64").as_deref(),
            Ok("aarch64-unknown-linux-musl")
        );
        for t in ["aarch64-unknown-linux-gnu", "aarch64-unknown-linux-musl"] {
            assert_eq!(
                musl(Some(t), "macos", "aarch64").as_deref(),
                Ok("aarch64-unknown-linux-musl"),
                "{t}"
            );
        }
        let err = musl(None, "macos", "aarch64").unwrap_err();
        assert!(
            err.contains("add `--target aarch64-unknown-linux-musl`"),
            "{err}"
        );
        let err = static_target(None, true, "macos", "aarch64").unwrap_err();
        assert!(
            err.contains("`velt build --static --target aarch64-unknown-linux-musl`"),
            "{err}"
        );
        for t in [
            "x86_64-pc-windows-msvc",
            "aarch64-apple-darwin",
            "wasm32-wasip1",
        ] {
            let err = musl(Some(t), "linux", "x86_64").unwrap_err();
            assert!(err.contains("is for Linux targets"), "{err}");
        }
        // Parsed in any order with --target; on this machine without it.
        let b = build(&[
            "build",
            "--static",
            "a.velt",
            "--target",
            "x86_64-unknown-linux-gnu",
        ]);
        assert_eq!(b.target.as_deref(), Some("x86_64-unknown-linux-musl"));
        let here = p(&["run", "--static", "a.velt"]);
        if cfg!(target_os = "linux") {
            match here.unwrap() {
                Command::Run { build, .. } => assert_eq!(
                    build.target,
                    Some(format!("{}-unknown-linux-musl", std::env::consts::ARCH))
                ),
                other => panic!("{other:?}"),
            }
        } else {
            assert!(here.is_err());
        }
        let err = p(&["build", "--static", "--host", "host-edge", "a.velt"]).unwrap_err();
        assert!(err.contains("`--host` build"), "{err}");
        assert!(p(&["dev", "--static", "a.velt"]).is_err());
    }

    #[test]
    fn host_names_a_package() {
        // The package (a host package of the build's dependencies) sets the target, later.
        let b = build(&["build", "--host", "host-edge", "a.velt"]);
        assert_eq!(
            (b.host.as_deref(), b.target.as_deref()),
            (Some("host-edge"), None)
        );
        let b = build(&["build", "--host=@acme/host", "--target", "t"]);
        assert_eq!(
            (b.host.as_deref(), b.target.as_deref()),
            (Some("@acme/host"), Some("t"))
        );
        let err = p(&["run", "--host", "host-edge", "a.velt"]).unwrap_err();
        assert!(
            err.contains("`velt run` cannot run a `--host` build"),
            "{err}"
        );
        assert!(p(&["build", "--host"])
            .unwrap_err()
            .contains("expects a value"));
        assert_eq!(build(&["build", "a.velt"]).host, None);
    }

    #[test]
    fn run_forwards_args() {
        match p(&[
            "run",
            "--release",
            "--backend",
            "llvm",
            "a.velt",
            "--",
            "x",
            "--release",
            "-o",
        ])
        .unwrap()
        {
            Command::Run { build, args } => {
                assert!(build.release);
                assert_eq!(build.backend, Some(Backend::Llvm));
                assert_eq!(build.emit, Emit::Exe);
                assert_eq!(args, ["x", "--release", "-o"].map(OsString::from));
            }
            other => panic!("{other:?}"),
        }
    }

    /// As `node file.js a b`: what follows the file is the program's, `--` or not.
    #[test]
    fn run_passes_what_follows_the_file() {
        let run = |args: &[&str]| match p(args).unwrap() {
            Command::Run { build, args } => (build, args),
            other => panic!("{other:?}"),
        };
        let (b, args) = run(&["run", "--release", "a.velt", "x", "--release", "-h"]);
        assert!(b.release);
        assert_eq!(b.input, Some(PathBuf::from("a.velt")));
        assert_eq!(args, ["x", "--release", "-h"].map(OsString::from));
        let (b, args) = run(&["run", "a.velt", "-v"]);
        assert!(!b.verbose, "`-v` after the file is the program's");
        assert_eq!(args, ["-v"].map(OsString::from));
        // A `--` right after the file separates as before; a later one is the program's.
        let (_, args) = run(&["run", "a.velt", "--", "a", "--", "b"]);
        assert_eq!(args, ["a", "--", "b"].map(OsString::from));
        // Without a file (a package), program arguments still need `--`.
        let (b, args) = run(&["run", "--", "a.velt"]);
        assert_eq!((b.input, args), (None, vec![OsString::from("a.velt")]));
    }

    #[test]
    fn errors() {
        assert!(p(&["build", "a.velt", "b.velt"])
            .unwrap_err()
            .contains("unexpected argument"));
        assert!(p(&["build", "a.velt", "--emit", "asm"])
            .unwrap_err()
            .contains("--emit"));
        assert!(p(&["build", "a.velt", "--backend", "gcc"])
            .unwrap_err()
            .contains("unknown backend"));
        assert!(p(&["build", "a.velt", "-o"])
            .unwrap_err()
            .contains("expects a value"));
        assert!(p(&["build", "a.velt", "--bogus"])
            .unwrap_err()
            .contains("unknown option"));
        assert!(
            p(&["run", "a.velt", "-o", "x"]).is_ok(),
            "the program's options"
        );
        assert!(p(&["run", "-o", "x", "a.velt"])
            .unwrap_err()
            .contains("unknown option"));
        assert!(p(&["build", "a.velt", "extra"])
            .unwrap_err()
            .contains("after `--`"));
    }
}
