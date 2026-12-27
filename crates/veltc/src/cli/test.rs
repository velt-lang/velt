//! `velt test` argument parsing.

use std::ffi::OsString;
use std::path::PathBuf;

use super::build::{take_cpu, take_value};
use super::{strings, Command};

/// Parse `velt test [<file|dir>] [--release] [--locked] [--watch]
/// [--filter <text> [--exact] [--pass-with-no-tests]]
/// [--no-run [--json]] [--cpu <name>] [--jobs <n>] [--no-cache] [--no-fallback] [-v]`.
pub(super) fn parse_test(rest: Vec<OsString>) -> Result<Command, String> {
    let (mut path, mut filter, mut cpu, mut jobs) = (None, None, None, None);
    let (mut release, mut locked, mut watch) = (false, false, false);
    let (mut exact, mut no_run, mut json, mut no_cache) = (false, false, false, false);
    let (mut pass_with_no_tests, mut no_fallback, mut verbose) = (false, false, false);
    let mut it = strings(rest)?.into_iter().map(OsString::from);
    while let Some(arg) = it.next() {
        let s = arg.to_string_lossy().into_owned();
        let (flag, inline) = match s.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f, Some(v)),
            _ => (s.as_str(), None),
        };
        match flag {
            "--release" => release = true,
            "--locked" => locked = true,
            "--watch" => watch = true,
            "--filter" => filter = Some(take_value(inline, &mut it, "--filter")?),
            "--exact" => exact = true,
            // Vitest's spelling too.
            "--pass-with-no-tests" | "--passWithNoTests" => pass_with_no_tests = true,
            "--no-run" => no_run = true,
            "--json" => json = true,
            "--no-cache" => no_cache = true,
            "--no-fallback" => no_fallback = true,
            "-v" | "--verbose" => verbose = true,
            "--jobs" | "-j" => {
                let n = take_value(inline, &mut it, "--jobs")?;
                match n.parse::<usize>() {
                    Ok(n) if n > 0 => jobs = Some(n),
                    _ => return Err(format!("`--jobs` takes a number of 1 or more, not `{n}`")),
                }
            }
            "--cpu" => cpu = Some(take_cpu(inline, &mut it)?),
            _ if s.starts_with('-') && s.len() > 1 => {
                return Err(super::unknown_option("test", &s))
            }
            _ if path.is_some() => {
                return Err(format!("unexpected argument `{s}` for `velt test`"))
            }
            _ => path = Some(PathBuf::from(&s)),
        }
    }
    if json && !no_run {
        return Err("`--json` goes with `--no-run` (`velt test --no-run --json`)".into());
    }
    if exact && filter.is_none() {
        return Err("`--exact` goes with `--filter <name>`".into());
    }
    if watch && no_run {
        return Err("`--watch` runs the tests; it does not go with `--no-run`".into());
    }
    if no_fallback && no_run {
        return Err(
            "`--no-fallback` is about the test files built as one program; `--no-run` builds each alone"
                .into(),
        );
    }
    Ok(Command::Test {
        path,
        release,
        locked,
        watch,
        filter,
        exact,
        pass_with_no_tests,
        no_run,
        json,
        cpu,
        jobs,
        no_cache,
        no_fallback,
        verbose,
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::p;
    use super::*;

    /// `velt test` without arguments.
    fn plain() -> Command {
        Command::Test {
            path: None,
            release: false,
            locked: false,
            watch: false,
            filter: None,
            exact: false,
            pass_with_no_tests: false,
            no_run: false,
            json: false,
            cpu: None,
            jobs: None,
            no_cache: false,
            no_fallback: false,
            verbose: false,
        }
    }

    #[test]
    fn test_args() {
        assert_eq!(p(&["test"]).unwrap(), plain());
        let parsed = p(&[
            "test",
            "tests",
            "--release",
            "--locked",
            "--watch",
            "--cpu",
            "x86-64-v3",
            "-j",
            "3",
            "--no-cache",
            "-v",
        ]);
        let Command::Test {
            path,
            release,
            locked,
            watch,
            cpu,
            jobs,
            no_cache,
            verbose,
            ..
        } = parsed.unwrap()
        else {
            panic!("not `test`")
        };
        assert_eq!(path, Some(PathBuf::from("tests")));
        assert!(release && locked && watch && no_cache && verbose);
        assert_eq!((cpu.as_deref(), jobs), (Some("x86-64-v3"), Some(3)));
        for spelled in ["--pass-with-no-tests", "--passWithNoTests"] {
            let parsed = p(&["test", "--filter", "x", spelled]).unwrap();
            let Command::Test {
                pass_with_no_tests, ..
            } = parsed
            else {
                panic!("not `test`")
            };
            assert!(pass_with_no_tests, "{spelled}");
        }
        let parsed = p(&["test", "--filter=test_add", "--exact", "--no-run", "--json"]);
        let Command::Test {
            filter,
            exact,
            no_run,
            json,
            ..
        } = parsed.unwrap()
        else {
            panic!("not `test`")
        };
        assert_eq!(filter.as_deref(), Some("test_add"));
        assert!(exact && no_run && json);
        let parsed = p(&["test", "--no-fallback"]).unwrap();
        assert!(matches!(
            parsed,
            Command::Test {
                no_fallback: true,
                ..
            }
        ));
    }

    #[test]
    fn what_does_not_go_together() {
        for (args, why) in [
            (&["test", "--json"][..], "`--no-run`"),
            (&["test", "--exact"], "`--filter"),
            (&["test", "--no-run", "--watch"], "`--watch`"),
            (&["test", "--no-run", "--no-fallback"], "each alone"),
            (&["test", "--jobs=0"], "1 or more"),
            (&["test", "--jobs", "x"], "not `x`"),
            (&["test", "a", "b"], "unexpected argument `b`"),
            (&["test", "--wach"], "unknown option `--wach`"),
            (&["test", "--filter"], "expects a value"),
        ] {
            let err = p(args).unwrap_err();
            assert!(err.contains(why), "{args:?}: {err}");
        }
    }
}
