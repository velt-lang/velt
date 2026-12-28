//! The random body edits of the warm-against-cold test (`warm_tests.rs`).

/// The line tables of `p`'s functions, by function name: the file, line and column each
/// statement is from. Without the functions nothing uses, which a kept program and a cold one have
/// others of, and what the tables of all functions say of them.
pub(super) fn lines(p: &velt_vir::vir::Program) -> std::collections::BTreeMap<String, String> {
    let place = |l: &velt_vir::vir::SrcLoc| {
        let file = p.files.get(l.file as usize).map_or("?", String::as_str);
        format!("{file}:{}:{}", l.line, l.col)
    };
    let mut p = p.clone();
    velt_opt::remove_unused_functions(&mut p);
    (p.funcs.iter())
        .map(|f| {
            let places = f.locs.iter().flatten().map(|l| l.as_ref().map(place));
            (
                f.symbol.clone(),
                format!("{:?}", places.collect::<Vec<_>>()),
            )
        })
        .collect()
}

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

/// The byte ranges of the bodies of `src`'s declarations, those of function literals in
/// initializers included (the script's statements aside).
fn bodies(src: &str) -> Vec<(usize, usize)> {
    use velt_syntax::ast::ItemKind;
    let (module, _) = velt_syntax::parse_file(velt_common::FileId(0), src);
    (module.items.iter())
        .filter(|i| {
            !matches!(&i.kind, ItemKind::Function(f) if velt_syntax::is_script_main(&f.sig.name))
        })
        .flat_map(|item| velt_syntax::bodies::bodies(src, item))
        .map(|b| (b.span.lo as usize, b.span.hi as usize))
        .collect()
}

/// One random edit inside a body of `src`: lines added at its start, or a number literal changed (to one of the same length,
/// or another), or a string literal changed, or nothing when the body it picked has neither.
pub(super) fn mutate(src: &str, rng: &mut Rng) -> Option<String> {
    let mut bodies = bodies(src);
    bodies.sort_unstable();
    let &(lo, hi) = bodies.get(rng.below(bodies.len()))?;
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
    // A comment of a few lines first: every line after it moves.
    if text.starts_with('{') && rng.below(4) == 0 {
        let lines = "\n  // a line".repeat(1 + rng.below(3));
        return Some(format!("{}{{{lines}\n{}", &src[..lo], &src[lo + 1..]));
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

/// One random mistake inside a body of `src`: a name nothing declares, or a literal of another type
/// (an edit that parses, but now and then a right one).
pub(super) fn mutate_wrong(src: &str, rng: &mut Rng) -> Option<String> {
    let mut bodies = bodies(src);
    bodies.sort_unstable();
    let &(lo, hi) = bodies.get(rng.below(bodies.len()))?;
    let text = &src[lo..hi];
    // Its words, and its strings without an escape.
    let word = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let mut tokens = vec![];
    let mut rest = 0;
    while let Some(at) = text[rest..].find(|c| word(c) || c == '"') {
        let start = rest + at;
        let len = match &text[start..] {
            s if s.starts_with('"') => match s[1..].find(['"', '\\', '\n']) {
                Some(end) if s[1 + end..].starts_with('"') => end + 2,
                _ => 1,
            },
            s => s.find(|c| !word(c)).unwrap_or(s.len()),
        };
        rest = start + len;
        tokens.push((start, rest));
    }
    let &(s, e) = tokens.get(rng.below(tokens.len()))?;
    let new = match text[s..e].chars().next()? {
        '"' => "12345",
        '0'..='9' => "\"twelve\"",
        _ => "missingName",
    };
    let out = format!("{}{}{new}{}", &src[..lo], &text[..s], &src[lo + e..]);
    let (_, diags) = velt_syntax::parse_file(velt_common::FileId(0), &out);
    (!diags.iter().any(velt_common::Diagnostic::is_error)).then_some(out)
}
