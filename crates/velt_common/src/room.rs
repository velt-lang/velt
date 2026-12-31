//! Spare blanks in a source text, for `velt dev` (docs/internals/design/dev-warm-front-end.md,
//! "Room for edits"): a few thousand spaces at the end of each function body. An
//! edit that makes a body longer or shorter takes from its room or gives to it
//! ([`Room::refit`]), so everything after the body keeps its byte offsets, and with them every
//! [`Span`](crate::Span) kept from before the edit. Lines and columns are those of the text as
//! written: the room holds no line break, and [`SourceMap::line_col`](crate::SourceMap::line_col)
//! leaves it out of the columns.
//!
//! Within a body, each line of code has a few blanks before it ([`End::Line`]): they take up what an edit of
//! the line before it adds, so that what follows in the same body stays as well, as far as they go; what
//! is left the next ones take, and the body's own room at last.

use std::borrow::Cow;
use std::hash::Hasher;

/// Where a text gets blanks: an offset where they change nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum End {
    /// The end of a body, or another place that every version of the text has. What follows never moves.
    Firm(u32),
    /// Before a line of code, which an edit may add or take away.
    Line(u32),
}

impl End {
    pub fn at(self) -> u32 {
        match self {
            End::Firm(at) | End::Line(at) => at,
        }
    }
}

/// Where the spare blanks of a text are ([module docs](self)); none by default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Room {
    /// The offset of each run of blanks in the text that has them, and its length, in order.
    gaps: Vec<(u32, u32)>,
    /// Which of them are at an [`End::Firm`], by number.
    firm: Vec<u32>,
    /// The hash of the text before each, from the one before it.
    texts: Vec<u64>,
}

impl Room {
    /// `src` with blanks at each of `ends`, offsets in order (`velt_syntax::bodies`: where
    /// blanks change nothing), as many as `size` says for each by its number; `None` when one is not in the text or the text would be too long
    /// for a span.
    pub fn open(src: &str, ends: &[End], size: impl Fn(usize) -> u32) -> Option<(String, Room)> {
        Room::with(src, ends, |i, _| Some(size(i)))
    }

    /// The edited text `src` with room again such that what follows each of its [`End::Firm`]s is
    /// where it is in the text this room belongs to, and what follows a line's start where its blanks
    /// allow. `None` when there are more or fewer of the firm ones, or a body outgrew its room.
    pub fn refit(&self, src: &str, ends: &[End]) -> Option<(String, Room)> {
        let same = self.same(src, ends)?;
        Room::with(src, ends, |i, at| {
            let was = same[i].map(|g| self.gaps[g].0 + self.gaps[g].1);
            match ends[i] {
                End::Firm(_) => was?.checked_sub(at),
                // One that is new has none, and one that can't reach where it was leaves the rest to the next.
                End::Line(_) => Some(was.map_or(0, |was| was.saturating_sub(at))),
            }
        })
    }

    /// Which of the blanks each of `ends`, those of the edited text `src`, stands for. Between two firm ones
    /// an edit changes one stretch: the statements before it and after it are told by the text between their
    /// starts.
    fn same(&self, src: &str, ends: &[End]) -> Option<Vec<Option<usize>>> {
        let firm: Vec<usize> = (0..ends.len())
            .filter(|&i| matches!(ends[i], End::Firm(_)))
            .collect();
        if firm.len() != self.firm.len() {
            return None;
        }
        let mut out = vec![None; ends.len()];
        let alike = |g: usize, i: usize| {
            let from = i.checked_sub(1).map_or(0, |b| ends[b].at());
            let text = src.get(from as usize..ends[i].at() as usize);
            text.is_some_and(|t| hash(t) == self.texts[g])
        };
        let (mut old_from, mut new_from) = (0, 0);
        for (&old_to, &new_to) in self.firm.iter().zip(&firm) {
            let old_to = old_to as usize;
            out[new_to] = Some(old_to);
            let (old, new) = (old_to - old_from, new_to - new_from);
            let most = old.min(new);
            // First what follows the edit: that is what is to stay.
            let after = (0..most)
                .take_while(|&k| old != new && alike(old_to - k, new_to - k))
                .count();
            let before = (0..most - after)
                .take_while(|&k| old == new || alike(old_from + k, new_from + k))
                .count();
            (0..before).for_each(|k| out[new_from + k] = Some(old_from + k));
            (1..=after).for_each(|k| out[new_to - k] = Some(old_to - k));
            (old_from, new_from) = (old_to + 1, new_to + 1);
        }
        Some(out)
    }

