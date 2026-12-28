//! What is said of a document's new text before its check: its grammar errors, which take a parse of
//! this one file, and which of the marks shown don't hold any more, since the text they stood at is
//! gone. The rest stays as it is until the check has ended.

use lsp_types::{Diagnostic, Url};

use super::Server;
use crate::line_index::LineIndex;
use crate::{analysis, diagnostics};

/// The marks a client shows for an open document.
pub(super) struct Shown {
    /// The document's text, and the marks where they are in it.
    text: String,
    marks: Vec<Diagnostic>,
    /// The version they were sent for; `None` where the text has changed since.
    version: Option<i32>,
    /// They are of a text that doesn't parse, and there are no others then.
    grammar: bool,
}

impl Server<'_> {
    /// The open document `uri` has a new text.
    pub(super) fn say_at_once(&mut self, uri: &Url) {
        let Some(doc) = self.docs.get(uri) else {
            return;
        };
        let version = Some(doc.version);
        self.slow.text_changed(uri, &doc.text);
        let parsed = analysis::parsed(&doc.path, &doc.text);
        if parsed.diagnostics.iter().any(|d| d.is_error()) {
            let marks = diagnostics::for_document(&parsed, &[], &|p| self.uri_of(p));
            return self.publish_of(uri.clone(), marks, version, true);
        }
        let Some(shown) = self.shown.get_mut(uri) else {
            return;
        };
        let left = match shown.grammar {
            true => vec![],
            false => still_there(&shown.text, &doc.text, &shown.marks),
        };
        if left != shown.marks {
            return self.publish(uri.clone(), left, version);
        }
        // Nothing was said of this text yet.
        (shown.text, shown.marks, shown.version) = (doc.text.clone(), left, None);
    }

    /// `marks` are to be shown for `uri` now, those of a text that doesn't parse if `grammar`: are they
    /// new to the client?
    pub(super) fn is_new(
        &mut self,
        uri: &Url,
        marks: &[Diagnostic],
        version: Option<i32>,
        grammar: bool,
    ) -> bool {
        let Some(doc) = self.docs.get(uri) else {
            self.shown.remove(uri);
            return true;
        };
        let shown = self.shown.get(uri);
        // What a check finds of a text that doesn't parse is of such a text as well.
        let grammar = grammar || shown.is_some_and(|s| s.grammar && s.text == doc.text);
        let same = shown.is_some_and(|s| s.version == version && s.marks == marks);
        let now = Shown {
            text: doc.text.clone(),
            marks: marks.to_vec(),
            version,
            grammar,
        };
        self.shown.insert(uri.clone(), now);
        !same
    }
}

/// What changed from one text of a document to the next: everything but what both begin and end with.
pub(super) struct Change<'a> {
    old: &'a str,
    new: &'a str,
    /// Where it begins in both, and where it ends in the old one.
    begins: usize,
    ends: usize,
}

impl<'a> Change<'a> {
    pub(super) fn new(old: &'a str, new: &'a str) -> Change<'a> {
        let (a, b) = (old.bytes(), new.bytes());
        let begins = a.zip(b).take_while(|(x, y)| x == y).count();
        let room = old.len().min(new.len()) - begins;
        let (a, b) = (old.bytes().rev(), new.bytes().rev());
        let same = a.zip(b).take(room).take_while(|(x, y)| x == y).count();
        let ends = old.len() - same;
        Change {
            old,
            new,
            begins,
            ends,
        }
    }

    /// Is the text before `at` untouched?
    pub(super) fn is_before(&self, at: u32) -> bool {
        at as usize <= self.begins
    }

    /// Where the old text's `lo..hi` is in the new one, unless the change touches it.
    pub(super) fn moved(&self, lo: u32, hi: u32) -> Option<(u32, u32)> {
        // One that ends where the change begins, or the other way round, is of another word now if the
        // two are one.
        let part = |at: Option<usize>| {
            let b = at.and_then(|at| self.new.as_bytes().get(at));
            b.is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$' | 0x80..))
        };
        let joined = |at: usize| part(at.checked_sub(1)) && part(Some(at));
        if hi as usize <= self.begins && !joined(hi as usize) {
            return Some((lo, hi));
        }
        let by = |at: u32| at as usize + self.new.len() - self.old.len();
        if lo as usize >= self.ends && !joined(by(lo)) {
            return Some((by(lo) as u32, by(hi) as u32));
        }
        None
    }
}

/// Those of `marks`, of the text `old`, whose text is untouched in `new`, where it is now.
fn still_there(old: &str, new: &str, marks: &[Diagnostic]) -> Vec<Diagnostic> {
    let change = Change::new(old, new);
    let (was, is) = (LineIndex::new(old), LineIndex::new(new));
    let moved = |mark: &Diagnostic| {
        let range = mark.range;
        let (lo, hi) = change.moved(was.offset(range.start), was.offset(range.end))?;
        let mut mark = mark.clone();
        mark.range = is.range(lo, hi);
        Some(mark)
    };
    marks.iter().filter_map(moved).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Which words of `old`, all of them marked, are still marked in `new`: as they stand there.
    fn left<'a>(old: &str, new: &'a str) -> Vec<&'a str> {
        let index = LineIndex::new(old);
        let words = old.split_whitespace();
        let mark = |w: &str| {
            let lo = w.as_ptr() as usize - old.as_ptr() as usize;
            Diagnostic {
                range: index.range(lo as u32, (lo + w.len()) as u32),
                ..Default::default()
            }
        };
        let marks: Vec<_> = words.map(mark).collect();
        let index = LineIndex::new(new);
        let text = |d: &Diagnostic| {
            &new[index.offset(d.range.start) as usize..index.offset(d.range.end) as usize]
        };
        still_there(old, new, &marks).iter().map(text).collect()
    }

    #[test]
    fn a_mark_goes_with_its_text_and_moves_with_the_rest() {
        let old = "one two\nthree é four\nfive";
        assert_eq!(left(old, old).len(), 6);
        // Text put in and taken out, before, between and after.
        assert_eq!(
            left(old, "\n\none two\nthree é four\nfive"),
            ["one", "two", "three", "é", "four", "five"]
        );
        assert_eq!(
            left(old, "one two\nthree é \n\n\n four\nfive"),
            ["one", "two", "three", "é", "four", "five"]
        );
        assert_eq!(
            left(old, "one two\né four\nfive"),
            ["one", "two", "é", "four", "five"]
        );
        // A word that changed, grew at its end or its begin, or is gone.
        assert_eq!(
            left(old, "one two\nthrEe é four\nfive"),
            ["one", "two", "é", "four", "five"]
        );
        assert_eq!(
            left(old, "one two\nthree é fours\nfive"),
            ["one", "two", "three", "é", "five"]
        );
        assert_eq!(
            left(old, "one two\nthree é xfour\nfive"),
            ["one", "two", "three", "é", "five"]
        );
        assert_eq!(left(old, ""), [""; 0]);
        // The same letters again beside it.
        assert_eq!(left("a aa", "a aa aa"), ["a", "aa"]);
        assert_eq!(left("a aa", "a aaaa"), ["a"]);
    }
}
