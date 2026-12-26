//! A value of a unit that its reader decodes on first use ([`LazyValue`], #2943), as
//! `DefTable` does for its entries: a check that never reads it doesn't pay for it.
//!
//! Encoding: the byte size of the value (8 bytes, so a reader skips it), then the value.

use std::cell::OnceCell;
use std::rc::Rc;

use super::{Codec, Reader, Src, Writer};

/// A `T` decoded from its unit's bytes on the first [`LazyValue::get`].
pub(crate) struct LazyValue<T> {
    value: OnceCell<T>,
    /// The unit and where the value's bytes are in it, while not decoded.
    at: Option<(Rc<Src>, std::ops::Range<usize>)>,
}

impl<T: Codec + Default> LazyValue<T> {
    /// `value`, decoded.
    pub(crate) fn ready(value: T) -> Self {
        LazyValue {
            value: OnceCell::from(value),
            at: None,
        }
    }

    /// The value, decoded on the first call. Bytes that don't decode give the decoder's
    /// stand-in and mark the unit damaged ([`Src::damaged`]), never a panic.
    pub(crate) fn get(&self) -> &T {
        self.value.get_or_init(|| match &self.at {
            Some((src, range)) => {
                let mut r = src.reader(range.clone());
                let x = T::dec(&mut r);
                if !r.done() {
                    src.mark_damaged();
                }
                x
            }
            None => T::default(),
        })
    }
}

impl<T> LazyValue<T> {
    /// Whether the value is decoded (or was never a unit's).
    #[cfg(test)]
    pub(crate) fn decoded(&self) -> bool {
        self.value.get().is_some()
    }
}

impl<T: Codec + Default> Default for LazyValue<T> {
    fn default() -> Self {
        LazyValue::ready(T::default())
    }
}

impl<T: Codec + Default + Clone> Clone for LazyValue<T> {
    fn clone(&self) -> Self {
        match (self.value.get(), &self.at) {
            (None, Some(at)) => LazyValue {
                value: OnceCell::new(),
                at: Some(at.clone()),
            },
            _ => LazyValue::ready(self.get().clone()),
        }
    }
}

impl<T: Codec + Default> Codec for LazyValue<T> {
    fn enc(&self, w: &mut Writer) {
        let at = w.out.len();
        w.out.extend_from_slice(&[0; 8]);
        let start = w.out.len();
        self.get().enc(w);
        let size = (w.out.len() - start) as u64;
        w.out[at..at + 8].copy_from_slice(&size.to_le_bytes());
    }

    fn dec(r: &mut Reader) -> Self {
        let size = u64::from_le_bytes(r.take(8).try_into().unwrap_or([0; 8]));
        let size = usize::try_from(size).unwrap_or(usize::MAX);
        let start = r.pos();
        match r.src.clone() {
            Some(src) => {
                r.take(size);
                if r.failed() {
                    return LazyValue::default();
                }
                LazyValue {
                    value: OnceCell::new(),
                    at: Some((src, start..start + size)),
                }
            }
            None => {
                let x = T::dec(r);
                if r.pos() != start.saturating_add(size) {
                    r.fail_damaged();
                }
                LazyValue::ready(x)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::super::Arena;
    use super::*;
    use crate::units::disk::bytes::Bytes;

    fn value() -> Vec<String> {
        (0..40).map(|i| "y".repeat(i)).collect()
    }

    /// `v` then `7`, encoded: the unit's bytes and files.
    fn encoded(v: &LazyValue<Vec<String>>) -> (Rc<Bytes>, Rc<Vec<velt_common::FileId>>) {
        let mut w = Writer::new();
        v.enc(&mut w);
        7u32.enc(&mut w);
        let (bytes, files) = w.finish();
        (Rc::new(bytes.into()), Rc::new(files))
    }

    #[test]
    fn a_value_decoded_whole_comes_back_as_it_was() {
        let (bytes, files) = encoded(&LazyValue::ready(value()));
        let mut r = Reader::new(&bytes, &files);
        let back: LazyValue<Vec<String>> = Codec::dec(&mut r);
        assert_eq!(u32::dec(&mut r), 7, "what follows is read after it");
        assert!(r.done());
        assert!(back.at.is_none(), "decoded in place");
        assert_eq!(back.get(), &value());
    }

    #[test]
    fn a_unit_s_value_decodes_when_it_is_first_read() {
        let (bytes, files) = encoded(&LazyValue::ready(value()));
        let arena = Arena::default();
        // SAFETY: what is decoded is dropped in this function, before `arena`.
        let mut r = unsafe { Reader::over_unit(&bytes, 0, &files, &arena) };
        let back: LazyValue<Vec<String>> = Codec::dec(&mut r);
        assert_eq!(u32::dec(&mut r), 7, "what follows is read after it");
        assert!(r.done());
        assert!(back.value.get().is_none(), "nothing is decoded yet");
        let copy = back.clone();
        assert!(copy.value.get().is_none(), "a copy is not decoded either");
        assert_eq!(back.get(), &value());
        assert_eq!(copy.get(), &value());
        // Encoded again, it is the same bytes.
        assert_eq!(encoded(&back).0[..], bytes[..]);
        assert!(!r.src.as_ref().expect("a unit's reader").damaged());
    }

    #[test]
    fn a_damaged_value_marks_its_unit_damaged() {
        let (bytes, files) = encoded(&LazyValue::ready(value()));
        let arena = Arena::default();
        // The size says one byte less than the value has: its decoder runs out of bytes. The
        // size is the first thing after the frame an empty encoding has (no fragments).
        let mut bad = bytes.to_vec();
        let h = Writer::new().finish().0.len();
        let size = u64::from_le_bytes(bad[h..h + 8].try_into().expect("8 bytes"));
        bad[h..h + 8].copy_from_slice(&(size - 1).to_le_bytes());
        let bad = Rc::new(bad.into());
        // SAFETY: as above.
        let mut r = unsafe { Reader::over_unit(&bad, 0, &files, &arena) };
        let back: LazyValue<Vec<String>> = Codec::dec(&mut r);
        let src = r.src.clone().expect("a unit's reader");
        let _ = back.get();
        assert!(src.damaged(), "a value that doesn't decode marks the unit");
        // Cut short, the reader fails.
        for cut in [1, h + 4, bytes.len() / 2] {
            let part = Rc::new(bytes[..cut].to_vec().into());
            // SAFETY: as above.
            let mut r = unsafe { Reader::over_unit(&part, 0, &files, &arena) };
            let _: LazyValue<Vec<String>> = Codec::dec(&mut r);
            assert!(!r.done(), "cut at {cut}");
        }
    }
}
