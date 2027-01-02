//! Which functions have code from which files: what a save of a file lowers again besides the
//! file's own functions. Asked by file, as a program has tens of thousands of functions and a save
//! edits one file.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::FileId;

use crate::vir;

/// The first and the last line of a file that a function has code of: (file, first, last).
pub(in crate::lower) type InFile = (u32, u32, u32);

/// The files of each function's code, and the functions of each file.
#[derive(Default)]
pub(super) struct Places {
    files: FxHashMap<u32, Vec<InFile>>,
    functions: FxHashMap<u32, FxHashSet<u32>>,
}

impl Places {
    /// The function numbered `i` is `f` now.
    pub(super) fn insert(&mut self, i: u32, f: &vir::Function) {
        self.insert_from(i, files_of(f));
    }

    /// [`Self::insert`] of a function with code from the files `now`.
    pub(super) fn insert_from(&mut self, i: u32, now: Vec<InFile>) {
        let before = self.files.insert(i, now.clone()).unwrap_or_default();
        let has = |all: &[InFile], file: u32| all.iter().any(|(f, ..)| *f == file);
        for (file, ..) in before.iter().filter(|(file, ..)| !has(&now, *file)) {
            if let Some(functions) = self.functions.get_mut(file) {
                functions.remove(&i);
            }
        }
        for (file, ..) in now.into_iter().filter(|(file, ..)| !has(&before, *file)) {
            self.functions.entry(file).or_default().insert(i);
        }
    }

    /// The functions with code from one of `files`.
    pub(super) fn of(&self, files: &[FileId]) -> FxHashSet<u32> {
        (files.iter().filter_map(|f| self.functions.get(&f.0)))
            .flatten()
            .copied()
            .collect()
    }

    /// Has the function numbered `i` code of `file` from outside the lines `own`?
    pub(super) fn beyond(&self, i: u32, file: FileId, own: (u32, u32)) -> bool {
        (self.files.get(&i).into_iter().flatten())
            .any(|&(f, first, last)| f == file.0 && (first < own.0 || own.1 < last))
    }
}

/// The files the statements of `f` are from: its own, and that of a value evaluated where it is
/// used (`export const on = { a: () => 1 }`, a default).
pub(in crate::lower) fn files_of(f: &vir::Function) -> Vec<InFile> {
    let mut files: Vec<InFile> = vec![];
    for l in f.locs.iter().flatten().flatten() {
        match files.iter_mut().find(|(file, ..)| *file == l.file) {
            Some((_, first, last)) => (*first, *last) = ((*first).min(l.line), (*last).max(l.line)),
            None => files.push((l.file, l.line, l.line)),
        }
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from(files: &[u32]) -> vir::Function {
        let mut f = vir::Function::new("f".into(), vec![], vir::Ty::Unit, vir::Linkage::Internal);
        let loc = |&file: &u32| {
            Some(vir::SrcLoc {
                file,
                line: 1,
                col: 1,
            })
        };
        f.locs = vec![files.iter().map(loc).collect()];
        f
    }

    #[test]
    fn a_function_is_found_by_the_files_it_has_code_of_now() {
        let mut places = Places::default();
        places.insert(0, &from(&[1, 2, 1]));
        places.insert(1, &from(&[2]));
        places.insert(2, &from(&[]));
        let of = |places: &Places, files: &[u32]| {
            let files: Vec<FileId> = files.iter().map(|&f| FileId(f)).collect();
            let mut found: Vec<u32> = places.of(&files).into_iter().collect();
            found.sort_unstable();
            found
        };
        assert_eq!(of(&places, &[1]), [0]);
        assert_eq!(of(&places, &[2]), [0, 1]);
        assert!(of(&places, &[3]).is_empty());
        // Lowered again, it has code of another file and none of one it had.
        places.insert(0, &from(&[1, 3]));
        assert_eq!(of(&places, &[2]), [1]);
        assert_eq!(of(&places, &[1, 3]), [0]);
    }

    /// A default's value stands in the function that calls, a constant's in those that read it.
    #[test]
    fn code_from_outside_a_function_s_own_lines_is_told() {
        let mut f = from(&[1, 1, 2]);
        f.locs[0][1].as_mut().expect("a place").line = 7;
        let mut places = Places::default();
        places.insert(0, &f);
        assert!(!places.beyond(0, FileId(1), (1, 7)));
        assert!(places.beyond(0, FileId(1), (2, 7)));
        assert!(places.beyond(0, FileId(1), (1, 6)));
        assert!(!places.beyond(0, FileId(3), (5, 5)));
    }
}
