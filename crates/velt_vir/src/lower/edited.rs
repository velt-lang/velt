//! Which functions a save under `velt dev` (kept.rs) has changed: those of its files, and where it changes only
//! values, the few of them that it can tell.
//!
//! A text or a number that is another leaves the lines of its file where they are. What a function's code has of
//! its text is what it does and the lines and columns of that; so a function none of whose lines is another, and
//! which holds none of the values, is lowered to what it is. Code of a file that stands in a function from outside
//! its own lines (a default's value where it is called, a field's in the constructor) is lowered again each time.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::{FileId, Span};
use velt_sema::hir::{self, DefId};

use super::super::srcloc::LocMap;
use super::places::Places;

/// What a save changed.
#[derive(Clone, Default)]
pub(super) struct Edited {
    pub files: Vec<FileId>,
    /// The functions of `files` it changed, where that is known, and nothing else of them.
    pub only: Option<FxHashSet<DefId>>,
}

impl Edited {
    /// Is `d` a function whose code may be another?
    pub(super) fn has(&self, program: &hir::Program, d: DefId) -> bool {
        match (&self.only, program.def(d)) {
            (Some(only), hir::Def::Fn(_)) => only.contains(&d),
            (None, hir::Def::Fn(f)) => self.files.contains(&f.span.file),
            _ => false,
        }
    }
}

/// The lines of `files` as they are, for [`only`].
pub(super) fn lines(of: &LocMap, files: &[FileId]) -> Vec<Vec<String>> {
    files.iter().map(|&f| of.lines(f)).collect()
}

/// The lines of a file that a function is written on.
type Own = FxHashMap<DefId, (FileId, (u32, u32))>;

/// The functions of `program` changed by a save of `files` in which `values` alone, functions and constants, hold
/// other values, and the lines of all functions of `files`; the files' lines were `before`. `None`: more may be
/// another.
pub(super) fn only(
    program: &hir::Program,
    files: &[FileId],
    (before, now): (&[Vec<String>], &LocMap),
    values: &[DefId],
) -> Option<(FxHashSet<DefId>, Own)> {
    // (A function's place may be that of its first lines alone. One made for all uses of one kind, or for some
    // calls, has the place of the one it is of.)
    let mut places: FxHashSet<Span> = FxHashSet::default();
    for &d in values {
        match program.def(d) {
            hir::Def::Fn(f) => places.insert(f.span),
            // A module's constant is read where nothing here says.
            _ => return None,
        };
    }
    // The lines that are others, and whether each is inside a function's body.
    let mut others: Vec<(FileId, u32, bool)> = vec![];
    for (&file, before) in files.iter().zip(before) {
        let now = now.lines(file);
        if now.len() != before.len() || now.is_empty() {
            return None;
        }
        let changed = (1..).zip(before.iter().zip(&now));
        let changed = changed.filter(|(_, (a, b))| a != b);
        others.extend(changed.map(|(line, _)| (file, line, false)));
    }
    let line = |file: FileId, at: u32| now.loc(Span::new(file, at, at)).map(|l| l.line);
    let mut out: FxHashSet<DefId> = values.iter().copied().collect();
    let mut own = Own::default();
    for (d, def) in program.defs.present() {
        let hir::Def::Fn(f) = def else { continue };
        let file = f.span.file;
        if !files.contains(&file) {
            continue;
        }
        let body = Some(f.body.block.span).filter(|b| b.file == file && f.span.lo <= b.lo);
        let last = body.map_or(f.span.hi, |b| b.hi.max(f.span.hi));
        let (first, last) = (line(file, f.span.lo)?, line(file, last)?);
        own.insert(d, (file, (first, last)));
        let inner = match body {
            Some(b) => (line(file, b.lo)?, line(file, b.hi)?),
            None => (last, first),
        };
        for (_, at, within) in others.iter_mut().filter(|(of, ..)| *of == file) {
            if (first..=last).contains(at) {
                out.insert(d);
                *within |= inner.0 < *at && *at < inner.1;
            }
        }
        if places.contains(&f.span) {
            out.insert(d);
        }
    }
    // What stands on a line that is no function's alone may be moved with it.
    (others.iter().all(|(.., within)| *within)).then_some((out, own))
}

/// Of `lowered`, functions by number and what each is made of: those with code of `files` from outside their own
/// lines.
pub(super) fn guests(
    lowered: impl Iterator<Item = (u32, Option<DefId>)>,
    (files, own): (&[FileId], &Own),
    places: &Places,
) -> FxHashSet<u32> {
    let holds = places.of(files);
    let mut out = holds.clone();
    for (i, d) in lowered.filter(|(i, _)| holds.contains(i)) {
        let own = d.and_then(|d| own.get(&d));
        if let Some(&(of, lines)) = own {
            if (files.iter()).all(|&f| !places.beyond(i, f, if f == of { lines } else { (1, 0) })) {
                out.remove(&i);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A function whose code of the file is on its own lines stays; one with code from elsewhere, one of another file
    /// and one that is no function's of the program are lowered again.
    #[test]
    fn code_from_outside_a_function_is_lowered_with_its_file() {
        let (file, other) = (FileId(1), FileId(2));
        let (here, there) = (DefId(10), DefId(20));
        let mut places = Places::default();
        places.insert_from(0, vec![(1, 5, 8)]);
        places.insert_from(1, vec![(1, 2, 8)]);
        places.insert_from(2, vec![(1, 6, 6), (2, 1, 1)]);
        places.insert_from(3, vec![(1, 6, 6)]);
        places.insert_from(4, vec![(2, 6, 6)]);
        let own: Own = [(here, (file, (4, 9)))].into_iter().collect();
        let of = [Some(here), Some(here), Some(there), None, Some(there)];
        let again = |files: &[FileId]| {
            let found = guests((0..).zip(of), (files, &own), &places);
            let mut found: Vec<u32> = found.into_iter().collect();
            found.sort_unstable();
            found
        };
        assert_eq!(again(&[file]), [1, 2, 3]);
        assert_eq!(again(&[file, other]), [1, 2, 3, 4]);
    }
}
