//! Where the places of a file are after an edit of it.

use velt_common::{FileId, Span};

/// The file of a place that is nowhere any more: equal to no place of a program.
pub(crate) const GONE: FileId = FileId(u32::MAX);

/// The parts of a file that an edit left as they were: where each starts in the text before and in
/// the text now, and how long it is. In the order of both texts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Moves(Vec<(u32, u32, u32)>);

impl Moves {
    /// From the text `was` to `now`: whole lines, those before and after all changes, and between
    /// them each line that both have once, in the same order, with the equal lines around it.
    pub(crate) fn between(was: &str, now: &str) -> Moves {
        let (a, b) = (lines(was), lines(now));
        let mut kept: Vec<(usize, usize)> = vec![];
        pair(&a, &b, (0, a.len()), (0, b.len()), &mut kept);
        let mut out: Vec<(u32, u32, u32)> = vec![];
        for (i, j) in kept {
            let (from, to, n) = (a[i].0 as u32, b[j].0 as u32, a[i].1.len() as u32);
            match out.last_mut() {
                Some(l) if l.0 + l.2 == from && l.1 + l.2 == to => l.2 += n,
                _ => out.push((from, to, n)),
            }
        }
        Moves(out)
    }

    /// Where `at` is now. Its ends may be in two parts (a function around the edit).
    pub(crate) fn of(&self, at: Span, file: FileId) -> Span {
        let start = (self.0.iter().rev())
            .find(|p| p.0 <= at.lo)
            .filter(|p| at.lo < p.0 + p.2);
        let end = (self.0.iter())
            .find(|p| at.hi <= p.0 + p.2)
            .filter(|p| p.0 < at.hi || (p.0 == at.hi && at.lo == at.hi));
        match (start, end) {
            (Some(s), Some(e)) => Span::new(file, at.lo - s.0 + s.1, at.hi - e.0 + e.1),
            _ => Span::new(GONE, at.lo, at.hi),
        }
    }
}

/// The lines of `text`, each with its start and its line break.
fn lines(text: &str) -> Vec<(usize, &str)> {
    let mut at = 0;
    text.split_inclusive('\n')
        .map(|l| {
            let start = at;
            at += l.len();
            (start, l)
        })
        .collect()
}

type Line<'a> = (usize, &'a str);

/// Pairs the equal lines of `a[al..ah]` and `b[bl..bh]` (`Moves::between`).
fn pair(
    a: &[Line],
    b: &[Line],
    (mut al, mut ah): (usize, usize),
    (mut bl, mut bh): (usize, usize),
    out: &mut Vec<(usize, usize)>,
) {
    while al < ah && bl < bh && a[al].1 == b[bl].1 {
        out.push((al, bl));
        (al, bl) = (al + 1, bl + 1);
    }
    let mut tail = vec![];
    while al < ah && bl < bh && a[ah - 1].1 == b[bh - 1].1 {
        (ah, bh) = (ah - 1, bh - 1);
        tail.push((ah, bh));
    }
    // The lines both have once, the longest run of them in one order.
    let mut once: rustc_hash::FxHashMap<&str, (u32, u32, usize, usize)> = Default::default();
    for (i, l) in a.iter().enumerate().take(ah).skip(al) {
        let e = once.entry(l.1).or_default();
        (e.0, e.2) = (e.0 + 1, i);
    }
    for (j, l) in b.iter().enumerate().take(bh).skip(bl) {
        let e = once.entry(l.1).or_default();
        (e.1, e.3) = (e.1 + 1, j);
    }
    let mut both: Vec<(usize, usize)> = (once.values())
        .filter(|e| e.0 == 1 && e.1 == 1)
        .map(|e| (e.2, e.3))
        .collect();
    both.sort_unstable();
    for (i, j) in longest_rising(&both) {
        // Between this one and the last: equal lines next to either.
        pair(a, b, (al, i), (bl, j), out);
        out.push((i, j));
        (al, bl) = (i + 1, j + 1);
    }
    if !both.is_empty() {
        pair(a, b, (al, ah), (bl, bh), out);
    }
    out.extend(tail.into_iter().rev());
}

/// The longest part of `pairs`, sorted by the first number, whose second numbers rise too.
fn longest_rising(pairs: &[(usize, usize)]) -> Vec<(usize, usize)> {
    // For each length, the pair that ends such a part with the smallest second number.
    let mut ends: Vec<usize> = vec![];
    let mut before: Vec<Option<usize>> = vec![None; pairs.len()];
    for (k, p) in pairs.iter().enumerate() {
        let n = ends.partition_point(|&e| pairs[e].1 < p.1);
        before[k] = n.checked_sub(1).map(|n| ends[n]);
        match ends.get_mut(n) {
            Some(e) => *e = k,
            None => ends.push(k),
        }
    }
    let mut out = vec![];
    let mut at = ends.last().copied();
    while let Some(k) = at {
        out.push(pairs[k]);
        at = before[k];
    }
    out.reverse();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every line of `now` that is found at the place its line of `was` moves to.
    fn moved(was: &str, now: &str) -> Vec<String> {
        let m = Moves::between(was, now);
        (lines(was).into_iter())
            .filter_map(|(at, l)| {
                let s = m.of(
                    Span::new(FileId(1), at as u32, (at + l.len()) as u32),
                    FileId(2),
                );
                (s.file != GONE).then(|| {
                    assert_eq!(&now[s.lo as usize..s.hi as usize], l, "{was:?} to {now:?}");
                    l.trim().to_string()
                })
            })
            .collect()
    }

    #[test]
    fn a_place_moves_with_its_line() {
        assert_eq!(moved("a\nb\nc\n", "a\nb\nc\n"), ["a", "b", "c"]);
        assert_eq!(moved("a\nb\nc\n", "x\na\nb\nc\n"), ["a", "b", "c"]);
        assert_eq!(moved("a\nb\nc\n", "a\nB\nc\n"), ["a", "c"]);
        assert_eq!(
            moved("a\nb\nc\nd\ne\n", "a\nB\nc\nx\ny\ne\n"),
            ["a", "c", "e"]
        );
        assert_eq!(moved("a\nb\nc\n", "c\n"), ["c"]);
        assert_eq!(moved("a\nb\n", ""), [""; 0]);
        // Lines that come twice, around a change.
        assert_eq!(
            moved("}\na\n}\nb\n}\n", "}\na\n}\nB\n}\n"),
            ["}", "a", "}", "}"]
        );
    }

    #[test]
    fn a_function_around_an_edit_keeps_its_ends() {
        let (was, now) = ("f {\n  old\n}\ng\n", "f {\n  a longer line\n  two\n}\ng\n");
        let m = Moves::between(was, now);
        let f = m.of(Span::new(FileId(0), 0, 11), FileId(0));
        assert_eq!(
            &now[f.lo as usize..f.hi as usize],
            "f {\n  a longer line\n  two\n}"
        );
        assert_eq!(m.of(Span::new(FileId(0), 6, 9), FileId(0)).file, GONE);
    }
}
