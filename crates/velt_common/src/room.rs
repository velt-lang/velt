//! Spare blanks in a source text, for `velt dev` (docs/internals/design/dev-warm-front-end.md,
//! "Room for edits"): a few thousand spaces at the end of each function body. An
//! edit that makes a body longer or shorter takes from its room or gives to it
//! ([`Room::refit`]), so everything after the body keeps its byte offsets, and with them every
//! [`Span`](crate::Span) kept from before the edit. Lines and columns are those of the text as
//! written: the room holds no line break, and [`SourceMap::line_col`](crate::SourceMap::line_col)
//! leaves it out of the columns.

use std::borrow::Cow;

/// Where the spare blanks of a text are ([module docs](self)); none by default.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Room {
    /// The offset of each run of blanks in the text that has them, and its length, in order.
    gaps: Vec<(u32, u32)>,
}

impl Room {
    /// `src` with blanks at each of `ends`, offsets in order (`velt_syntax::bodies`: where
    /// blanks change nothing), as many as `size` says for each by its number; `None` when one is not in the text or the text would be too long
    /// for a span.
    pub fn open(src: &str, ends: &[u32], size: impl Fn(usize) -> u32) -> Option<(String, Room)> {
        Room::with(src, ends, |i, _| Some(size(i)))
    }

    /// The edited text `src` with room again such that what follows each of its bodies' `ends` is
    /// where it is in the text this room belongs to. `None` when there are more or fewer of them,
    /// or a body outgrew its room.
    pub fn refit(&self, src: &str, ends: &[u32]) -> Option<(String, Room)> {
        if ends.len() != self.gaps.len() {
            return None;
        }
        Room::with(src, ends, |i, at| {
            let (start, len) = self.gaps[i];
            (start + len).checked_sub(at)
        })
    }

    /// `src` with blanks at each of `ends`: `size` says how many, from its number and where the
    /// blanks start.
    fn with(
        src: &str,
        ends: &[u32],
        size: impl Fn(usize, u32) -> Option<u32>,
    ) -> Option<(String, Room)> {
        let mut out = String::with_capacity(src.len());
        let mut gaps = Vec::with_capacity(ends.len());
        let mut from = 0usize;
        for (i, &end) in ends.iter().enumerate() {
            let end = end as usize;
            if end < from || !src.is_char_boundary(end) {
                return None;
            }
            out.push_str(&src[from..end]);
            let at = u32::try_from(out.len()).ok()?;
            let len = size(i, at)?;
            out.extend(std::iter::repeat_n(' ', len as usize));
            gaps.push((at, len));
            from = end;
        }
        out.push_str(&src[from..]);
        u32::try_from(out.len()).ok()?;
        Some((out, Room { gaps }))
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

    /// `written` with this room, which is that of its text: what [`Self::written`] takes away.
    pub fn fill(&self, written: &str) -> String {
        let blanks: usize = self.gaps.iter().map(|&(_, len)| len as usize).sum();
        let mut out = String::with_capacity(written.len() + blanks);
        let mut rest = written;
        for &(at, len) in &self.gaps {
            let (before, after) = rest.split_at((at as usize).saturating_sub(out.len()));
            out.push_str(before);
            out.extend(std::iter::repeat_n(' ', len as usize));
            rest = after;
        }
        out.push_str(rest);
        out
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

#[cfg(test)]
mod tests {
    use super::Room;
    use crate::{FileId, SourceMap};

    /// The offsets of the closing braces of `src`.
    fn closes(src: &str) -> Vec<u32> {
        src.match_indices('}').map(|(i, _)| i as u32).collect()
    }

    const V1: &str = "f() { a }\ng() { b } h() { c }\nend";

    #[test]
    fn room_is_left_out_of_the_text_and_the_columns() {
        let (text, room) = Room::open(V1, &closes(V1), |_| 10).unwrap();
        assert_eq!(text.len(), V1.len() + 30);
        assert_eq!(room.written(&text), V1);
        assert_eq!(room.fill(V1), text);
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
        let mut copy = SourceMap::new();
        copy.add_file(sm.get(roomy));
        let copied = copy.get(FileId(0));
        assert!(copied.is_written(V1) && !copied.is_written(&text));
        assert!(!copied.has_room_made(), "a copy holds the blanks unasked");
        assert_eq!(copied.text_once(), text);
        assert!(!copied.has_room_made(), "one look keeps nothing");
        assert_eq!(copied.text(), text);
        let end = sm.line_col(plain, V1.len() as u32);
        assert_eq!(sm.line_col(roomy, text.len() as u32), end);
        // Asked for in both, it is one text; and made anew once nobody has it.
        assert!(std::ptr::eq(copied.text(), sm.get(roomy).text()));
        let mut last = SourceMap::new();
        last.add_file(copied);
        drop((sm, copy));
        assert!(!last.get(FileId(0)).has_room_made());
        assert_eq!(last.get(FileId(0)).text(), text);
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
        assert!(Room::open(V1, &[9, 5], |_| 10).is_none());
        assert!(Room::open(V1, &[1000], |_| 10).is_none());
    }
}
