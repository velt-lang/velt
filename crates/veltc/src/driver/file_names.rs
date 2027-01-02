//! What a program calls its source files, in the texts of its errors and in its debug information.
//! A package's file is named by the package (`picky-0.1.0/src/lib.velt`, `levels/src/lib.velt`), so
//! that the program says nothing of the machine that built it, and two checkouts give one program.

use std::path::{Component, Path, PathBuf};

use velt_vir::FileName;
use vpm::graph::{PackageGraph, Placed};

use super::BuildOptions;

/// Who reads the names of a program's files.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum NamesFor {
    /// Whoever has the program (`velt build`): no folder of this machine.
    #[default]
    Anyone,
    /// Who runs it here, from this directory, as it was built for (a debug `velt run`, `velt dev`,
    /// `velt test`): paths that an editor or a terminal opens. The files of a fetched package are in
    /// the user's cache, the same for each checkout; the others are named from the directory, but
    /// the program's own as they were `given`.
    Here { dir: PathBuf, given: bool },
}

impl NamesFor {
    /// Those of a program built to run in `dir` right away: a debug one's, who runs it; a release one
    /// says what `velt build --release` would make it say.
    pub fn run_in(dir: &Path, release: bool, given: bool) -> NamesFor {
        match release {
            true => NamesFor::Anyone,
            false => NamesFor::Here {
                dir: dir.to_path_buf(),
                given,
            },
        }
    }
}

/// The names of the files of one build.
pub(super) struct FileNames<'a> {
    packages: Option<&'a PackageGraph>,
    names_for: &'a NamesFor,
    /// The root of the program's own package, else the directory of its root module.
    own: PathBuf,
    /// The build's directory, from which a debugger finds a file.
    here: PathBuf,
}

impl<'a> FileNames<'a> {
    pub(super) fn of(opts: &'a BuildOptions) -> FileNames<'a> {
        let packages = opts.packages.as_ref();
        let input = vpm::relpath::absolute(&opts.input);
        let package = packages.and_then(|p| p.place_of(&input));
        let own = match package {
            Some((Placed::Package(p), _)) => p.root.clone(),
            _ => input.parent().unwrap_or(&input).to_path_buf(),
        };
        let here = match &opts.names_for {
            NamesFor::Here { dir, .. } => dir.clone(),
            NamesFor::Anyone => std::env::current_dir().unwrap_or_default(),
        };
        FileNames {
            packages,
            names_for: &opts.names_for,
            own,
            here,
        }
    }

    /// What the program calls the file loaded from `path`; `None`: its path as it is.
    pub(super) fn name(&self, path: &Path) -> Option<FileName> {
        // (A module a generator wrote, or a file below the directory the build was given one in.)
        let inside = |c: Component| matches!(c, Component::Normal(_) | Component::CurDir);
        if path.components().all(inside) {
            return None;
        }
        let file = vpm::relpath::absolute(path);
        let placed = self.packages.and_then(|p| p.place_of(&file));
        let (at, rest) = match placed {
            Some((at, rest)) if !self.is_own(at) => (at, rest),
            Some((_, rest)) => return Some(self.own_file(path, rest)),
            None => return Some(self.own_file(path, beside(&self.own, &file))),
        };
        // A fetched file is where it is for every checkout; another is found from here.
        let found = match at.is_fetched() {
            true => slashed(&file),
            false => from(&self.here, &file),
        };
        Some(match self.names_for {
            NamesFor::Anyone => FileName {
                shown: at.name(&rest),
                debug: Some(found),
            },
            NamesFor::Here { .. } => FileName {
                shown: found,
                debug: None,
            },
        })
    }

    /// Is the file loaded from `path`, not one of std's, the program's own or one of a package it uses by
    /// path, whose author edits it?
    pub(super) fn is_edited(&self, path: &Path) -> bool {
        let file = vpm::relpath::absolute(path);
        let placed = self.packages.and_then(|p| p.place_of(&file));
        placed.is_none_or(|(at, _)| !at.is_fetched())
    }

    fn is_own(&self, at: Placed) -> bool {
        matches!(at, Placed::Package(p) if p.root == self.own)
    }

    /// The name of one of the program's own files, `short` from its package's root.
    fn own_file(&self, path: &Path, short: String) -> FileName {
        let found = from(&self.here, &vpm::relpath::absolute(path));
        match self.names_for {
            NamesFor::Anyone => FileName {
                shown: short,
                debug: Some(found),
            },
            NamesFor::Here { given, .. } => FileName {
                shown: match given {
                    true => slashed(Path::new(&velt_common::shown::shown(path).to_string())),
                    false => found,
                },
                debug: None,
            },
        }
    }
}

/// `file`, in no package, from the program's directory `own`; one with nothing in common with it is
/// called by its folder alone, as the way there would name the machine's folders.
fn beside(own: &Path, file: &Path) -> String {
    let is_folder = |c: &Component| matches!(c, Component::Normal(_));
    let common = own.components().zip(file.components());
    if (common.take_while(|(a, b)| a == b)).any(|(a, _)| is_folder(&a)) {
        return from(own, file);
    }
    let folders = file.components().filter(is_folder).count();
    let last = (file.components().filter(is_folder)).skip(folders.saturating_sub(2));
    slashed(&last.collect::<PathBuf>())
}

/// `file` as it is found from the directory `dir`, both absolute: its whole path where there is no
/// way between them (another drive).
fn from(dir: &Path, file: &Path) -> String {
    let (dir, file) = (vpm::relpath::plain(dir), vpm::relpath::plain(file));
    match dir.components().next() == file.components().next() {
        true => vpm::relpath::relative(&file, &dir),
        false => slashed(&file),
    }
}

/// The text of `path`, with `/` on every system.
fn slashed(path: &Path) -> String {
    let text = vpm::relpath::plain(path).to_string_lossy().into_owned();
    match cfg!(windows) {
        true => text.replace('\\', "/"),
        false => text,
    }
}

#[cfg(test)]
#[path = "file_names_tests.rs"]
mod tests;
