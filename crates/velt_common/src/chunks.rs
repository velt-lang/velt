//! Lists of byte strings and numbers written one after another, for another process of the same
//! executable: each byte string after its length. What is cut or isn't one reads as `None`.

/// Appends `bytes` after their length.
pub fn put(out: &mut Vec<u8>, bytes: &[u8]) {
    number(out, bytes.len() as u64);
    out.extend(bytes);
}

/// Appends `n`.
pub fn number(out: &mut Vec<u8>, n: u64) {
    out.extend(n.to_le_bytes());
}

/// What was written, read in the same order.
pub struct Chunks<'a>(pub &'a [u8]);

impl<'a> Chunks<'a> {
    pub fn number(&mut self) -> Option<u64> {
        let (n, rest) = self.0.split_first_chunk::<8>()?;
        self.0 = rest;
        Some(u64::from_le_bytes(*n))
    }

    pub fn bytes(&mut self) -> Option<&'a [u8]> {
        let n = usize::try_from(self.number()?).ok()?;
        let (bytes, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(bytes)
    }

    pub fn text(&mut self) -> Option<String> {
        String::from_utf8(self.bytes()?.to_vec()).ok()
    }

    /// As many as were counted before them, each by `one`.
    pub fn list<T>(&mut self, mut one: impl FnMut(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let n = self.number()?;
        // (Not reserved: a count may be anything.)
        (0..n).map(|_| one(self)).collect()
    }
}

/// Appends how many `items` there are, and each by `one`.
pub fn list<T>(
    out: &mut Vec<u8>,
    items: impl ExactSizeIterator<Item = T>,
    mut one: impl FnMut(&mut Vec<u8>, T),
) {
    number(out, items.len() as u64);
    items.for_each(|item| one(out, item));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_is_read_and_a_part_of_it_is_nothing() {
        let mut out = vec![];
        put(&mut out, b"a\n\t");
        number(&mut out, u64::MAX);
        list(&mut out, ["x", ""].iter(), |out, s| put(out, s.as_bytes()));
        let read = |bytes: &[u8]| {
            let mut c = Chunks(bytes);
            Some((
                c.text()?,
                c.number()?,
                c.list(Chunks::text)?,
                c.0.is_empty(),
            ))
        };
        let whole = ("a\n\t".into(), u64::MAX, vec!["x".into(), "".into()], true);
        assert_eq!(read(&out), Some(whole));
        for n in 0..out.len() {
            assert_eq!(read(&out[..n]), None, "{n}");
        }
        let mut many = vec![];
        number(&mut many, u64::MAX);
        assert_eq!(Chunks(&many).bytes(), None);
        assert_eq!(Chunks(&many).list(Chunks::number), None);
    }
}
