//! The bytes of a unit on disk, mapped: its checksum reads them all once where the system keeps
//! them (reading the file copied 25 MB first), and the tables decode an entry on its first use.
//!
//! A unit is written under another name and renamed into place, and velt never writes into one that
//! is there, so a mapped one keeps its bytes when it is replaced or removed. (Windows refuses both
//! while it is mapped: the writer then keeps the file there is, which has the same key.) Another
//! program that writes into the file in place changes what a check running then reads, and one that
//! cuts it short stops that check with a signal.

use std::fs::File;
use std::path::Path;

/// A unit's bytes, made here, or those of its file.
pub(crate) enum Bytes {
    Owned(Vec<u8>),
    Mapped(memmap2::Mmap),
}

impl std::ops::Deref for Bytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            Bytes::Owned(b) => b,
            Bytes::Mapped(m) => m,
        }
    }
}

impl From<Vec<u8>> for Bytes {
    fn from(bytes: Vec<u8>) -> Bytes {
        Bytes::Owned(bytes)
    }
}

/// The bytes of the unit at `path`: read where the file can't be mapped.
pub(super) fn open(path: &Path) -> Option<Bytes> {
    let file = File::open(path).ok()?;
    // SAFETY: nothing of velt's writes into a unit's file once it is in place (the module's
    // comment), and its bytes are only read as bytes.
    match unsafe { memmap2::Mmap::map(&file) } {
        Ok(map) => Some(Bytes::Mapped(map)),
        Err(_) => Some(std::fs::read(path).ok()?.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_unit_s_file_is_mapped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.unit");
        assert!(open(&path).is_none());
        std::fs::write(&path, [1; 5000]).unwrap();
        let bytes = open(&path).unwrap();
        assert!(matches!(bytes, Bytes::Mapped(_)));
        assert_eq!(bytes[..], [1; 5000]);
        // An empty one, which some systems don't map.
        let empty = dir.path().join("b.unit");
        std::fs::write(&empty, []).unwrap();
        assert!(open(&empty).unwrap().is_empty());
    }

    /// A check goes on with the unit it has when another replaces or removes it.
    #[test]
    #[cfg(unix)]
    fn a_mapped_unit_keeps_its_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let (path, new) = (dir.path().join("a.unit"), dir.path().join("a.tmp"));
        std::fs::write(&path, [1; 9000]).unwrap();
        let first = open(&path).unwrap();
        std::fs::write(&new, [2; 100]).unwrap();
        std::fs::rename(&new, &path).unwrap();
        assert_eq!(first[..], [1; 9000]);
        let second = open(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!((first[8999], second[99]), (1, 2));
    }
}
