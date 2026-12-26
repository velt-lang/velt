//! Sequences with comments: line-per-entry bodies ([`Printer::lines`]: statements, items, members,
//! match arms, enum variants — blank lines kept, at most one) and comma-separated delimited lists
//! ([`Printer::list`] + [`delimited`]: arguments, parameters, arrays, objects — trailing comma
//! when broken).
//!
//! An entry owns the comments that precede it (leading) and those that end its line (trailing,
//! kept at the end of the line). Comments after the last entry stay inside the container.

use super::Printer;
use crate::comments::Comment;
use crate::doc::{
    break_parent, cat, concat, group, group_broken, hardline, if_break, indent, join, line,
    line_suffix, nil, softline, text, Doc,
};
use crate::source::blank_line_before;

/// Accumulates the parts of a line-per-entry body.
struct Lines {
    parts: Vec<Doc>,
    started: bool,
    /// The last part was an inline block comment: the next part continues its line.
    inline: bool,
}

impl Lines {
    fn separate(&mut self, blank: bool) {
        if !self.started {
            self.started = true;
        } else if self.inline {
            self.inline = false;
        } else {
            self.parts.push(hardline());
            if blank {
                self.parts.push(hardline());
            }
        }
    }

    fn comment(&mut self, src: &str, c: &Comment, forced_blank: bool) {
        self.separate(forced_blank || blank_line_before(src, c.lo));
        self.parts.push(text(c.text.clone()));
        self.inline = !c.needs_newline();
        if self.inline {
            self.parts.push(text(" "));
        }
    }
}

/// Entries of a delimited list, with the comments around them attached.
pub(super) struct ListDocs {
    pub(super) items: Vec<Doc>,
    /// Comments of an empty list.
    pub(super) dangling: Vec<Comment>,
    /// Some entry carries a comment (disables special layouts such as argument hugging).
    pub(super) has_comments: bool,
    /// The last entry is a rest parameter or a rest element: TypeScript and JavaScript allow no
    /// comma after it (TS1013). A spread (`f(...xs,)`, `[...xs,]`) may have one.
    pub(super) ends_in_rest: bool,
    /// `keep_next` when the list ends in a safety comment for the line of its closing bracket.
    pub(super) next: Doc,
}

impl<'a> Printer<'a> {
    /// One entry per line; `forced_blank(prev, cur)` demands a blank line between two entries,
    /// otherwise blank lines from the source are kept (at most one).
    pub(super) fn lines<T>(
        &mut self,
        entries: &[T],
        end: u32,
        range: impl Fn(&T) -> (u32, u32),
        forced_blank: impl Fn(&T, &T) -> bool,
        print: impl Fn(&mut Self, &T) -> Doc,
    ) -> Doc {
        let src = self.src;
        let mut out = Lines {
            parts: vec![],
            started: false,
            inline: false,
        };
        for (i, entry) in entries.iter().enumerate() {
            let (lo, mut hi) = range(entry);
            let next_lo = entries.get(i + 1).map_or(end, |n| range(n).0);
            // `let a = 1, b = 2;`: the first declaration's range is the whole one's, and each
            // variable is printed as its own. What stands before the next one is that one's.
            let shared = next_lo < hi;
            if shared {
                let comma = self.comments.code_end(src, next_lo).saturating_sub(1);
                hi = self.comments.code_end(src, comma);
            }
            let forced = i > 0 && forced_blank(&entries[i - 1], entry);
            let leading = self.comments.take_before(lo);
            for (k, c) in leading.iter().enumerate() {
                out.comment(src, c, forced && k == 0);
            }
            out.separate((forced && leading.is_empty()) || blank_line_before(src, lo));
            out.parts.push(self.keep_after(leading.last()));
            out.parts.push(print(self, entry));
            let mut trailing = self.comments.take_before(hi);
            trailing.extend(self.comments.take_trailing(src, hi, next_lo, !shared));
            let mut ended = false;
            for c in trailing {
                // Nothing can follow a `//` comment on its line.
                out.parts.push(if ended { hardline() } else { text(" ") });
                ended = !c.is_block;
                out.parts.push(text(c.text));
            }
        }
        let last = self.comments.take_before(end);
        for c in &last {
            out.comment(src, c, false);
        }
        out.parts.push(self.keep_below(last.last()));
        concat(out.parts)
    }

