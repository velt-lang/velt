//! Whether a source binds the name `globalThis` (`symbol_keys.rs`: `[globalThis.Symbol.<name>]`
//! is the well-known key only where the name is the global object's). The parser doesn't know
//! scopes, so the whole source is read once: every `globalThis` in its code (not in a comment
//! or a string) must be followed by `.`, as a read of the global object's member is. A
//! declaration of the name (`function f(globalThis: T)`, `const globalThis = …`,
//! `{ globalThis }`) is followed by something else, and so is any other use of the bare name
//! (`const g = globalThis`), which keeps the key as the expression it reads, as before (#4384).

/// Is every `globalThis` in the code of `src` followed by `.` (whitespace and comments between)?
pub(super) fn global_this_free(src: &str) -> bool {
    let b = src.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'/') || b.get(i + 1) == Some(&b'*') => {
                i = skip_comment(b, i)
            }
            q @ (b'"' | b'\'' | b'`') => i = skip_quoted(b, i, q),
            c if is_word(c) => {
                let start = i;
                while i < b.len() && is_word(b[i]) {
                    i += 1;
                }
                if &b[start..i] == b"globalThis" && !followed_by_dot(b, i) {
                    return false;
                }
            }
            _ => i += 1,
        }
    }
    true
}

/// A byte of a name (non-ASCII bytes too: a name may hold any letter).
fn is_word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'$' || c >= 0x80
}

/// The position after the comment starting at `i` (`//` or `/*`).
fn skip_comment(b: &[u8], i: usize) -> usize {
    if b[i + 1] == b'/' {
        return b[i..]
            .iter()
            .position(|&c| c == b'\n')
            .map_or(b.len(), |n| i + n);
    }
    (i + 2..b.len().saturating_sub(1))
        .find(|&j| b[j] == b'*' && b[j + 1] == b'/')
        .map_or(b.len(), |j| j + 2)
}

/// The position after the string or template quoted by `q` starting at `i`. A template's
/// `${…}` parts are skipped with it: a declaration can't be in one.
fn skip_quoted(b: &[u8], mut i: usize, q: u8) -> usize {
    i += 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            c if c == q => return i + 1,
            b'\n' if q != b'`' => return i,
            _ => i += 1,
        }
    }
    b.len()
}

/// Is the code at `i` (past whitespace and comments) a `.` that isn't a spread's `...`?
fn followed_by_dot(b: &[u8], mut i: usize) -> bool {
    loop {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        match (b.get(i), b.get(i + 1)) {
            (Some(b'/'), Some(b'/' | b'*')) => i = skip_comment(b, i),
            (Some(b'.'), next) => return next != Some(&b'.'),
            _ => return false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::global_this_free;

    #[test]
    fn reads_of_the_global_object_only() {
        assert!(global_this_free(
            "class R { [globalThis.Symbol.iterator]() {} }"
        ));
        assert!(global_this_free(
            "x[globalThis . Symbol.iterator]; globalThis /* c */ .process"
        ));
        // Comments and strings don't count.
        assert!(global_this_free(
            "// `globalThis` alone\nconst s = \"globalThis\" + 'globalThis' + `globalThis`;"
        ));
        assert!(global_this_free(
            "/* globalThis */ myglobalThis = globalThisX;"
        ));
        assert!(global_this_free(""));
    }

    #[test]
    fn a_binding_or_a_bare_read_of_the_name() {
        assert!(!global_this_free(
            "function f(globalThis: T) { return x[globalThis.Symbol.iterator]; }"
        ));
        assert!(!global_this_free(
            "function f() { const globalThis = { Symbol: s }; }"
        ));
        assert!(!global_this_free("const { globalThis } = o;"));
        assert!(!global_this_free("const g = globalThis;"));
        assert!(!global_this_free("f(...globalThis)"));
        assert!(!global_this_free("globalThis?.Symbol"));
        assert!(!global_this_free("const t = `${x}`; let globalThis = 1;"));
        assert!(!global_this_free("globalThis"));
    }
}
