//! What `velt` (packages/velt-cli) asks its compiler: hidden commands that print their answer for
//! a program to read. Both come from one toolchain, so the answers may change with it.

use std::ffi::OsString;
use std::path::PathBuf;

/// One question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Question {
    /// `toolchain-info`: the version, the release's tag and the host triple, as JSON.
    ToolchainInfo,
    /// `doctor`: the checks of the compiler's own parts, as JSON.
    Doctor,
    /// `target-packs`: the target packs there are and the installed ones' state, as JSON.
    TargetPacks,
    /// `target-packs --check <dir> <triple>`: what is wrong with the pack in `dir`, if anything.
    CheckTargetPack { dir: PathBuf, target: String },
    /// `unchanged-tests <n> <dir>… <args>…`: for each package directory, how many tests passed
    /// when `velt <args>` last ran there and nothing has changed since, else `-`.
    UnchangedTests {
        dirs: Vec<PathBuf>,
        args: Vec<OsString>,
    },
    /// `publishable`: whether what the package here exports imports only its `dependencies`; else
    /// each import that doesn't, on stderr, and exit code 1.
    Publishable,
    /// `packages`: the packages of the package here with the tools each brings, as JSON, or `null` when they
    /// aren't installed as they are written. It installs nothing and asks no registry.
    Packages,
    /// `tool <file> <output>`: builds `file`, a tool of a package that the package here depends on, as a
    /// program of the package here: with its versions, and nothing written beside the tool. Like
    /// `packages`, it is for what is installed.
    Tool { file: PathBuf, output: PathBuf },
    /// `playground glue`: the JavaScript that runs a module in the browser.
    PlaygroundGlue,
    /// `playground build <dir> [--release]`: `<dir>/main.velt` to `<dir>/main.wasm`.
    PlaygroundBuild { dir: PathBuf, release: bool },
}

/// The question `sub` with `args`; `None` if `sub` is none.
pub(super) fn parse(sub: &str, args: Vec<String>) -> Result<Option<Question>, String> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let question = match (sub, words.as_slice()) {
        ("toolchain-info", []) => Question::ToolchainInfo,
        ("doctor", []) => Question::Doctor,
        ("target-packs", []) => Question::TargetPacks,
        ("target-packs", ["--check", dir, target]) => Question::CheckTargetPack {
            dir: dir.into(),
            target: target.to_string(),
        },
        ("unchanged-tests", [n, rest @ ..]) => {
            let n = n.parse::<usize>().ok().filter(|n| *n <= rest.len());
            let (dirs, args) = rest.split_at(n.ok_or("`unchanged-tests` needs its directories")?);
            Question::UnchangedTests {
                dirs: dirs.iter().map(PathBuf::from).collect(),
                args: args.iter().map(OsString::from).collect(),
            }
        }
        ("publishable", []) => Question::Publishable,
        ("packages", []) => Question::Packages,
        ("tool", [file, output]) => Question::Tool {
            file: file.into(),
            output: output.into(),
        },
        ("playground", ["glue"]) => Question::PlaygroundGlue,
        ("playground", ["build", dir, rest @ ..]) if matches!(rest, [] | ["--release"]) => {
            Question::PlaygroundBuild {
                dir: dir.into(),
                release: !rest.is_empty(),
            }
        }
        (
            "toolchain-info" | "doctor" | "target-packs" | "unchanged-tests" | "publishable"
            | "packages" | "tool" | "playground",
            _,
        ) => {
            return Err(format!(
                "unexpected arguments for the compiler's `{sub}`: `{}` (are `velt` and `veltc` \
                 from one toolchain?)",
                words.join(" ")
            ))
        }
        _ => return Ok(None),
    };
    Ok(Some(question))
}

#[cfg(test)]
mod tests {
    use super::super::tests::p;
    use super::super::Command;
    use super::*;

    fn ask(args: &[&str]) -> Question {
        match p(args).unwrap() {
            Command::Ask(q) => q,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn questions() {
        assert_eq!(ask(&["toolchain-info"]), Question::ToolchainInfo);
        assert_eq!(ask(&["doctor"]), Question::Doctor);
        assert_eq!(ask(&["target-packs"]), Question::TargetPacks);
        assert_eq!(
            ask(&["target-packs", "--check", "d", "t"]),
            Question::CheckTargetPack {
                dir: "d".into(),
                target: "t".into()
            }
        );
        assert_eq!(
            ask(&["unchanged-tests", "2", "a", "b", "test", "--release"]),
            Question::UnchangedTests {
                dirs: vec!["a".into(), "b".into()],
                args: vec!["test".into(), "--release".into()],
            }
        );
        assert_eq!(ask(&["publishable"]), Question::Publishable);
        assert_eq!(ask(&["packages"]), Question::Packages);
        assert_eq!(
            ask(&["tool", "a/src/pack.velt", "out/pack"]),
            Question::Tool {
                file: "a/src/pack.velt".into(),
                output: "out/pack".into()
            }
        );
        assert_eq!(ask(&["playground", "glue"]), Question::PlaygroundGlue);
        for (args, release) in [
            (&["playground", "build", "d"][..], false),
            (&["playground", "build", "d", "--release"], true),
        ] {
            let dir = PathBuf::from("d");
            assert_eq!(ask(args), Question::PlaygroundBuild { dir, release });
        }
        for bad in [
            &["doctor", "x"][..],
            &["publishable", "x"],
            &["packages", "x"],
            &["tool", "a.velt"],
            &["playground"],
            &["playground", "build", "d", "x"],
            &["unchanged-tests", "3", "a", "test"],
            &["unchanged-tests", "x"],
        ] {
            assert!(p(bad).is_err(), "{bad:?}");
        }
    }
}
