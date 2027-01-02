//! `velt dev` argument parsing: `run`'s arguments plus the mode flags.

use std::ffi::OsString;

use super::build::parse_build;
use super::{Command, DevArgs, DevMode};

/// Parse `velt dev [<file>] [--exe [--release] [-g] [--cpu <name>] [--backend <name>]] [--js <file>] [--control] [--locked] [-v] [--timings] [-- <program args>...]` (and the internal
/// `--host`, which the supervisor passes to the JIT host child).
pub(super) fn parse_dev(args: Vec<OsString>) -> Result<Command, String> {
    let split = args.iter().position(|a| a == "--").unwrap_or(args.len());
    let mut mode = DevMode::Jit;
    let mut control = false;
    let mut js = None;
    let mut rest = vec![];
    let mut args = args.into_iter().enumerate();
    while let Some((i, arg)) = args.next() {
        match arg.to_str() {
            Some("--js") if i < split => match args.next() {
                Some((at, page)) if at < split => js = Some(page.into()),
                _ => return Err("`--js` expects a page's first file".into()),
            },
            Some("--exe") if i < split => mode = DevMode::Exe,
            Some("--host") if i < split => mode = DevMode::Host,
            Some("--control") if i < split => control = true,
            _ => rest.push(arg),
        }
    }
    let (build, args) = parse_build(rest, "dev")?;
    let optimized =
        build.release || build.debug_info || build.backend.is_some() || build.cpu.is_some();
    if optimized && mode != DevMode::Exe {
        return Err(
            "`--release`, `-g`, `--backend` and `--cpu` need `velt dev --exe` (the JIT host always builds for development, for this machine's CPU)"
                .into(),
        );
    }
    if js.is_some() && control {
        return Err("`velt dev --control` has no `--js` yet".into());
    }
    Ok(Command::Dev(DevArgs {
        build,
        args,
        mode,
        control,
        js,
    }))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::super::tests::p;
    use super::*;

    fn dev(args: &[&str]) -> DevArgs {
        match p(args).unwrap() {
            Command::Dev(d) => d,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn modes_and_program_args() {
        let d = dev(&["dev", "app.velt", "--", "--exe", "x"]);
        assert_eq!(d.mode, DevMode::Jit);
        assert_eq!(d.build.input, Some(PathBuf::from("app.velt")));
        assert_eq!(d.args, ["--exe", "x"].map(OsString::from));
        assert_eq!(dev(&["dev", "--exe"]).mode, DevMode::Exe);
        assert_eq!(dev(&["dev", "--host", "a.velt"]).mode, DevMode::Host);
        assert!(dev(&["dev", "--exe", "--release"]).build.release);
        assert!(p(&["dev", "--release"]).unwrap_err().contains("--exe"));
        let cpu = dev(&["dev", "--exe", "--cpu", "x86-64-v3"]).build.cpu;
        assert_eq!(cpu.as_deref(), Some("x86-64-v3"));
        let jit = p(&["dev", "--cpu", "x86-64-v3", "a.velt"]).unwrap_err();
        assert!(jit.contains("`--cpu` need `velt dev --exe`"), "{jit}");
        assert!(!d.control && !dev(&["dev", "--", "--control"]).control);
        let d = dev(&["dev", "--control", "--exe", "--locked", "a.velt"]);
        assert!(d.control && d.mode == DevMode::Exe && d.build.locked);
        assert!(p(&["dev", "-o", "x"])
            .unwrap_err()
            .contains("unknown option"));
    }

    #[test]
    fn a_page_s_first_file() {
        let d = dev(&[
            "dev",
            "--js",
            "src/page.tsx",
            "main.velt",
            "--",
            "--js",
            "x",
        ]);
        assert_eq!(d.js, Some(PathBuf::from("src/page.tsx")));
        assert_eq!(d.build.input, Some(PathBuf::from("main.velt")));
        assert_eq!(d.args, ["--js", "x"].map(OsString::from));
        assert!(p(&["dev", "--js"]).unwrap_err().contains("first file"));
        assert!(p(&["dev", "--js", "--", "x"]).is_err());
    }

    #[test]
    fn unknown_option_names_dev() {
        let err = p(&["dev", "--exee", "a.velt"]).unwrap_err();
        assert!(err.contains("for `velt dev`"), "{err}");
    }
}