    /// Prints the entries of a delimited list ending before `end`, attaching comments.
    pub(super) fn list<T>(
        &mut self,
        entries: &[T],
        end: u32,
        range: impl Fn(&T) -> (u32, u32),
        print: impl Fn(&mut Self, &T) -> Doc,
    ) -> ListDocs {
        let src = self.src;
        let mut out = ListDocs {
            items: vec![],
            dangling: vec![],
            has_comments: false,
            ends_in_rest: false,
            next: nil(),
        };
        for (i, entry) in entries.iter().enumerate() {
            let (lo, hi) = range(entry);
            let leading = self.comments.take_before(lo);
            let doc = print(self, entry);
            let mut parts = vec![self.leading_doc(&leading), doc];
            let mut trailing = self.comments.take_before(hi);
            // `a /* b */, c`: before the comma, on the entry's line, a comment is the entry's.
            let comma = self.comma_after(hi);
            trailing.extend(self.comments.take_trailing(src, hi, comma, true));
            let last = i + 1 == entries.len();
            let next_lo = entries.get(i + 1).map_or(end, |n| range(n).0);
            trailing.extend(self.comments.take_trailing(src, hi, next_lo, last));
            let own_line = if last {
                self.comments.take_before(end)
            } else {
                vec![]
            };
            if !own_line.is_empty() {
                out.next = self.keep_below(own_line.last());
            }
            out.has_comments |= !leading.is_empty() || !trailing.is_empty() || !own_line.is_empty();
            parts.extend(trailing.iter().map(end_of_line_comment));
            parts.extend(own_line.iter().map(|c| {
                cat![
                    line_suffix(cat![hardline(), text(c.text.clone())]),
                    break_parent()
                ]
            }));
            out.items.push(concat(parts));
        }
        if entries.is_empty() {
            out.dangling = self.comments.take_before(end);
            out.has_comments = !out.dangling.is_empty();
            out.next = self.keep_below(out.dangling.last());
        }
        out
    }
}

impl Printer<'_> {
    /// Where the comma after an entry that ends at `hi` is; `hi` if none follows.
    fn comma_after(&self, hi: u32) -> u32 {
        let rest = self.code.get(hi as usize..).unwrap_or("");
        let after = rest.trim_start();
        match after.starts_with(',') {
            true => hi + (rest.len() - after.len()) as u32,
            false => hi,
        }
    }
}

/// A comment that stays at the end of the line of the entry before it.
fn end_of_line_comment(c: &Comment) -> Doc {
    if c.is_block {
        cat![" ", text(c.text.clone())]
    } else {
        cat![line_suffix(text(format!(" {}", c.text))), break_parent()]
    }
}

/// `open entries close` as one group: flat (`(a, b)`, `{ a, b }` with `spaced`), or one entry per
/// line with a trailing comma (none after a rest entry).
pub(super) fn delimited(open: &str, list: ListDocs, close: &str, spaced: bool) -> Doc {
    delimited_with(open, list, close, spaced, false)
}

/// [`delimited`], optionally always broken.
pub(super) fn delimited_with(
    open: &str,
    list: ListDocs,
    close: &str,
    spaced: bool,
    force_break: bool,
) -> Doc {
    if list.items.is_empty() {
        return dangling(open, &list.dangling, list.next, close, spaced);
    }
    let edge = if spaced { line() } else { softline() };
    let contents = cat![
        open,
        indent(cat![edge.clone(), join(&cat![",", line()], list.items)]),
        last_comma(list.ends_in_rest),
        list.next,
        edge,
        close
    ];
    if force_break {
        group_broken(contents)
    } else {
        group(contents)
    }
}

/// The comma after the last entry of a list with one entry per line.
pub(super) fn last_comma(ends_in_rest: bool) -> Doc {
    if ends_in_rest {
        nil()
    } else {
        if_break(",", "")
    }
}

/// An empty list, keeping the comments inside it (`{ /* c */ }` with `spaced`).
fn dangling(open: &str, comments: &[Comment], next: Doc, close: &str, spaced: bool) -> Doc {
    if comments.is_empty() {
        return cat![open, close];
    }
    let texts = comments.iter().map(|c| text(c.text.clone())).collect();
    let forced = if comments.iter().any(Comment::needs_newline) {
        break_parent()
    } else {
        nil()
    };
    let edge = if spaced { line() } else { softline() };
    group(cat![
        open,
        indent(cat![edge.clone(), join(&line(), texts)]),
        forced,
        next,
        edge,
        close
    ])
}
