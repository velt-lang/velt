//! The entries of a definition table put away: a kept check's, which hold what a large program takes
//! 50 MB for and of which a save reads a few hundred ([`DefTable::put_away`]). Written out they take a
//! sixth of it, and one is read back on its first use.
//!
//! [`DefTable::put_away`]: crate::ctx::DefTable::put_away

use velt_common::FileId;

use super::{Codec, Reader, Writer, DECODE_STACK};

/// Entries written one after another, each read back by itself.
pub(crate) struct Away {
    bytes: Box<[u8]>,
    /// Where each entry ends in `bytes`; one that ends where it starts isn't here.
    ends: Box<[u32]>,
    files: Box<[FileId]>,
}

impl Away {
    /// The `n` entries `get` has, but for those that don't read back: one nested deeper than a reader goes,
    /// or more than fit. `None` when somebody `waits`.
    pub(crate) fn of<'a, T: Codec + 'a>(
        n: usize,
        get: impl Fn(usize) -> Option<&'a T>,
        waits: &dyn Fn() -> bool,
    ) -> Option<Away> {
        let mut w = Writer::new();
        let mut ends = Vec::with_capacity(n);
        for i in 0..n {
            if waits() {
                return None;
            }
            let start = w.out.len();
            if let Some(x) = get(i) {
                x.enc(&mut w);
                let back = read::<T>(&w.out[start..], &w.file_list);
                debug_assert!(
                    back.as_ref()
                        .is_none_or(|b| super::content_of(b) == super::content_of(x)),
                    "ICE: entry {i} is another one when it is read back"
                );
                if back.is_none() || u32::try_from(w.out.len()).is_err() {
                    w.out.truncate(start);
                }
            }
            ends.push(w.out.len() as u32);
        }
        Some(Away {
            bytes: w.out.into(),
            ends: ends.into(),
            files: w.file_list.into(),
        })
    }

    fn range(&self, i: usize) -> std::ops::Range<usize> {
        let start = i.checked_sub(1).map_or(0, |i| self.ends[i]);
        start as usize..self.ends[i] as usize
    }

    /// Is entry `i` here?
    pub(crate) fn has(&self, i: usize) -> bool {
        !self.range(i).is_empty()
    }

    /// Entry `i`, which is here.
    pub(crate) fn read<T: Codec>(&self, i: usize) -> T {
        read(&self.bytes[self.range(i)], &self.files).expect("ICE: an entry put away is damaged")
    }
}

/// The value `bytes` are of, unless it is nested deeper than [`DECODE_STACK`] allows: the same for every
/// thread, so that what was read once is read again.
fn read<T: Codec>(bytes: &[u8], files: &[FileId]) -> Option<T> {
    let mut r = Reader {
        stack_floor: crate::stack_address().saturating_sub(DECODE_STACK),
        ..Reader::bare(bytes, files)
    };
    let x = T::dec(&mut r);
    r.done().then_some(x)
}
