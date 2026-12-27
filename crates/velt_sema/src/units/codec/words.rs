//! Numbers of a unit that its reader takes from the unit's bytes as they are asked for ([`Words`],
//! #7066): a list with an entry per definition of std costs a check nothing to load, and each
//! question one read.
//!
//! Encoding: how many there are, then each in four bytes, little-endian.

use std::rc::Rc;

use super::{Codec, Reader, Src, Writer};

/// A list of numbers, its own or a unit's.
#[derive(Clone, Default)]
pub(crate) struct Words {
    own: Vec<u32>,
    /// The unit whose they are, where they start in its bytes and how many there are.
    at: Option<(Rc<Src>, usize, usize)>,
}

impl Words {
    pub(crate) fn len(&self) -> usize {
        self.at.as_ref().map_or(self.own.len(), |a| a.2)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Number `i`; `None` past the end.
    #[inline]
    pub(crate) fn get(&self, i: usize) -> Option<u32> {
        match &self.at {
            None => self.own.get(i).copied(),
            Some((src, start, n)) => (i < *n).then(|| word(&src.bytes, *start, i)),
        }
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = u32> + '_ {
        (0..self.len()).filter_map(|i| self.get(i))
    }
}

impl From<Vec<u32>> for Words {
    fn from(own: Vec<u32>) -> Words {
        Words { own, at: None }
    }
}

impl FromIterator<u32> for Words {
    fn from_iter<I: IntoIterator<Item = u32>>(all: I) -> Words {
        all.into_iter().collect::<Vec<u32>>().into()
    }
}

/// Number `i` of those that start at `start` in `bytes`; 0 where there are no bytes.
#[inline]
pub(crate) fn word(bytes: &[u8], start: usize, i: usize) -> u32 {
    (bytes.get(start + i * 4..))
        .and_then(|b| b.first_chunk::<4>())
        .map_or(0, |b| u32::from_le_bytes(*b))
}

/// Writes `all` as [`word`] reads them.
pub(crate) fn put(w: &mut Writer, all: impl Iterator<Item = u32>) {
    for x in all {
        w.out.extend_from_slice(&x.to_le_bytes());
    }
}

impl Codec for Words {
    fn enc(&self, w: &mut Writer) {
        w.uint(self.len() as u64);
        put(w, self.iter());
    }

    fn dec(r: &mut Reader) -> Self {
        let n = r.len();
        let start = r.pos();
        let src = r.src.clone();
        let bytes = r.take(n.saturating_mul(4));
        let own: Vec<u32> = match &src {
            Some(_) => vec![],
            None => (0..bytes.len() / 4).map(|i| word(bytes, 0, i)).collect(),
        };
        match src.filter(|_| !r.failed()) {
            Some(src) => Words {
                own: vec![],
                at: Some((src, start, n)),
            },
            None => own.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::Arena;
    use super::*;

    #[test]
    fn a_unit_s_numbers_are_read_from_its_bytes() {
        let all: Words = [7u32, 0, u32::MAX, 1 << 20].into_iter().collect();
        let mut w = Writer::new();
        all.enc(&mut w);
        9u32.enc(&mut w);
        let (bytes, files) = w.finish();
        let mut r = Reader::new(&bytes, &files);
        let whole = Words::dec(&mut r);
        assert_eq!(u32::dec(&mut r), 9, "what follows is read after it");
        let (bytes, files) = (Rc::new(bytes.into()), Rc::new(files));
        let arena = Arena::default();
        // SAFETY: what is decoded is dropped in this function, before `arena`.
        let mut r = unsafe { Reader::over_unit(&bytes, 0, &files, &arena) };
        let of_unit = Words::dec(&mut r);
        assert_eq!(u32::dec(&mut r), 9, "what follows is read after it");
        assert!(
            of_unit.at.is_some() && of_unit.own.is_empty(),
            "none is copied"
        );
        for back in [&whole, &of_unit] {
            assert!(back.iter().eq(all.iter()));
            assert_eq!((back.len(), back.get(4)), (4, None));
        }
        let short = Rc::new(bytes[..bytes.len() - 6].to_vec().into());
        // SAFETY: as above.
        let mut r = unsafe { Reader::over_unit(&short, 0, &files, &arena) };
        assert!(
            Words::dec(&mut r).is_empty() && r.failed(),
            "a cut list fails"
        );
    }
}
