//! The program's text before it is loaded: its root file and the files that one imports by a relative path, and
//! those they import (`super::guess`). What a program brings of std is seldom in the root file of one that has
//! several, and a wrong guess loads it twice: 15 of the 285 ms of a first build of `examples/apps/notes-cli`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::{bodies, BuildOptions};

/// How many files are read, and how many bytes, before the rest is left unread: enough to tell. They are in
/// the system's file cache for the load then.
const MOST_FILES: usize = 64;
const MOST_BYTES: usize = 400_000;

/// How a file an import names may end, where it says no ending.
const ENDINGS: [&str; 6] = [".velt", ".ts", ".tsx", ".vlt", "/index.velt", "/index.ts"];

#[derive(Debug)]
pub(in crate::driver) struct Texts {
    pub(super) root: String,
    imported: Vec<String>,
}

impl Texts {
    pub(super) fn read(opts: &BuildOptions) -> Texts {
        let read = || std::fs::read_to_string(&opts.input).ok();
        let root = (opts.root_source.clone()).or_else(read).unwrap_or_default();
        let dir = opts.input.parent().unwrap_or(Path::new(""));
        let imported = imported(&root, dir);
        Texts { root, imported }
    }

    fn all(&self) -> impl Iterator<Item = &String> {
        std::iter::once(&self.root).chain(&self.imported)
    }

    /// Does one of them name what brings much of std ([`bodies::names_much`])?
    pub(super) fn name_much(&self, check_only: bool) -> bool {
        self.all().any(|t| bodies::names_much(check_only, t))
    }

    /// Does one of them have more than the smallest programs ([`bodies::names_some`])? Not for one whose errors
    /// have a getter, which the unit can't serve.
    pub(super) fn name_some(&self) -> bool {
        self.all().any(|t| bodies::names_some(t)) && !self.all().any(|t| t.contains("get message("))
    }

    /// Does one of them ask objects of any type what they have (`OwnUses::reflects`)?
    pub(super) fn reflect(&self) -> bool {
        let has = |t: &String| {
            ["new Proxy", "Proxy.", "Reflect."]
                .iter()
                .any(|w| t.contains(w))
        };
        self.all().any(has)
    }

    pub(super) fn size(&self) -> usize {
        self.all().map(String::len).sum()
    }
}

/// The texts of the files the program with the root file `root`, in `dir`, has beside it.
fn imported(root: &str, dir: &Path) -> Vec<String> {
    let mut texts: Vec<String> = vec![];
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut next: Vec<PathBuf> = named(root, dir);
    let mut bytes = 0;
    while !next.is_empty() {
        let mut after = vec![];
        for path in next {
            if texts.len() == MOST_FILES || bytes > MOST_BYTES {
                return texts;
            }
            let Some((path, text)) = read_first(&path, &mut seen) else {
                continue;
            };
            after.extend(named(&text, path.parent().unwrap_or(dir)));
            bytes += text.len();
            texts.push(text);
        }
        next = after;
    }
    texts
}

/// The file an import of `path` names and its text, if no other import named it before.
fn read_first(path: &Path, seen: &mut HashSet<PathBuf>) -> Option<(PathBuf, String)> {
    if !seen.insert(path.to_path_buf()) {
        return None;
    }
    let with = |ending: &str| {
        let mut name = path.as_os_str().to_os_string();
        name.push(ending);
        PathBuf::from(name)
    };
    let written = path.extension().map(|_| path.to_path_buf());
    let file = (written.into_iter())
        .chain(ENDINGS.map(with))
        .find_map(|f| Some((std::fs::read_to_string(&f).ok()?, f)));
    file.map(|(text, path)| (path, text))
}

/// The paths `text` imports that start with a dot, below `dir`.
fn named(text: &str, dir: &Path) -> Vec<PathBuf> {
    let after = |word: &'static str| text.split(word).skip(1);
    (after("from ").chain(after("import ")))
        .filter_map(|rest| {
            let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
            let (path, _) = rest[1..].split_once(quote)?;
            (path.starts_with("./") || path.starts_with("../")).then(|| below(dir, path))
        })
        .collect()
}

/// `path`, with `/` between its parts, from `dir` on: one file has one path, whoever imports it.
fn below(dir: &Path, path: &str) -> PathBuf {
    let mut at = dir.to_path_buf();
    for part in path.split('/') {
        match part {
            "." | "" => {}
            ".." if at.file_name().is_some() => {
                at.pop();
            }
            part => at.push(part),
        }
    }
    at
}

#[cfg(test)]
#[path = "texts_tests.rs"]
mod tests;
