//! The bytes of a book (rows.rs): texts, rows that name them and each other, what functions
//! asked and told, and the functions. One buffer of words, read where it lies: a program looks at
//! few of the functions a book has.

use std::hash::{Hash as _, Hasher as _};

use rustc_hash::FxHashMap;

/// Counts of the parts, in their order.
const PARTS: usize = 7;
/// The words of a function.
const FUNCTION: usize = 8;

/// A part of a question: a tag, and numbers of the book's texts and other rows by the tag.
pub(in crate::lower) type Row = Box<[u32]>;

/// What functions asked and told, spelled for other programs.
#[derive(Clone, Debug, Default)]
pub(in crate::lower) struct Book {
    words: Vec<u32>,
    text: String,
    /// Where each part starts in `words`: the ends of the texts, the ends of the rows, the rows,
    /// the questions, what was told, the functions, their lists.
    parts: [usize; PARTS],
    counts: [usize; PARTS],
}

/// A question: what was asked (a text), about what (a row), and a print of the answer.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(in crate::lower) struct Asked {
    pub what: u32,
    pub of: u32,
    pub is: u64,
}

/// A function of a book.
#[derive(Clone, Copy)]
pub(in crate::lower) struct BookFn {
    /// What it is built for (works.rs), a row.
    pub work: u32,
    /// A print of that, to find it by.
    pub print: u64,
    pub symbol: u32,
    asked: (u32, u32),
    told: (u32, u32),
}

impl Book {
    fn part(&self, part: usize, at: usize, n: usize) -> Option<&[u32]> {
        if at.checked_add(n)? > self.counts[part] {
            return None;
        }
        let from = self.parts[part] + at;
        self.words.get(from..from + n)
    }

    /// Text or row `i` of `part`, by the ends before and at it.
    fn range(&self, part: usize, i: u32) -> Option<(usize, usize)> {
        let i = i as usize;
        let from = match i {
            0 => 0,
            _ => self.part(part, i - 1, 1)?[0],
        };
        Some((from as usize, self.part(part, i, 1)?[0] as usize))
    }

    pub(in crate::lower) fn text(&self, i: u32) -> Option<&str> {
        let (from, to) = self.range(0, i)?;
        self.text.get(from..to)
    }

    pub(in crate::lower) fn row(&self, i: u32) -> Option<&[u32]> {
        let (from, to) = self.range(1, i)?;
        self.part(2, from, to.checked_sub(from)?)
    }

    pub(in crate::lower) fn rows(&self) -> usize {
        self.counts[1]
    }

    /// Question `i`.
    pub(in crate::lower) fn asked(&self, i: u32) -> Option<Asked> {
        let &[what, of, lo, hi] = self.part(3, i as usize * 4, 4)? else {
            return None;
        };
        let is = u64::from(lo) | u64::from(hi) << 32;
        Some(Asked { what, of, is })
    }

    /// Fact `i` that was told: which (a text), about what (a row).
    pub(in crate::lower) fn told(&self, i: u32) -> Option<(u32, u32)> {
        let &[what, of] = self.part(4, i as usize * 2, 2)? else {
            return None;
        };
        Some((what, of))
    }

    /// How many functions it has.
    pub(in crate::lower) fn len(&self) -> usize {
        self.counts[5] / FUNCTION
    }

    pub(in crate::lower) fn function(&self, i: usize) -> Option<BookFn> {
        let &[work, lo, hi, symbol, a, b, c, d] = self.part(5, i * FUNCTION, FUNCTION)? else {
            return None;
        };
        Some(BookFn {
            work,
            print: u64::from(lo) | u64::from(hi) << 32,
            symbol,
            asked: (a, b),
            told: (c, d),
        })
    }

    /// The symbol of function `i`.
    pub(in crate::lower) fn symbol(&self, i: usize) -> &str {
        let symbol = self.function(i).and_then(|f| self.text(f.symbol));
        symbol.unwrap_or_default()
    }

    /// The questions of `f`, by number.
    pub(in crate::lower) fn asked_by(&self, f: BookFn) -> Option<&[u32]> {
        let (from, to) = f.asked;
        self.part(6, from as usize, to.checked_sub(from)? as usize)
    }

    /// What `f` told, by number.
    pub(in crate::lower) fn told_by(&self, f: BookFn) -> Option<&[u32]> {
        let (from, to) = f.told;
        self.part(6, from as usize, to.checked_sub(from)? as usize)
    }

    pub(in crate::lower) fn to_bytes(&self) -> Vec<u8> {
        let mut out = vec![];
        let mut put = |n: usize| out.extend((n as u32).to_le_bytes());
        put(self.text.len());
        self.counts.iter().for_each(|n| put(*n));
        self.words.iter().for_each(|n| put(*n as usize));
        out.extend(self.text.as_bytes());
        out.extend(check_of(&out).to_le_bytes());
        out
    }

    /// [`Self::to_bytes`] read back; `None` when they are no book, or not all of one.
    pub(in crate::lower) fn from_bytes(bytes: &[u8]) -> Option<Book> {
        let (bytes, check) = bytes.split_last_chunk::<8>()?;
        if check_of(bytes) != u64::from_le_bytes(*check) {
            return None;
        }
        let word = |i: usize| -> Option<usize> {
            let b = bytes.get(i * 4..i * 4 + 4)?;
            Some(u32::from_le_bytes(b.try_into().ok()?) as usize)
        };
        let text = word(0)?;
        let (mut counts, mut parts) = ([0; PARTS], [0; PARTS]);
        let mut n: usize = 0;
        for (i, (count, part)) in counts.iter_mut().zip(&mut parts).enumerate() {
            *part = n;
            *count = word(1 + i)?;
            n = n.checked_add(*count)?;
        }
        let from = (1 + PARTS) * 4;
        let to = from.checked_add(n.checked_mul(4)?)?;
        let words = bytes.get(from..to)?.as_chunks::<4>().0;
        if bytes.len() != to.checked_add(text)? {
            return None;
        }
        Some(Book {
            words: words.iter().map(|w| u32::from_le_bytes(*w)).collect(),
            text: std::str::from_utf8(bytes.get(to..)?).ok()?.to_string(),
            parts,
            counts,
        })
    }
}

