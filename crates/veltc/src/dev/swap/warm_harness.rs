//! What the warm-against-cold test (`warm_tests.rs`) compares programs by, and the random body
//! edits it makes.

use std::collections::{HashMap, HashSet};

/// `vir` with every aggregate, extern and static named by what it is rather than by its index,
/// and their own lines left out: a kept lowering adds new ones after its own and keeps those an
/// edit no longer uses, where a cold lowering numbers what it meets in order. (An aggregate names
/// the aggregates of its fields; a cycle stays a bare `agg#…`.) Functions are named too, and
/// compared in name order.
pub(super) fn by_content(vir: &str) -> String {
    let kinds = ["agg#", "extern#", "static#"];
    let mut defs: HashMap<String, String> = HashMap::new();
    for line in vir.lines() {
        for kind in kinds {
            if let Some(rest) = line.strip_prefix(kind) {
                if let Some((n, def)) = rest.split_once(' ') {
                    defs.insert(format!("{kind}{n}"), def.to_string());
                }
            }
        }
    }
    fn names(text: &str, defs: &HashMap<String, String>, open: &mut Vec<String>) -> String {
        let mut out = String::new();
        let mut rest = text;
        loop {
            let at = ["agg#", "extern#", "static#"]
                .iter()
                .filter_map(|k| rest.find(k).map(|i| (i, k.len())))
                .min();
            let Some((i, len)) = at else {
                out.push_str(rest);
                return out;
            };
            out.push_str(&rest[..i]);
            let digits = rest[i + len..]
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len() - i - len);
            let id = &rest[i..i + len + digits];
            match defs.get(id) {
                Some(def) if !open.iter().any(|o| o == id) => {
                    open.push(id.to_string());
                    let named = names(def, defs, open);
                    open.pop();
                    out.push_str(&format!("{}[{named}]", &id[..len - 1]));
                }
                _ => out.push_str(id),
            }
            rest = &rest[i + len + digits..];
        }
    }
    // Functions by name: `fn#N <linkage> <name>(…`.
    let mut fns: HashMap<String, String> = HashMap::new();
    for line in vir.lines() {
        if let Some(rest) = line.strip_prefix("fn#") {
            let mut words = rest.splitn(3, ' ');
            if let (Some(n), Some(_), Some(name)) = (words.next(), words.next(), words.next()) {
                let name = name.split('(').next().unwrap_or(name);
                fns.insert(format!("fn#{n}"), format!("fn[{name}]"));
            }
        }
    }
    let fn_names = |line: &str| -> String {
        let mut out = String::new();
        let mut rest = line;
        while let Some(i) = rest.find("fn#") {
            out.push_str(&rest[..i]);
            let digits = rest[i + 3..]
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(rest.len() - i - 3);
            let id = &rest[i..i + 3 + digits];
            out.push_str(fns.get(id).map_or(id, String::as_str));
            rest = &rest[i + 3 + digits..];
        }
        out.push_str(rest);
        out
    };
    // The functions in name order (a kept program keeps its numbering, adding new ones last),
    // each a block from its header to the next top-level line.
    let mut blocks: Vec<String> = vec![];
    for line in vir.lines() {
        if kinds.iter().any(|k| line.starts_with(k)) {
            continue;
        }
        let line = fn_names(&names(line, &defs, &mut vec![]));
        let top = !line.starts_with(' ') && !line.starts_with('}');
        match blocks.last_mut() {
            Some(b) if !top => b.push_str(&line),
            _ => blocks.push(line),
        }
        if let Some(b) = blocks.last_mut() {
            b.push('\n');
        }
    }
    // An internal function no code calls or names never runs: a kept program keeps those the
    // edit stopped reaching (some stay named by its tables), a cold one never builds them.
    blocks.retain(|b| !b.trim().is_empty());
    let mut blocks: Vec<Option<String>> = blocks.into_iter().map(Some).collect();
    // The functions each block names (past its own header), and how many blocks name each one.
    let named: Vec<HashSet<String>> = (blocks.iter().flatten())
        .map(|b| match b.starts_with("fn[") {
            true => fns_named(b.split_once('\n').map_or("", |(_, body)| body)),
            false => fns_named(b),
        })
        .collect();
    let internal: Vec<Option<String>> = (blocks.iter().flatten())
        .map(|b| {
            let (name, rest) = b.strip_prefix("fn[")?.split_once(']')?;
            (rest.starts_with(" internal ")).then(|| name.to_string())
        })
        .collect();
    let mut at: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, name) in internal.iter().enumerate() {
        if let Some(name) = name {
            at.entry(name).or_default().push(i);
        }
    }
    // By other blocks than its own: a function only it calls is unused.
    let mut users = vec![0usize; blocks.len()];
    for (j, names) in named.iter().enumerate() {
        for &i in names.iter().filter_map(|n| at.get(n.as_str())).flatten() {
            users[i] += usize::from(i != j);
        }
    }
    let mut unused: Vec<usize> = (0..blocks.len())
        .filter(|&i| internal[i].is_some() && users[i] == 0)
        .collect();
    while let Some(j) = unused.pop() {
        blocks[j] = None;
        let names = named[j].iter().filter_map(|n| at.get(n.as_str()));
        for &i in names.flatten().filter(|&&i| i != j) {
            users[i] -= 1;
            if users[i] == 0 {
                unused.push(i);
            }
        }
    }
    let mut blocks: Vec<String> = blocks.into_iter().flatten().collect();
    blocks.sort();
    blocks.concat()
}

/// The line tables of `p`'s functions, by function name: the file, line and column each
/// statement is from.
pub(super) fn lines(p: &velt_vir::vir::Program) -> std::collections::BTreeMap<String, String> {
    let place = |l: &velt_vir::vir::SrcLoc| {
        let file = p.files.get(l.file as usize).map_or("?", String::as_str);
        format!("{file}:{}:{}", l.line, l.col)
    };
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

/// The names in the `fn[name]`s of `text`.
fn fns_named(text: &str) -> HashSet<String> {
    (text.split("fn[").skip(1))
        .filter_map(|t| Some(t.split_once(']')?.0.to_string()))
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
            if i < b.len() && b[i] == b'"' && i - start > 1 {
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
                1 => (n + 1).to_string(),
                _ => (n * 10 + 7).to_string(),
            };
            (s, e, new)
        }
        _ if !strings.is_empty() => {
            let (s, e) = strings[rng.below(strings.len())];
            let new = match rng.below(2) {
                0 => format!("{}Z", &text[s..e - 1]),
                _ => format!("{}!", &text[s..e]),
            };
            (s, e, new)
        }
        _ => return None,
    };
    Some(format!(
        "{}{}{}{}",
        &src[..lo],
        &text[..s],
        new,
        &src[lo + e..]
    ))
}