    /// `src` with blanks at each of `ends`: `size` says how many, from its number and where the
    /// blanks start.
    fn with(
        src: &str,
        ends: &[End],
        size: impl Fn(usize, u32) -> Option<u32>,
    ) -> Option<(String, Room)> {
        let mut out = String::with_capacity(src.len());
        let mut gaps = Vec::with_capacity(ends.len());
        let (mut firm, mut texts) = (vec![], vec![]);
        let mut from = 0usize;
        for (i, &place) in ends.iter().enumerate() {
            let end = place.at() as usize;
            if end < from || !src.is_char_boundary(end) {
                return None;
            }
            out.push_str(&src[from..end]);
            texts.push(hash(&src[from..end]));
            let at = u32::try_from(out.len()).ok()?;
            let len = size(i, at)?;
            out.extend(std::iter::repeat_n(' ', len as usize));
            gaps.push((at, len));
            if matches!(place, End::Firm(_)) {
                firm.push(i as u32);
            }
            from = end;
        }
        out.push_str(&src[from..]);
        u32::try_from(out.len()).ok()?;
        Some((out, Room { gaps, firm, texts }))
    }

    /// Is there none?
    pub fn is_empty(&self) -> bool {
        self.gaps.is_empty()
    }

    /// How many of the blanks lie in `from..to`.
    pub fn within(&self, from: u32, to: u32) -> u32 {
        self.gaps(from, to)
            .map(|(at, len)| (at + len).min(to) - at.max(from))
            .sum()
    }

    /// The runs of blanks that reach into `from..to`: the offset and length of each, in order.
    pub fn gaps(&self, from: u32, to: u32) -> impl Iterator<Item = (u32, u32)> + '_ {
        let first = self.gaps.partition_point(|&(at, len)| at + len <= from);
        (self.gaps[first..].iter().copied()).take_while(move |&(at, _)| at < to)
    }

    /// `text`, which has this room, as it was written.
    pub fn written<'a>(&self, text: &'a str) -> Cow<'a, str> {
        if self.is_empty() {
            return Cow::Borrowed(text);
        }
        let mut out = String::with_capacity(text.len());
        self.pieces(text).for_each(|p| out.push_str(p));
        Cow::Owned(out)
    }

    /// Is `text`, which has this room, `written` without it?
    pub fn is_written(&self, text: &str, written: &str) -> bool {
        let mut rest = written;
        self.pieces(text).all(|p| match rest.strip_prefix(p) {
            Some(r) => {
                rest = r;
                true
            }
            None => false,
        }) && rest.is_empty()
    }

    /// The parts of `text` around the blanks.
    fn pieces<'a>(&'a self, text: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        let mut from = 0usize;
        let ends = (self.gaps.iter())
            .map(|&(at, len)| (at as usize, (at + len) as usize))
            .chain([(text.len(), text.len())]);
        ends.map(move |(at, next)| {
            let piece = text.get(from..at).unwrap_or("");
            from = next;
            piece
        })
    }
}