/// Tells bytes a disk damaged from those that were written.
fn check_of(bytes: &[u8]) -> u64 {
    let mut h = rustc_hash::FxHasher::default();
    bytes.hash(&mut h);
    h.finish()
}

/// Numbers of different things, each once.
struct Once<T>(FxHashMap<T, u32>);

impl<T> Default for Once<T> {
    fn default() -> Self {
        Once(FxHashMap::default())
    }
}

impl<T: std::hash::Hash + Eq> Once<T> {
    /// The number of `t`; `add` stores it when it is new.
    fn number(&mut self, t: T, add: impl FnOnce(&T)) -> u32 {
        let n = self.0.len() as u32;
        match self.0.entry(t) {
            std::collections::hash_map::Entry::Occupied(e) => *e.get(),
            std::collections::hash_map::Entry::Vacant(e) => {
                add(e.key());
                *e.insert(n)
            }
        }
    }
}

/// What makes a [`Book`].
#[derive(Default)]
pub(in crate::lower) struct Maker {
    text: String,
    parts: [Vec<u32>; PARTS],
    texts: Once<String>,
    rows: Once<Row>,
    asked: Once<Asked>,
    told: Once<(u32, u32)>,
}

impl Maker {
    pub(in crate::lower) fn text(&mut self, t: &str) -> u32 {
        if let Some(&i) = self.texts.0.get(t) {
            return i;
        }
        let (text, ends) = (&mut self.text, &mut self.parts[0]);
        self.texts.number(t.to_string(), |t| {
            text.push_str(t);
            ends.push(text.len() as u32);
        })
    }

    pub(in crate::lower) fn row(&mut self, r: Vec<u32>) -> u32 {
        let [_, ends, rows, ..] = &mut self.parts;
        self.rows.number(r.into_boxed_slice(), |r| {
            rows.extend(r);
            ends.push(rows.len() as u32);
        })
    }

    pub(in crate::lower) fn asked(&mut self, a: Asked) -> u32 {
        let part = &mut self.parts[3];
        self.asked.number(a, |a| {
            part.extend([a.what, a.of, a.is as u32, (a.is >> 32) as u32]);
        })
    }

    pub(in crate::lower) fn told(&mut self, what: u32, of: u32) -> u32 {
        let part = &mut self.parts[4];
        self.told.number((what, of), |t| part.extend([t.0, t.1]))
    }

    /// The function of `work` with what it asked and told, each by number and sorted.
    pub(in crate::lower) fn function(
        &mut self,
        (work, print): (u32, u64),
        symbol: u32,
        asked: &[u32],
        told: &[u32],
    ) {
        let lists = &mut self.parts[6];
        let mut list = |of: &[u32]| {
            let from = lists.len() as u32;
            lists.extend(of);
            [from, lists.len() as u32]
        };
        let ([a, b], [c, d]) = (list(asked), list(told));
        let (lo, hi) = (print as u32, (print >> 32) as u32);
        self.parts[5].extend([work, lo, hi, symbol, a, b, c, d]);
    }

    pub(in crate::lower) fn done(self) -> Book {
        let (mut parts, mut counts) = ([0; PARTS], [0; PARTS]);
        let mut words = vec![];
        for (i, p) in self.parts.iter().enumerate() {
            (parts[i], counts[i]) = (words.len(), p.len());
            words.extend(p);
        }
        Book {
            words,
            text: self.text,
            parts,
            counts,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Asked, Book, Maker};

    fn book() -> Book {
        let mut m = Maker::default();
        let (what, symbol) = (m.text("needs_drop"), m.text("_V1a"));
        let of = m.row(vec![20, 1]);
        let work = m.row(vec![25, of, of]);
        let q = m.asked(Asked {
            what,
            of,
            is: 1 << 40,
        });
        let t = m.told(what, work);
        m.function((work, 7 << 33), symbol, &[q], &[t]);
        m.done()
    }

    #[test]
    fn a_book_comes_back() {
        let b = Book::from_bytes(&book().to_bytes()).unwrap();
        let f = b.function(0).unwrap();
        assert_eq!((b.len(), b.symbol(0), f.print), (1, "_V1a", 7 << 33));
        let q = b.asked(b.asked_by(f).unwrap()[0]).unwrap();
        assert_eq!(
            (b.text(q.what), b.row(q.of)),
            (Some("needs_drop"), Some(&[20, 1][..]))
        );
        assert_eq!(q.is, 1 << 40);
        assert_eq!(b.told(b.told_by(f).unwrap()[0]), Some((q.what, f.work)));
        assert!(b.function(1).is_none() && b.text(9).is_none() && b.row(9).is_none());
    }

    /// A file cut short or with a byte changed is no book.
    #[test]
    fn damaged_bytes_are_no_book() {
        let good = book().to_bytes();
        for n in 0..good.len() {
            assert!(Book::from_bytes(&good[..n]).is_none(), "cut at {n}");
            let mut bad = good.clone();
            bad[n] ^= 0x10;
            assert!(Book::from_bytes(&bad).is_none(), "changed at {n}");
        }
    }
}
