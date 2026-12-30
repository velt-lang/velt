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
            let places: Vec<_> = (f.locs.iter().flatten())
                .map(|l| l.as_ref().map(place))
                .collect();
            // A function the compiler makes may have no place at all, and more statements in a kept
            // program: its tables of functions still know those an edit took away.
            let said = match places.iter().any(Option::is_some) {
                true => format!("{places:?}"),
                false => String::new(),
            };
            (f.symbol.clone(), said)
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

/// The places in `src` of what a check notes by its place: calls, casts, function literals, reads and
/// what is thrown.
fn noted_places(src: &str) -> Vec<(usize, usize)> {
    use velt_syntax::ast::{Expr, ExprKind as E, Stmt, StmtKind as S};
    struct Found(Vec<(usize, usize)>);
    impl<'a> velt_syntax::visit::Visit<'a> for Found {
        fn stmt(&mut self, s: &'a Stmt) {
            if let S::Throw(e) = &s.kind {
                self.0.push((e.span.lo as usize, e.span.hi as usize));
            }
        }
        fn expr(&mut self, e: &'a Expr) {
            let noted = matches!(
                e.kind,
                E::Call { .. }
                    | E::New { .. }
                    | E::Cast { .. }
                    | E::Arrow { .. }
                    | E::Await(_)
                    | E::NonNull(_)
                    | E::Member { .. }
                    | E::Index { .. }
            );
            if noted {
                self.0.push((e.span.lo as usize, e.span.hi as usize));
            }
        }
    }
    let (module, _) = velt_syntax::parse_file(velt_common::FileId(0), src);
    let mut found = Found(vec![]);
    velt_syntax::visit::walk_module(&module, &mut found);
    found.0.sort_unstable();
    found.0.dedup();
    found.0.retain(|&(lo, hi)| src.get(lo..hi).is_some());
    found.0
}

/// `text`, an expression, with spaces inside so that it is `len` long.
fn as_long(text: &str, len: usize) -> Option<String> {
    let more = " ".repeat(len.checked_sub(text.len())?);
    let at = match (
        text.ends_with([')', ']']),
        text.find("=> "),
        text.find(" as "),
    ) {
        _ if more.is_empty() => 0,
        (true, ..) => text.len() - 1,
        (_, Some(i), _) => i + 2,
        (_, _, Some(i)) => i,
        _ => text.rfind('.').filter(|i| !text[i + 1..].contains('"'))?,
    };
    Some(format!("{}{more}{}", &text[..at], &text[at..]))
}

/// One edit inside a body of `src` that moves nothing: an expression a check may have noted something of
/// becomes another one, as long as it was. One of the program's own, or one made with a name in it.
pub(super) fn mutate_in_place(src: &str, rng: &mut Rng) -> Option<String> {
    let bodies = bodies(src);
    let all = noted_places(src);
    let own: Vec<(usize, usize)> = (all.iter().copied())
        .filter(|&(s, e)| bodies.iter().any(|&(lo, hi)| lo < s && e < hi))
        .collect();
    for _ in 0..40 {
        let &(s, e) = own.get(rng.below(own.len()))?;
        let text = &src[s..e];
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let names: Vec<&str> = (text.split(|c| !word(c)))
            .filter(|n| n.starts_with(|c: char| c.is_ascii_lowercase() || c == '_'))
            .collect();
        let new = match (rng.below(2), names.is_empty()) {
            (0, false) => {
                let n = names[rng.below(names.len())];
                match rng.below(8) {
                    0 | 1 => format!("({n} as any)"),
                    2 => format!("({n} as any)()"),
                    3 => format!("({n} as any).a"),
                    4 => format!("String({n})"),
                    5 => format!("(() => {n})()"),
                    6 => format!("{n}(1)"),
                    _ => format!("({n}!)"),
                }
            }
            _ => {
                let &(s, e) = all.get(rng.below(all.len()))?;
                src[s..e].to_string()
            }
        };
        let Some(new) = as_long(&new, e - s).filter(|n| n != text) else {
            continue;
        };
        let out = format!("{}{new}{}", &src[..s], &src[e..]);
        let (_, diags) = velt_syntax::parse_file(velt_common::FileId(0), &out);
        if !diags.iter().any(velt_common::Diagnostic::is_error) {
            return Some(out);
        }
    }
    None
}
