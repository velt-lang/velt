//! What is said of a document's new text before its check: its grammar errors, which take a parse of
//! this one file, and which of the marks shown don't hold any more, since the text they stood at is
//! gone. The rest stays as it is until the check has ended. What a slow job found stays also where the
//! text changed within it, till the next job has ended: one that is still wrong would be gone and come
//! back with each letter typed there.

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

impl Shown {
    /// Has the text a grammar error?
    pub(super) fn is_broken(&self) -> bool {
        self.grammar
    }
}

impl Server<'_> {
    /// The open document `uri` has a new text: does it parse?
    pub(super) fn say_at_once(&mut self, uri: &Url) -> bool {
        let Some(doc) = self.docs.get(uri) else {
            return true;
        };
        let version = Some(doc.version);
        self.slow.text_changed(uri, &doc.text);
        let parsed = analysis::parsed(&doc.path, &doc.text);
        if parsed.diagnostics.iter().any(|d| d.is_error()) {
            let marks = diagnostics::for_document(&parsed, &[], &|p| self.uri_of(p));
            self.publish_of(uri.clone(), marks, version, true);
            return false;
        }
        let Some(shown) = self.shown.get_mut(uri) else {
            return true;
        };
        let left = match shown.grammar {
            true => vec![],
            false => {
                let slow = self.slow.found(uri);
                let kept = |mark: &Diagnostic, (lo, hi): (u32, u32)| {
                    slow.iter().any(|d| {
                        let at = d.labels.first().map(|l| (l.span.lo, l.span.hi));
                        at == Some((lo, hi)) && mark.message.starts_with(&d.message)
                    })
                };
                still_there(&shown.text, &doc.text, &shown.marks, &kept)
            }
        };
        if left != shown.marks {
            self.publish(uri.clone(), left, version);
            return true;
        }
        // Nothing was said of this text yet.
        (shown.text, shown.marks, shown.version) = (doc.text.clone(), left, None);
        true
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
        let mut begins = a.zip(b).take_while(|(x, y)| x == y).count();
        // Whole characters: two may begin, or end, with the same bytes.
        while !old.is_char_boundary(begins) || !new.is_char_boundary(begins) {
            begins -= 1;
        }
        let room = old.len().min(new.len()) - begins;
        let (a, b) = (old.bytes().rev(), new.bytes().rev());
        let mut same = a.zip(b).take(room).take_while(|(x, y)| x == y).count();
        while !old.is_char_boundary(old.len() - same) || !new.is_char_boundary(new.len() - same) {
            same -= 1;
        }
        let ends = old.len() - same;
        Change {
            old,
            new,
            begins,
            ends,
        }
    }

    /// Where it was in the old text.
    pub(super) fn of_old(&self) -> (usize, usize) {
        (self.begins, self.ends)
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

    /// Where the old text's `lo..hi` is in the new one if the change is within it: what it begins and
    /// ends with is as it was.
    pub(super) fn around(&self, lo: u32, hi: u32) -> Option<(u32, u32)> {
        let within = (lo as usize) < self.begins && self.ends < hi as usize;
        within.then(|| (lo, (hi as usize + self.new.len() - self.old.len()) as u32))
    }
}

/// Those of `marks`, of the text `old`, whose text is untouched in `new`, where it is now, and of those
/// it changed within the ones `kept` says, given where they are now.
fn still_there(
    old: &str,
    new: &str,
    marks: &[Diagnostic],
    kept: &dyn Fn(&Diagnostic, (u32, u32)) -> bool,
) -> Vec<Diagnostic> {
    let change = Change::new(old, new);
    let (was, is) = (LineIndex::new(old), LineIndex::new(new));
    let moved = |mark: &Diagnostic| {
        let range = mark.range;
        let (lo, hi) = (was.offset(range.start), was.offset(range.end));
        let around = || change.around(lo, hi).filter(|at| kept(mark, *at));
        let (lo, hi) = change.moved(lo, hi).or_else(around)?;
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
        let none = |_: &Diagnostic, _: (u32, u32)| false;
        still_there(old, new, &marks, &none)
            .iter()
            .map(text)
            .collect()
    }

    /// Both letters of a pair begin with the same byte, or end with it.
    #[test]
    fn a_change_is_of_whole_characters() {
        for (old, new) in [
            ("aéb", "aèb"),
            ("aéb", "aĩb"),
            ("é", "éé"),
            ("éé", "é"),
            ("é", ""),
        ] {
            let change = Change::new(old, new);
            let (begins, ends) = change.of_old();
            let ends_new = new.len() - (old.len() - ends);
            assert_eq!(old.get(..begins).unwrap(), new.get(..begins).unwrap());
            assert_eq!(old.get(ends..).unwrap(), new.get(ends_new..).unwrap());
            assert!(begins <= ends && begins <= ends_new);
        }
    }

    #[test]
    fn a_change_within_is_around_it() {
        let around = |old: &str, new: &str| Change::new(old, new).around(2, 6);
        assert_eq!(around("a [bc] d", "a [bxc] d"), Some((2, 7)));
        assert_eq!(around("a [bc] d", "a [] d"), Some((2, 4)));
        // Its begin or its end changed, or it is elsewhere.
        assert_eq!(around("a [bc] d", "a (bc] d"), None);
        assert_eq!(around("a [bc] d", "a [bc) d"), None);
        assert_eq!(around("a [bc] d", "a d"), None);
        assert_eq!(around("a [bc] d", ""), None);
        assert_eq!(around("a [bc] d", "a [bc] xd"), None);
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
