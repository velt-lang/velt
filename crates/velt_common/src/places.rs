//! A source map whose files have the ids they have in another: a program loaded again after other saves reads its
//! files in another order (a module of std's that an edit was the first to need came last), and code that was
//! compiled before names them by their ids.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::{FileId, SourceMap};

/// The ids kept for files that are still to come.
pub(crate) struct Places {
    /// By path, those of one path in order, and how many of them are taken.
    of: HashMap<PathBuf, (Vec<FileId>, usize)>,
    all: usize,
}

impl Places {
    /// The next id for a file `path`; `None` where it is a new one.
    pub(crate) fn take(&mut self, path: &Path) -> Option<FileId> {
        let (ids, taken) = self.of.get_mut(path)?;
        let id = *ids.get(*taken)?;
        *taken += 1;
        Some(id)
    }

    /// The files from `n` on are to come once more: how many the map keeps for that.
    pub(crate) fn again(&mut self, n: usize) -> usize {
        for (ids, taken) in self.of.values_mut() {
            *taken = ids.iter().filter(|id| (id.0 as usize) < n).count();
        }
        self.all.max(n)
    }
}

impl SourceMap {
    /// A map that gives each file it is given the id that a file of its path has in `other`, and others those after.
    /// Until then the one of `other` is there.
    pub fn as_in(other: &SourceMap) -> SourceMap {
        let mut map = SourceMap::new();
        let mut of: HashMap<PathBuf, (Vec<FileId>, usize)> = HashMap::new();
        for (_, file) in other.files() {
            let id = map.add_file(file);
            of.entry(file.path.clone()).or_default().0.push(id);
        }
        let all = map.files.len();
        map.places = Some(Places { of, all });
        map
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_has_the_id_it_had() {
        let mut first = SourceMap::new();
        for path in ["a", "b", "c", "b"] {
            first.add(path, "was");
        }
        let mut next = SourceMap::as_in(&first);
        let mut added = |path: &str| next.add(path, "is").0;
        assert_eq!(
            ["c", "new", "b", "a", "b", "b"].map(&mut added),
            [2, 4, 1, 0, 3, 5]
        );
        let text = |id: u32| next.get(FileId(id)).text().to_string();
        assert_eq!([0, 1, 2, 3, 4, 5].map(text), ["is"; 6]);
        // Loaded again, all but the first.
        next.truncate(1);
        assert_eq!(next.files().count(), 4);
        assert_eq!(next.add("b", "again").0, 1);
        assert_eq!(next.add("new", "again").0, 4);
    }
}
