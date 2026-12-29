//! A std file's text read from std's snapshot on its first use
//! ([`StdSnapshot::deferred_unparsed`]): of the thousand std files a check by units has stubs of,
//! the few whose text is shown (a diagnostic's location, lowering's line tables).

use std::fs::File;
use std::path::Path;
use std::sync::Arc;

use velt_common::DeferredRead;

use super::{Data, StdSnapshot};

impl StdSnapshot {
    /// The open snapshot file an entry's data is in, and its size.
    pub(super) fn file_of(&self, shipped_file: bool) -> Option<(&Arc<File>, u64)> {
        match shipped_file {
            true => self.shipped.as_ref().map(|(f, n)| (f, *n)),
            false => Some((self.file.as_ref()?, self.file_size)),
        }
    }

    /// What reads the text of std file `path` from the snapshot on its first use, when the
    /// cache's own entry for it is of the file as it is on disk (same size and time): noted as
    /// read for the build stamp now, as [`Self::read_unparsed`] notes it. `None` for a file it
    /// lacks, that changed, or a toolchain's entry (compared by the file's bytes, so read now).
    ///
    /// The read fails when the file's size or time is no longer the entry's (std edited during
    /// the build): its text is then not the one the check saw. A snapshot whose bytes fail their
    /// check is read past: the file's own text is taken while it is the entry's (same hash).
    ///
    /// With its size and time `listed`, the caller noted the file.
    pub(crate) fn deferred_unparsed(
        &self,
        path: &Path,
        listed: Option<(u64, u128)>,
    ) -> Option<DeferredRead> {
        let rel = self.rel(path)?;
        let entry = self.entries.get(&rel).filter(|e| !e.shipped)?;
        let Data::InFile {
            at,
            skel,
            src,
            skel_crc,
            shipped_file,
            ..
        } = entry.data
        else {
            return None;
        };
        let stat = (entry.size, entry.time);
        let now = listed.or_else(|| vpm::steady::stat(path))?;
        if now != stat {
            return None;
        }
        let (file, file_size) = self.file_of(shipped_file)?;
        let file = file.clone();
        if listed.is_none() {
            let settled = Some(now).filter(|&(_, time)| vpm::probe::is_settled(time));
            vpm::probe::note_read(path, settled, entry.hash.clone());
        }
        self.served_paths.borrow_mut().insert(rel);
        self.hits.set(self.hits.get() + 1);
        let (path, hash) = (path.to_path_buf(), entry.hash.clone());
        Some(Box::new(move || {
            let changed = || CHANGED.to_string();
            if vpm::probe::stat(&path) != Some(stat) {
                return Err(changed());
            }
            let pair = (at, skel, src, skel_crc);
            if let Some(text) =
                read_pair(&file, file_size, pair).and_then(|(_, src)| String::from_utf8(src).ok())
            {
                return Ok(text);
            }
            // The snapshot's copy is damaged: the file's, as long as it is what the check saw.
            let text =
                std::fs::read_to_string(&path).map_err(|e| format!("cannot read it: {e}"))?;
            match vpm::probe::content_hash(text.as_bytes()) == hash {
                true => Ok(text),
                false => Err(changed()),
            }
        }))
    }
}

/// Why a deferred read failed when the file is no longer what the check saw (a diagnostic at the
/// file).
pub(crate) const CHANGED: &str = "the file changed while the program was checked: check it again";