fn hash(text: &str) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    h.write(text.as_bytes());
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::{End, Room};
    use crate::{FileId, SourceMap};

    /// The offsets of the closing braces of `src`.
    fn closes(src: &str) -> Vec<End> {
        (src.match_indices('}').map(|(i, _)| End::Firm(i as u32))).collect()
    }

    /// Those, and where each statement (a letter and a `;`) starts.
    fn statements(src: &str) -> Vec<End> {
        let starts = src.match_indices(';').map(|(i, _)| {
            let from = src[..i].rfind(['{', ';']).map_or(0, |b| b + 1);
            let blanks = src[from..i].len() - src[from..i].trim_start().len();
            End::Line((from + blanks) as u32)
        });
        let mut all: Vec<End> = closes(src).into_iter().chain(starts).collect();
        all.sort_by_key(|e| e.at());
        all
    }

    /// The edit of a statement moves none after it, if it, one more or one less take no more than the blanks.
    #[test]
    fn a_statement_s_edit_moves_nothing_after_it() {
        const V: &str = "f() { a; b; c; d; }\ng() { e; }";
        let (text, room) = Room::open(V, &statements(V), |_| 8).unwrap();
        let at = |t: &str, what: &str| t.find(what).unwrap_or(usize::MAX);
        for (from, to, stay) in [
            ("a;", "aaaa;", "bcde"),
            ("b;", "b12345678;", "acde"),
            // More than the next one's blanks: the one after it takes the rest.
            ("b;", "b123456789;", "ade"),
            ("b;", "é;", "acde"),
            ("b;", ";", "acde"),
            ("b;", "", "acde"),
            ("b;", "b; x;", "acde"),
            ("a;", "x; a;", "bcde"),
            ("d;", "d; x;", "abce"),
            ("a; b; c; d;", "x;", "e"),
            ("a;", "a; {}", ""),
        ] {
            let v2 = V.replacen(from, to, 1);
            let next = room.refit(&v2, &statements(&v2));
            let Some((next, kept)) = next else {
                assert_eq!(stay, "", "{from} to {to}");
                continue;
            };
            assert_eq!(kept.written(&next), v2);
            assert_eq!(next.len(), text.len(), "{from} to {to}");
            for s in stay.chars() {
                let s = format!("{s};");
                assert_eq!(
                    at(&next, &s),
                    at(&text, &s),
                    "{s} after {from} to {to}: {next:?}"
                );
            }
            // From the text as it was kept, not from the last one.
            let again = room.refit(V, &statements(V)).unwrap();
            assert_eq!(again, (text.clone(), room.clone()));
        }
    }

    const V1: &str = "f() { a }\ng() { b } h() { c }\nend";

    #[test]
    fn room_is_left_out_of_the_text_and_the_columns() {
        let (text, room) = Room::open(V1, &closes(V1), |_| 10).unwrap();
        assert_eq!(text.len(), V1.len() + 30);
        assert_eq!(room.written(&text), V1);
        assert!(room.is_written(&text, V1));
        assert!(!room.is_written(&text, "f() { a }\n"));
        assert!(!room.is_written(&text, &format!("{V1}!")));
        let mut sm = SourceMap::new();
        let plain = sm.add("a.velt", V1);
        let roomy = sm.add_with_room("b.velt", text.clone(), room);
        for what in ["f()", "}\ng", "g()", "h()", "c ", "end"] {
            // (The brace's own room is before it: found from the brace on.)
            let at = |t: &str| t.find(what).unwrap() as u32;
            assert_eq!(
                sm.line_col(roomy, at(&text)),
                sm.line_col(plain, at(V1)),
                "{what}"
            );
        }
        assert_eq!(sm.get(FileId(1)).written(), V1);
        let end = sm.line_col(plain, V1.len() as u32);
        assert_eq!(sm.line_col(roomy, text.len() as u32), end);
    }

    #[test]
    fn an_edit_takes_from_its_bodys_room_and_moves_nothing_else() {
        let (text, room) = Room::open(V1, &closes(V1), |_| 10).unwrap();
        for (from, to) in [("a }", "a + 1\n }"), ("b }", "}"), ("c }", "c /* é */ }")] {
            let v2 = V1.replacen(from, to, 1);
            let (next, kept) = room.refit(&v2, &closes(&v2)).unwrap();
            assert_eq!(kept.written(&next), v2);
            assert_eq!(next.len(), text.len());
            let braces = |t: &str| closes(t);
            assert_eq!(braces(&next), braces(&text), "{to}");
        }
    }

    #[test]
    fn a_body_that_outgrows_its_room_or_another_count_of_bodies_is_refused() {
        let (_, room) = Room::open(V1, &closes(V1), |_| 10).unwrap();
        let grown = |by: usize| V1.replacen("a }", &format!("a{} }}", "x".repeat(by)), 1);
        let v2 = grown(10);
        assert!(room.refit(&v2, &closes(&v2)).is_some());
        let v3 = grown(11);
        assert!(room.refit(&v3, &closes(&v3)).is_none());
        assert!(room.refit(V1, &closes(V1)[1..]).is_none());
        assert!(Room::open(V1, &[End::Firm(9), End::Firm(5)], |_| 10).is_none());
        assert!(Room::open(V1, &[End::Firm(1000)], |_| 10).is_none());
    }
}
