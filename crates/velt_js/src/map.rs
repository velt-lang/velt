//! Text being written, with where each part comes from.

/// Where the parts of a written text come from: `(place in the text, place in the source)`, both
/// in bytes and by place in the text. What follows a pair up to the next is copied from there, or
/// stands for what is there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Map {
    pub places: Vec<(u32, u32)>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Out {
    pub text: String,
    pub places: Vec<(u32, u32)>,
    /// Where white space or comments of the source were left out, by place in the text, and
    /// whether a line ended in them ([`Out::closed`]).
    pub gaps: Vec<(u32, bool)>,
    /// The parts of the text that were written anew.
    pub owns: Vec<(u32, u32)>,
}

impl Out {
    pub fn from(&mut self, at: u32) {
        self.mark(self.text.len() as u32, at);
    }

    /// [`Out::copy`] of a token: one that goes on where the part before it ends, in the source
    /// too, needs no place of its own.
    pub fn token(&mut self, src: &str, lo: u32, hi: u32) {
        let here = self.text.len() as u32;
        let goes_on = (self.places.last()).is_some_and(|&(to, from)| from + (here - to) == lo);
        if goes_on && !self.gaps.last().is_some_and(|g| g.0 == here) {
            self.text += &src[lo as usize..hi as usize];
        } else {
            self.copy(src, lo, hi);
        }
    }

    /// White space or comments of the source are left out here; `line`: a line ended in them.
    pub fn gap(&mut self, line: bool) {
        let here = self.text.len() as u32;
        match self.gaps.last_mut() {
            Some(last) if last.0 == here => last.1 |= line,
            _ => self.gaps.push((here, line)),
        }
    }

    /// The text with what each gap needs: a line break where one may end a statement, a blank
    /// between two words or two signs that would read as one, nothing elsewhere. The white space
    /// of what was written anew goes the same way.
    pub fn closed(self) -> Out {
        // Where something goes: the place, how many bytes, and whether a line ended there.
        let mut cuts: Vec<(u32, u32, bool)> = self.gaps.iter().map(|g| (g.0, 0, g.1)).collect();
        for &(lo, hi) in &self.owns {
            cuts.extend(blanks(&self.text[lo as usize..hi as usize], lo));
        }
        cuts.sort();
        cuts.push((self.text.len() as u32, 0, false));
        let mut out = Out::default();
        let mut places = self.places.iter().peekable();
        // What was left out and what was added before the place being written.
        let (mut at, mut gone, mut added) = (0, 0, 0);
        let mut cuts = cuts.into_iter().peekable();
        while let Some((lo, len, mut line)) = cuts.next() {
            // Those that touch are one gap.
            let mut hi = lo + len;
            while let Some(next) = cuts.next_if(|next| next.0 <= hi) {
                hi = hi.max(next.0 + next.1);
                line |= next.2;
            }
            while let Some(&(to, from)) = places.next_if(|p| p.0 < lo) {
                out.mark(to - gone + added, from);
            }
            out.text += &self.text[at as usize..lo as usize];
            let before = out.text.chars().next_back();
            let mut after = self.text[hi as usize..].chars();
            let stays = match (before, after.next()) {
                (Some(l), Some(r)) => between(l, r, after.next(), line),
                _ => "",
            };
            out.text += stays;
            // A place in the gap is of what follows it.
            while let Some(&(_, from)) = places.next_if(|p| p.0 <= hi) {
                out.mark(out.text.len() as u32, from);
            }
            at = hi;
            gone += hi - lo;
            added += stays.len() as u32;
        }
        out
    }

    /// `src[lo..hi]` as it stands.
    pub fn copy(&mut self, src: &str, lo: u32, hi: u32) {
        if lo < hi {
            self.from(lo);
            self.text += &src[lo as usize..hi as usize];
        }
    }

    /// Text that stands for what is at `at`.
    pub fn own(&mut self, text: &str, at: u32) {
        self.from(at);
        let here = self.text.len() as u32;
        self.text += text;
        match self.owns.last_mut() {
            Some(last) if last.1 == here => last.1 += text.len() as u32,
            _ => self.owns.push((here, here + text.len() as u32)),
        }
    }

    pub fn add(&mut self, o: Out) {
        let here = self.text.len() as u32;
        for (at, line) in o.gaps {
            match self.gaps.last_mut() {
                Some(last) if last.0 == here + at => last.1 |= line,
                _ => self.gaps.push((here + at, line)),
            }
        }
        for (to, from) in o.places {
            self.mark(here + to, from);
        }
        self.owns
            .extend(o.owns.iter().map(|(lo, hi)| (here + lo, here + hi)));
        self.text += &o.text;
    }

    fn mark(&mut self, here: u32, at: u32) {
        match self.places.last_mut() {
            Some(last) if last.0 == here => last.1 = at,
            _ => self.places.push((here, at)),
        }
    }
}

/// The runs of white space in `text`, which was written anew and starts at `at`: the place of
/// each, its length, and whether a line ends in it. None inside a text in `"`, and none at all
/// where it has anything else that white space may belong to (another text, a regular expression).
fn blanks(text: &str, at: u32) -> Vec<(u32, u32, bool)> {
    let mut out: Vec<(u32, u32, bool)> = vec![];
    let mut bytes = text.bytes().enumerate();
    while let Some((i, b)) = bytes.next() {
        match b {
            b'"' => {
                while let Some((_, b)) = bytes.next() {
                    match b {
                        b'\\' => _ = bytes.next(),
                        b'"' => break,
                        _ => {}
                    }
                }
            }
            b'\'' | b'`' | b'/' => return vec![],
            b' ' | b'\n' | b'\r' | b'\t' => match out.last_mut() {
                Some(last) if last.0 + last.1 == at + i as u32 => {
                    last.1 += 1;
                    last.2 |= b == b'\n';
                }
                _ => out.push((at + i as u32, 1, b == b'\n')),
            },
            _ => {}
        }
    }
    out
}

