//! How a source file is named to people. A process whose program may change its directory (a host of
//! `velt dev`) knows files by where they are, not by a path from a directory that may be another by the time
//! it is used; messages and traces still name them as they were given on the command line.

use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

/// Directories, and what stands for each in a name: the one the input was given in, and the one its leading `..`
/// lead to, by which a file beside it may be known without them.
struct From([(PathBuf, PathBuf); 2]);

static FROM: OnceLock<From> = OnceLock::new();

/// The directories of the packages the program uses, whose files are named by where they are however the program
/// was given, and its own.
static PACKAGES: OnceLock<(Vec<PathBuf>, PathBuf)> = OnceLock::new();

/// This process was given `input` in the directory `cwd`, and knows it as an absolute path from here on: names
/// are what they would be in that directory. (Of an absolute `input` they are absolute.)
pub fn as_given(input: &Path, cwd: &Path) {
    if let Some(from) = From::of(input, cwd) {
        let _ = FROM.set(from);
    }
}

/// The program, whose own package is in `own`, uses the packages in `others`.
pub fn uses(others: Vec<PathBuf>, own: PathBuf) {
    let _ = PACKAGES.set((others, own));
}

/// `path` as people are told of it.
pub fn shown(path: &Path) -> Shown<'_> {
    let used = |(others, own): &(Vec<PathBuf>, PathBuf)| is_of_a_package(path, others, own);
    let from = FROM.get().filter(|_| !PACKAGES.get().is_some_and(used));
    named(from, path)
}

/// A path's name ([`shown`]).
pub struct Shown<'a> {
    given: &'a Path,
    rest: &'a Path,
}

impl fmt::Display for Shown<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.given.as_os_str().is_empty() {
            return self.rest.display().fmt(f);
        }
        self.given.join(self.rest).display().fmt(f)
    }
}

/// Is `path` in one of the packages in `others`, and not in the program's `own` below that?
fn is_of_a_package(path: &Path, others: &[PathBuf], own: &Path) -> bool {
    let depth = |dir: &Path| {
        let is_in = path.starts_with(dir);
        is_in.then(|| dir.components().count())
    };
    let other = others.iter().filter_map(|dir| depth(dir)).max();
    other.is_some_and(|other| depth(own).is_none_or(|own| own < other))
}

fn named<'a>(from: Option<&'a From>, path: &'a Path) -> Shown<'a> {
    let dirs = from.iter().flat_map(|from| &from.0);
    let mut rest = dirs.filter_map(|(dir, given)| Some((given, path.strip_prefix(dir).ok()?)));
    match rest.next() {
        Some((given, rest)) => Shown { given, rest },
        None => Shown {
            given: Path::new(""),
            rest: path,
        },
    }
}

impl From {
    fn of(input: &Path, cwd: &Path) -> Option<From> {
        if input.is_absolute() {
            return None;
        }
        let up = |c: &Component| matches!(c, Component::ParentDir);
        let ups = (input.components())
            .filter(|c| !matches!(c, Component::CurDir))
            .take_while(up)
            .count();
        let up = cwd.ancestors().nth(ups)?.to_path_buf();
        let given = std::iter::repeat_n("..", ups).collect();
        Some(From([(cwd.to_path_buf(), PathBuf::new()), (up, given)]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_of_the_nearest_package() {
        let is_used = |file: &str, others: &[&str], own: &str| {
            let others: Vec<PathBuf> = others.iter().map(PathBuf::from).collect();
            is_of_a_package(Path::new(file), &others, Path::new(own))
        };
        assert!(is_used("/a/dep/src/x.velt", &["/a/dep"], "/a"));
        assert!(!is_used("/a/src/x.velt", &["/a/dep"], "/a"));
        assert!(!is_used("/a/app/x.velt", &["/a"], "/a/app"));
        assert!(is_used("/a/x.velt", &["/a"], "/a/app"));
        assert!(!is_used("/b/x.velt", &["/a"], "/a/app"));
    }

    #[test]
    fn a_name_is_what_it_is_from_the_directory_of_the_command() {
        let cwd = std::env::temp_dir().join("work").join("app");
        let up = |n: usize| cwd.ancestors().nth(n).unwrap();
        let name = |input: &str, path: &Path| {
            let from = From::of(Path::new(input), &cwd);
            let name = named(from.as_ref(), path).to_string();
            name.replace('\\', "/")
        };
        assert_eq!(name("main.velt", &cwd.join("src/a.velt")), "src/a.velt");
        assert_eq!(name("./main.velt", &cwd.join("a.velt")), "a.velt");
        assert_eq!(
            name("../lib/m.velt", &up(1).join("lib/a.velt")),
            "../lib/a.velt"
        );
        assert_eq!(
            name("../../m.velt", &up(2).join("b/a.velt")),
            "../../b/a.velt"
        );
        assert_eq!(name("a/../m.velt", &cwd.join("a/../m.velt")), "a/../m.velt");
        assert_eq!(name("../m.velt", &cwd.join("../m.velt")), "../m.velt");
        // Where it isn't below that directory, and of a program given by an absolute path.
        let other = up(1).join("lib/a.velt");
        let absolute = other.display().to_string().replace('\\', "/");
        assert_eq!(name("main.velt", &other), absolute);
        assert_eq!(
            name(&cwd.join("m.velt").display().to_string(), &other),
            absolute
        );
    }
}
