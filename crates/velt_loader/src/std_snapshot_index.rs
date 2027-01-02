//! The snapshot file's index, read ([`open_index`]): its header and an entry per std file.

use std::fs::File;
use std::path::Path;

use velt_build_cache::Key;

use super::{Data, Entry, HashMap, MAGIC};

/// Which snapshot file is read: the toolchain's ([`Entry::shipped`]), or the cache's, with the
/// identity of the toolchain's snapshot this load has (its entries that point into another are
/// left out).
#[derive(Clone, Copy)]
pub(super) enum Source {
    Shipped,
    Cache(ShippedId),
}

/// A toolchain snapshot's identity: its size and its index's CRC-32. Each entry's CRC is checked
/// on every read too; this keeps entries that point into a reinstalled or rewritten toolchain
/// snapshot from being tried (each such read would fail its check and be read from disk, not
/// served from the toolchain's entry of the file).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct ShippedId {
    pub(super) size: u64,
    pub(super) crc: u32,
}

impl ShippedId {
    /// No toolchain snapshot: nothing points into it.
    pub(super) const NONE: ShippedId = ShippedId { size: 0, crc: 0 };
}

/// The file at `path`, its size, identity ([`ShippedId`]) and entries, when it is a snapshot of
/// compiler `compiler` whose index passes its check.
pub(super) fn open_index(
    path: &Path,
    compiler: &Key,
    source: Source,
) -> Option<(File, u64, ShippedId, HashMap<String, Entry>)> {
    let file = File::open(path).ok()?;
    let (crc, entries) = read_index(&file, compiler, source)?;
    let size = file.metadata().map_or(0, |m| m.len());
    Some((file, size, ShippedId { size, crc }, entries))
}

pub(super) fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
}

/// A little-endian reader over a byte slice.
struct Reader<'b> {
    bytes: &'b [u8],
}

impl<'b> Reader<'b> {
    fn take(&mut self, n: usize) -> Option<&'b [u8]> {
        if self.bytes.len() < n {
            return None;
        }
        let (head, rest) = self.bytes.split_at(n);
        self.bytes = rest;
        Some(head)
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    fn u128(&mut self) -> Option<u128> {
        Some(u128::from_le_bytes(self.take(16)?.try_into().ok()?))
    }
    fn bytes(&mut self) -> Option<&'b [u8]> {
        let n = self.u32()? as usize;
        self.take(n)
    }
}

/// The index's CRC-32 and the entries of snapshot file `file` (read as `source`), when it is
/// one of compiler `compiler` and its index passes its check. Offsets come out absolute.
fn read_index(
    file: &File,
    compiler: &Key,
    source: Source,
) -> Option<(u32, HashMap<String, Entry>)> {
    let shipped = matches!(source, Source::Shipped);
    let size = file.metadata().ok()?.len();
    let mut head = vec![0u8; 8 + 32 + 4 + velt_syntax::AST_FORMAT.len() + 4 + 8 + 4 + 8 + 4];
    read_at(file, &mut head, 0).ok()?;
    let mut r = Reader { bytes: &head };
    if r.take(8)? != MAGIC || r.take(32)? != compiler.0 || r.bytes()? != velt_syntax::AST_FORMAT {
        return None;
    }
    let count = r.u32()?;
    let len = r.u64()?;
    let crc = r.u32()?;
    let points_into = ShippedId {
        size: r.u64()?,
        crc: r.u32()?,
    };
    // Entries in the toolchain's snapshot are served only from the one they were written
    // against.
    let pointing_kept = match source {
        Source::Cache(id) => id != ShippedId::NONE && id == points_into,
        Source::Shipped => false,
    };
    // The header has no check of its own: lengths beyond the file are a damaged one.
    if len > size.saturating_sub(head.len() as u64) {
        return None;
    }
    let mut index = vec![0u8; usize::try_from(len).ok()?];
    read_at(file, &mut index, head.len() as u64).ok()?;
    if crc32fast::hash(&index) != crc {
        return None;
    }
    let base = head.len() as u64 + len;
    let mut r = Reader { bytes: &index };
    let mut out = HashMap::with_capacity_and_hasher(
        (count as usize).min(index.len() / 64),
        Default::default(),
    );
    for _ in 0..count {
        let rel = std::str::from_utf8(r.bytes()?).ok()?.to_string();
        let size = r.u64()?;
        let time = r.u128()?;
        let hash = std::str::from_utf8(r.bytes()?).ok()?.to_string();
        // A shipped file's key is the installed tree's, which the packaged one says nothing of.
        let plain_key = r.take(1)?[0] == 1 && !shipped;
        // In the toolchain's file: its own entries, and the cache's that point into it.
        let pointing = r.take(1)?[0] == 1;
        let at = r.u64()?;
        let (skel, src, ast) = (r.u32()?, r.u32()?, r.u32()?);
        let (skel_crc, crc) = (r.u32()?, r.u32()?);
        if pointing && !pointing_kept {
            continue;
        }
        let data = Data::InFile {
            at: if pointing { at } else { base + at },
            skel,
            src,
            ast,
            skel_crc,
            crc,
            shipped_file: shipped || pointing,
        };
        out.insert(
            rel,
            Entry {
                size,
                time,
                hash,
                plain_key,
                shipped,
                data,
            },
        );
    }
    // The count is in the header too: the index must hold exactly that many entries.
    r.bytes.is_empty().then_some((crc, out))
}

#[cfg(test)]
thread_local! {
    pub(super) static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Fill `buf` from `file` at offset `at`.
pub(super) fn read_at(file: &File, buf: &mut [u8], at: u64) -> std::io::Result<()> {
    #[cfg(test)]
    READS.with(|n| n.set(n.get() + 1));
    #[cfg(unix)]
    {
        std::os::unix::fs::FileExt::read_exact_at(file, buf, at)
    }
    #[cfg(windows)]
    {
        let mut done = 0;
        while done < buf.len() {
            let n =
                std::os::windows::fs::FileExt::seek_read(file, &mut buf[done..], at + done as u64)?;
            if n == 0 {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
            done += n;
        }
        Ok(())
    }
    #[cfg(not(any(unix, windows)))]
    {
        use std::io::{Read, Seek, SeekFrom};
        let mut f = file;
        f.seek(SeekFrom::Start(at))?;
        f.read_exact(buf)
    }
}