/// What stands between `l` and `r` (with `next` after it) where white space or comments were: a
/// line break where a `line` ended and the two could be two statements, a blank where they would
/// read as one word, number or sign, or as the start of a comment.
fn between(l: char, r: char, next: Option<char>, line: bool) -> &'static str {
    let word = |c: char| crate::scan::is_word(c) || matches!(c, '#' | '\\' | '@') || !c.is_ascii();
    // Two signs that are one when they touch, or start a comment.
    const ONE: [&str; 26] = [
        "++", "--", "**", "&&", "||", "??", "?.", "=>", "==", "!=", "<=", ">=", "<<", ">>", "+=",
        "-=", "*=", "/=", "%=", "&=", "|=", "^=", "//", "/*", "..", "<!",
    ];
    let signs = ONE.iter().any(|s| s.chars().eq([l, r]));
    let digit_next = next.is_some_and(|c| c.is_ascii_digit());
    // After the line break of a first line `#!…`.
    if l.is_whitespace() {
        return "";
    }
    if line {
        // After these a statement can't have ended, nor before those; `.then` goes on.
        let goes_on = "{([,;".contains(l)
            || "})]".contains(r)
            || (r == '.' && !digit_next && !l.is_ascii_digit());
        return if goes_on { "" } else { "\n" };
    }
    let one = word(l) && word(r) || signs || word(l) && r == '.' || l == '.' && word(r);
    if one {
        " "
    } else {
        ""
    }
}

impl Map {
    /// The place in the source of byte `at` of `text`, where one is known.
    pub fn source_of(&self, at: u32) -> Option<u32> {
        let i = self.places.partition_point(|(to, _)| *to <= at);
        let (to, from) = self.places.get(i.checked_sub(1)?)?;
        Some(from + (at - to))
    }

    /// A source map (version 3) of `text`, written from `source`, which is named `name`.
    pub fn to_json(&self, name: &str, source: &str, text: &str) -> String {
        let (lines, columns) = (Lines::of(source), Lines::of(text));
        let mut mappings = String::new();
        let mut line = 0;
        // The column written to, the source, its line and its column, each told as a step.
        let mut last = [0i64; 4];
        let mut points: Vec<(u32, u32)> = vec![];
        for (i, &(to, from)) in self.places.iter().enumerate() {
            let end = self.places.get(i + 1).map_or(text.len() as u32, |p| p.0);
            points.push((to, from));
            // A copied part goes on over its lines; each line of a map starts anew.
            for (n, _) in text[to as usize..end as usize].match_indices('\n') {
                let n = n as u32 + 1;
                if to + n < end && source.get((from + n) as usize..).is_some() {
                    points.push((to + n, from + n));
                }
            }
        }
        for (to, from) in points {
            let (l, c) = columns.at(text, to);
            let (sl, sc) = lines.at(source, from);
            if l > line {
                mappings.extend(std::iter::repeat_n(';', l - line));
                (line, last[0]) = (l, 0);
            } else if !mappings.is_empty() && !mappings.ends_with(';') {
                mappings.push(',');
            }
            let now = [c as i64, 0, sl as i64, sc as i64];
            for (now, before) in now.into_iter().zip(&mut last) {
                vlq(now - *before, &mut mappings);
                *before = now;
            }
        }
        format!(
            "{{\"version\":3,\"sources\":[{}],\"sourcesContent\":[{}],\"names\":[],\"mappings\":\"{mappings}\"}}",
            string(name),
            string(source)
        )
    }
}

/// Where the lines of a text start.
struct Lines(Vec<u32>);

impl Lines {
    fn of(text: &str) -> Lines {
        let starts = text.match_indices('\n').map(|(i, _)| i as u32 + 1);
        Lines(std::iter::once(0).chain(starts).collect())
    }

    /// The line and the column of byte `at`, from 0, the column in UTF-16 units.
    fn at(&self, text: &str, at: u32) -> (usize, usize) {
        let line = self.0.partition_point(|s| *s <= at) - 1;
        let before = &text[self.0[line] as usize..at as usize];
        (line, before.encode_utf16().count())
    }
}

fn vlq(n: i64, out: &mut String) {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut n = (n.unsigned_abs() << 1) | u64::from(n < 0);
    loop {
        let more = n > 31;
        out.push(DIGITS[(n & 31) as usize + if more { 32 } else { 0 }] as char);
        n >>= 5;
        if !more {
            return;
        }
    }
}

/// `s` as a string literal, of JavaScript and of JSON.
pub(crate) fn string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out += "\\\"",
            '\\' => out += "\\\\",
            '\n' => out += "\\n",
            '\r' => out += "\\r",
            '\t' => out += "\\t",
            // A line break to JavaScript before ES2019, and to some tools still.
            c if c < ' ' || matches!(c, '\u{2028}' | '\u{2029}' | '\u{7f}') => {
                out += &format!("\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
