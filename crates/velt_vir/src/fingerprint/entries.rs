//! The spelling of a function with std's prebuilt hooks by their entry points.

use std::sync::OnceLock;

use rustc_hash::FxHashMap;

use super::{fingerprint, Fingerprint};

/// [`super::Canon::function_hooks_as_entries`] of the function whose canonical text is `text`.
pub fn hooks_as_entries(text: &str) -> Fingerprint {
    let entries = hook_entries();
    // Words are separated by spaces and lines by newlines; a function's name is a word.
    let ends = |b: &u8| matches!(b, b' ' | b'\n');
    let (bytes, mut out, mut done) = (text.as_bytes(), String::new(), 0);
    for (at, _) in text.match_indices('F') {
        if at > 0 && !ends(&bytes[at - 1]) {
            continue;
        }
        let word = &bytes[at + 1..];
        let end = at + 1 + word.iter().position(ends).unwrap_or(word.len());
        if let Some(entry) = entries.get(&text[at + 1..end]) {
            out.reserve(text.len() - done);
            out.push_str(&text[done..at]);
            out.push('E');
            out.push_str(entry);
            done = end;
        }
    }
    if done == 0 {
        return fingerprint(text);
    }
    out.push_str(&text[done..]);
    fingerprint(&out)
}

/// Is `symbol` a function that [`hooks_as_entries`] spells as its entry point?
pub fn has_entry(symbol: &str) -> bool {
    hook_entries().contains_key(symbol)
}

/// Each prebuilt hook's function (its mangled qualified name) to its entry point's symbol in its
/// module's object ([`super::Canon::function_hooks_as_entries`]).
fn hook_entries() -> &'static FxHashMap<String, String> {
    use velt_common::std_hooks::{prebuilt, HOOKS};
    static ENTRIES: OnceLock<FxHashMap<String, String>> = OnceLock::new();
    ENTRIES.get_or_init(|| {
        (HOOKS.iter())
            .filter(|h| h.prebuilt)
            .map(|h| (crate::mangle::mangle(h.qualified()), prebuilt::symbol(h)))
            .collect()
    })
}
