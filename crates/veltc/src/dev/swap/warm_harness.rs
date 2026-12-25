//! The random body edits of the warm-against-cold test (`warm_tests.rs`).

pub(super) use super::compare::by_content;

/// A small deterministic generator (xorshift), for the random edits.
pub(super) struct Rng(pub(super) u64);

impl Rng {
    pub(super) fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
}

/// The byte ranges of the bodies of `src`'s functions and methods (the script's statements and
/// nested functions aside).
fn bodies(src: &str) -> Vec<(usize, usize)> {
    use velt_syntax::ast::ItemKind;
    let (module, _) = velt_syntax::parse_file(velt_common::FileId(0), src);
    let mut out = vec![];
    for item in &module.items {
        match &item.kind {
            ItemKind::Function(f) if !velt_syntax::is_script_main(&f.sig.name) => {
                out.push(f.body.span)
            }
            ItemKind::Class(t) | ItemKind::Struct(t) => {
                out.extend(t.constructor.as_ref().map(|c| c.body.span));
                out.extend(t.methods.iter().map(|m| m.decl.body.span));
            }
            _ => {}
        }
    }
    (out.into_iter())
        .map(|s| (s.lo as usize, s.hi as usize))
        .filter(|&(lo, hi)| lo < hi && hi <= src.len())
        .collect()
}

/// One random edit inside a body of `src` (the last one, or any): a number literal changed (to one of the same length,
/// or another), or a string literal changed, or nothing when the body it picked has neither.
pub(super) fn mutate(src: &str, rng: &mut Rng) -> Option<String> {
    let mut bodies = bodies(src);
    bodies.sort_unstable();
    // Half the edits are in the file's last function, which may change length and still reload
    // warm (an edit elsewhere that does refuses: it moves what follows).
    let pick = match rng.below(2) {
        0 => bodies.len().checked_sub(1)?,
        _ => rng.below(bodies.len()),
    };
    let &(lo, hi) = bodies.get(pick)?;
    let text = &src[lo..hi];
    let b = text.as_bytes();
    let word = |i: usize| b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'.';
    let mut numbers = vec![];
    let mut strings = vec![];
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_digit() && (i == 0 || !word(i - 1)) {
            let start = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            if i == b.len() || !word(i) {
                numbers.push((start, i));
            }
            continue;
        }
        if b[i] == b'"' {
            let start = i;
            i += 1;
            while i < b.len() && b[i] != b'"' && b[i] != b'\\' && b[i] != b'\n' {
                i += 1;
            }
            // The program's last `%o` gone, a kept check still allows for one (`compare.rs`).
            let shows_hidden = text.get(start..i).is_some_and(|s| s.contains("%o"));
            if i < b.len() && b[i] == b'"' && i - start > 1 && !shows_hidden {
                strings.push((start + 1, i));
            }
        }
        i += 1;
    }
    let (s, e, new) = match rng.below(3) {
        0 | 1 if !numbers.is_empty() => {
            let (s, e) = numbers[rng.below(numbers.len())];
            let n: u64 = text[s..e].parse().ok()?;
            let new = match rng.below(3) {
                0 => (n % 9 + 1 + n / 10 * 10).to_string(),
                1 => n.checked_add(1)?.to_string(),
                _ => n.checked_mul(10)?.checked_add(7)?.to_string(),
            };
            (s, e, new)
        }
        _ if !strings.is_empty() => {
            let (s, e) = strings[rng.below(strings.len())];
            let last = text[s..e].char_indices().last().map_or(s, |(i, _)| s + i);
            let new = match rng.below(2) {
                0 => format!("{}Z", &text[s..last]),
                _ => format!("{}!", &text[s..e]),
            };
            (s, e, new)
        }
        _ => return None,
    };
    let out = format!("{}{}{}{}", &src[..lo], &text[..s], new, &src[lo + e..]);
    // A quote inside a template or a regex is no string's: such an edit may not parse.
    let (_, diags) = velt_syntax::parse_file(velt_common::FileId(0), &out);
    (!diags.iter().any(velt_common::Diagnostic::is_error)).then_some(out)
}
