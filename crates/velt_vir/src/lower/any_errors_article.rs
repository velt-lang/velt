//! The article before a type's name in a `TypeError`.

/// The words before the type name `want` in a `TypeError`: its article, or "an object" before
/// an object type ("an object { n: number }").
pub(in crate::lower) fn article_of(want: &str) -> &'static str {
    match want.starts_with('{') {
        true => "an object",
        false => article(want),
    }
}

/// The indefinite article before `word` ("an Animal", "a Map").
pub(super) fn article(word: &str) -> &'static str {
    match word.chars().next().map(|c| c.to_ascii_lowercase()) {
        Some('a' | 'e' | 'i' | 'o' | 'u') => "an",
        _ => "a",
    }
}
