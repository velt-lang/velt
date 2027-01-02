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
}

impl Out {
    pub fn from(&mut self, at: u32) {
        self.mark(self.text.len() as u32, at);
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
        self.text += text;
    }

    pub fn add(&mut self, o: Out) {
        let here = self.text.len() as u32;
        for (to, from) in o.places {
            self.mark(here + to, from);
        }
        self.text += &o.text;
    }

    fn mark(&mut self, here: u32, at: u32) {
        match self.places.last_mut() {
            Some(last) if last.0 == here => last.1 = at,
            _ => self.places.push((here, at)),
        }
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