/// Two parts of an entry's data that follow each other in `file` (of `file_size` bytes):
/// `(at, first's length, second's length, the CRC-32 of both)`; `None` when they cannot be read
/// or fail their check.
pub(super) fn read_pair(
    file: &File,
    file_size: u64,
    (at, first, second, crc): (u64, u32, u32, u32),
) -> Option<(Vec<u8>, Vec<u8>)> {
    let end = at.checked_add(u64::from(first) + u64::from(second))?;
    if end > file_size {
        return None;
    }
    // The two parts touch. Ask the file system once, without reading the unused
    // part of this entry or any of the next one.
    let len = usize::try_from(end - at).ok()?;
    let mut head = vec![0u8; len];
    super::index::read_at(file, &mut head, at).ok()?;
    if crc32fast::hash(&head) != crc {
        return None;
    }
    let rest = head.split_off(first as usize);
    // A source followed by its parse stays in the source map long after the parse
    // has been decoded. Don't keep the space of the parse with it.
    head.shrink_to_fit();
    Some((head, rest))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use velt_build_cache::{Cache, Key};
    use velt_common::SourceMap;

    use super::super::tests::{std_root, write_back, A, B};
    use crate::{load_program, LoadOptions, Loaded, StdAstCache};

    #[test]
    fn both_parts_of_a_snapshot_entry_take_one_read() {
        use super::super::index::READS;
        use std::io::Write;

        let mut file = tempfile::tempfile().unwrap();
        file.write_all(b"__abcde_").unwrap();
        let pair = (2, 2, 3, crc32fast::hash(b"abcde"));
        READS.with(|n| n.set(0));
        let (left, right) = super::read_pair(&file, 8, pair).unwrap();
        assert_eq!(left, b"ab");
        assert_eq!(right, b"cde");
        assert!(super::read_pair(&file, 6, pair).is_none());
        assert_eq!(READS.with(|n| n.get()), 1);
        assert!(super::read_pair(&file, 8, (2, 2, 3, pair.3 ^ 1)).is_none());
    }

    /// A load of an empty program over std root `std` with its snapshot kept open.
    fn load_open(std: &Path, cache: &Cache) -> Loaded {
        let opts = LoadOptions {
            std_root: Some(std.to_path_buf()),
            root_source: Some("function main() { core(); }\n".into()),
            std_ast_cache: Some(StdAstCache {
                cache,
                compiler: Key([1; 32]),
                version: Key([1; 32]),
            }),
            ..Default::default()
        };
        let (mut sm, mut diags) = (SourceMap::default(), vec![]);
        let loaded = load_program(&mut sm, &std.join("main.velt"), opts, &mut diags).unwrap();
        assert!(diags.is_empty(), "{diags:?}");
        loaded
    }

    /// The snapshot file of the cache at `cache`.
    fn snapshot_file(cache: &Path) -> std::path::PathBuf {
        let own = Cache::new(cache, u64::MAX).own_dir(super::super::KIND);
        (std::fs::read_dir(&own).unwrap().flatten())
            .map(|e| e.path())
            .find(|p| !p.file_name().unwrap().to_string_lossy().starts_with('.'))
            .expect("a snapshot")
    }

    #[test]
    fn a_deferred_read_gives_the_text_the_snapshot_holds() {
        let (std, dir) = (std_root(A), tempfile::tempdir().unwrap());
        let cache = Cache::new(dir.path(), u64::MAX);
        drop(load_open(std.path(), &cache));
        let file = std.path().join("prelude/core.velt");
        let loaded = load_open(std.path(), &cache);
        let read = loaded
            .state
            .deferred_std_unparsed(&file, None)
            .expect("a deferred read");
        assert_eq!(read().as_deref(), Ok(A));
        assert_eq!(read().as_deref(), Ok(A), "read again");
        // A file the snapshot lacks has none.
        let none = std.path().join("prelude/none.velt");
        assert!(loaded.state.deferred_std_unparsed(&none, None).is_none());
    }

    /// std edited after the check saw it: the read fails, whether or not its size changed; a
    /// file already changed when the stub is made has no deferred read (read now).
    #[test]
    fn a_deferred_read_of_a_file_edited_since_fails() {
        for (edit, secs) in [(B, 30), (A, 20), ("export function core() {}\n", 30)] {
            let (std, dir) = (std_root(A), tempfile::tempdir().unwrap());
            let cache = Cache::new(dir.path(), u64::MAX);
            drop(load_open(std.path(), &cache));
            let file = std.path().join("prelude/core.velt");
            let loaded = load_open(std.path(), &cache);
            let read = loaded
                .state
                .deferred_std_unparsed(&file, None)
                .expect("a deferred read");
            write_back(&file, edit, secs);
            let err = read().expect_err("edited");
            assert!(err == super::CHANGED, "{err}");
            assert!(loaded.state.deferred_std_unparsed(&file, None).is_none());
        }
    }

    /// The snapshot's bytes damaged after the stub was made: the file's own text while it is the
    /// entry's, and a failed read when it is not (edited, its size and time put back), never a
    /// wrong text.
    #[test]
    fn a_deferred_read_of_a_damaged_snapshot_reads_the_file() {
        let (std, dir) = (std_root(A), tempfile::tempdir().unwrap());
        let cache = Cache::new(dir.path(), u64::MAX);
        drop(load_open(std.path(), &cache));
        let snap = snapshot_file(dir.path());
        let good = std::fs::read(&snap).unwrap();
        let file = std.path().join("prelude/core.velt");
        let loaded = load_open(std.path(), &cache);
        let read = loaded
            .state
            .deferred_std_unparsed(&file, None)
            .expect("a deferred read");
        let time = std::fs::metadata(&file).unwrap().modified().unwrap();
        let mut failed = 0;
        for edited in [false, true] {
            if edited {
                std::fs::write(&file, B).unwrap();
                let f = std::fs::File::options().write(true).open(&file).unwrap();
                f.set_modified(time).unwrap();
            }
            // Each byte damaged in turn, written in place as the open file sees it.
            for at in (0..good.len()).step_by(3) {
                let mut bad = good.clone();
                bad[at] ^= 0x5a;
                std::fs::write(&snap, &bad).unwrap();
                match read() {
                    Ok(text) => assert_eq!(text, A, "byte {at}, edited {edited}"),
                    Err(e) => {
                        assert!(edited, "byte {at}: {e}");
                        assert!(e == super::CHANGED, "{e}");
                        failed += 1;
                    }
                }
            }
        }
        assert!(failed > 0, "a damaged source of an edited file fails");
    }
}
