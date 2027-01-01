//! Steps through the text between two known places of the syntax tree, where only white space,
//! comments and punctuation stand.

/// The first place at or after `at` that is neither white space nor in a comment.
pub(crate) fn skip(src: &str, at: u32) -> u32 {
    let mut at = at as usize;
    loop {
        let rest = &src[at..];
        let next = rest.trim_start();
        at += rest.len() - next.len();
        let end = if next.starts_with("//") {
            next.find('\n')
        } else if next.starts_with("/*") {
            next.find("*/").map(|n| n + 2)
        } else {
            return at as u32;
        };
        at += end.unwrap_or(next.len());
    }
}

/// The end of `what` if it comes next.
pub(crate) fn next(src: &str, at: u32, what: &str) -> Option<u32> {
    let at = skip(src, at);
    src[at as usize..]
        .starts_with(what)
        .then_some(at + what.len() as u32)
}

/// The end of any number of `what` that come next.
pub(crate) fn next_all(src: &str, mut at: u32, what: &str) -> u32 {
    while let Some(end) = next(src, at, what) {
        at = end;
    }
    at
}

/// The next word and where it stands (`readonly`), if a word comes next.
pub(crate) fn word(src: &str, at: u32) -> Option<(u32, &str)> {
    let at = skip(src, at);
    let rest = &src[at as usize..];
    let end = rest.find(|c: char| !is_word(c)).unwrap_or(rest.len());
    (end > 0).then(|| (at, &rest[..end]))
}

pub(crate) fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// The first of `what` from `at` on, outside comments, strings and brackets of any kind. (`<` and
/// `>` are brackets: this reads types and lists of parameters, not expressions.)
pub(crate) fn find(src: &str, at: u32, what: &[char]) -> Option<u32> {
    let mut depth = 0i32;
    let mut at = skip(src, at);
    let mut before = ' ';
    while let Some(c) = src[at as usize..].chars().next() {
        // The `>` of `=>` is no bracket.
        if depth == 0 && what.contains(&c) && !(c == '>' && before == '=') {
            return Some(at);
        }
        match c {
            '"' | '\'' | '`' => {
                at = string_end(src, at);
                before = c;
                at = skip(src, at);
                continue;
            }
            '(' | '[' | '{' | '<' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            '>' if before != '=' => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return None;
        }
        before = c;
        at += c.len_utf8() as u32;
        at = skip(src, at);
    }
    None
}

/// The end of the bracketed list that comes next (`<K, V>`, `(…)`).
pub(crate) fn list_end(src: &str, at: u32, open: char, close: char) -> Option<u32> {
    let from = next(src, at, open.encode_utf8(&mut [0; 4]))?;
    find(src, from, &[close]).map(|end| end + close.len_utf8() as u32)
}

fn string_end(src: &str, at: u32) -> u32 {
    let bytes = src.as_bytes();
    let quote = bytes[at as usize];
    let mut i = at as usize + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            c if c == quote => return i as u32 + 1,
            _ => i += 1,
        }
    }
    bytes.len() as u32
}
