//! Cutting a module that `opt` has optimized into parts, which `llc` compiles side by side.
//!
//! `opt` sees the whole program, so nothing is lost between functions, and `llc` works on one
//! function at a time: the parts' code is the whole module's. What the cut saves is time (`llc` is
//! a third of a WebAssembly release build) and memory: `llc` keeps the machine code of every
//! function of its module, more than `opt` needs, and a part has a fixed size ([`PART_BYTES`]).
//!
//! The module is text, one line an entry but for the functions:
//! - functions go to the parts in their order, and a global goes to the part of the first function
//!   that uses it, itself or through other globals;
//! - a definition that another part names loses its local linkage for a `hidden` one, and the
//!   other part declares it. When the program is several modules (`units`), such a name gets the
//!   module's tag, as another module may have a local definition of the same name;
//! - declarations, metadata, attribute groups and types go to every part that names them.
//!
//! A module with something else in it (debug info, inline assembly of a module, a function's
//! address of a block in a global, a definition without a name) is not cut. Where the cuts are depends
//! on the module alone, never on the machine, so a program's bytes are the same everywhere.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};

/// A part holds about so much text of functions. `llc` needs about 150 MB for one.
pub(super) const PART_BYTES: usize = 4 << 20;

/// What an entry of the module is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Function,
    Global,
    Alias,
    /// A function or global of another object.
    Declared,
}

/// A named entry of the module.
struct Entry<'a> {
    kind: Kind,
    /// Its lines, without the last line's end.
    text: &'a str,
    /// The entries its text names (ascending).
    names: Vec<u32>,
    /// The metadata its text names (ascending).
    metadata: Vec<u32>,
    /// The part that defines it.
    part: u32,
    /// Another part names it.
    shared: bool,
}

/// A piece of metadata.
struct Metadata<'a> {
    line: &'a str,
    /// The metadata it names.
    inner: Vec<u32>,
    /// The entries it names (the functions a call may reach).
    names: Vec<u32>,
}

/// A module and where its parts are.
pub(super) struct Parts<'a> {
    /// The lines every part starts with: target, types, comdats, attribute groups.
    head: Vec<&'a str>,
    /// The named metadata, which every part has.
    named: Vec<&'a str>,
    entries: Vec<Entry<'a>>,
    metadata: HashMap<u32, Metadata<'a>>,
    /// The entries by name.
    index: HashMap<&'a str, u32>,
    count: u32,
}

impl<'a> Parts<'a> {
    /// The parts of `module`, of about `part_bytes` each: `None` when it is to stay whole, for its
    /// size or for what is in it.
    pub(super) fn of(module: &'a str, part_bytes: usize) -> Option<Parts<'a>> {
        if module.len() < 2 * part_bytes {
            return None;
        }
        let mut parts = Parts::read(module)?;
        parts.place(part_bytes);
        (parts.count > 1).then_some(parts)
    }

    /// How many there are: two at least.
    pub(super) fn count(&self) -> usize {
        self.count as usize
    }

    /// The entries of `module`; `None` when a line is none this knows.
    fn read(module: &'a str) -> Option<Parts<'a>> {
        let (mut head, mut named) = (Vec::new(), Vec::new());
        let mut entries: Vec<(Kind, &'a str)> = Vec::new();
        let mut index: HashMap<&'a str, u32> = HashMap::new();
        let mut numbered: Vec<(u32, &'a str)> = Vec::new();
        let mut rest = module;
        while !rest.is_empty() {
            let end = rest.find('\n').unwrap_or(rest.len());
            let (line, mut next) = (&rest[..end], rest.get(end + 1..).unwrap_or(""));
            let (kind, name) = match line.as_bytes().first() {
                None | Some(b';') => {
                    rest = next;
                    continue;
                }
                Some(b'@') => {
                    let name = own_name(line)?;
                    let words = line[name.len()..].strip_prefix(" = ")?;
                    (global_kind(words)?, name)
                }
                Some(b'd') if line.starts_with("define ") => {
                    if line.starts_with("define available_externally ") || !line.ends_with('{') {
                        return None;
                    }
                    (Kind::Function, own_name(&line[function_name(line)?..])?)
                }
                Some(b'd') if line.starts_with("declare ") => {
                    (Kind::Declared, own_name(&line[function_name(line)?..])?)
                }
                Some(b'!') => {
                    if line[1..].starts_with(|c: char| c.is_ascii_digit()) {
                        let (number, _) = line[1..].split_once(" = ")?;
                        numbered.push((number.parse().ok()?, line));
                    } else if line.starts_with("!llvm.dbg.cu ") {
                        return None;
                    } else {
                        named.push(line);
                    }
                    rest = next;
                    continue;
                }
                _ => {
                    let known = ["source_filename ", "target ", "attributes #", "%", "$"];
                    if !known.iter().any(|k| line.starts_with(k)) {
                        return None;
                    }
                    head.push(line);
                    rest = next;
                    continue;
                }
            };
            let mut text = line;
            if kind == Kind::Function {
                let end = end
                    + next.find("\n}\n").map(|i| i + 3).or_else(|| {
                        // The module's last line, without an end.
                        next.ends_with("\n}").then_some(next.len() + 1)
                    })?;
                text = &rest[..end];
                next = rest.get(end + 1..).unwrap_or("");
            }
            index.insert(name, entries.len() as u32);
            entries.push((kind, text));
            rest = next;
        }
        let entries = (entries.into_iter())
            .map(|(kind, text)| {
                let (mut names, mut uses) = (Vec::new(), Vec::new());
                scan(text, |n| index.get(n).copied(), &mut names, &mut uses)?;
                if kind != Kind::Function && text.contains("blockaddress(") {
                    return None;
                }
                Some(Entry {
                    kind,
                    text,
                    names,
                    metadata: uses,
                    part: u32::MAX,
                    shared: false,
                })
            })
            .collect::<Option<_>>()?;
        let metadata = (numbered.into_iter())
            .map(|(number, line)| {
                let (mut names, mut inner) = (Vec::new(), Vec::new());
                let text = line.split_once(" = ")?.1;
                scan(text, |n| index.get(n).copied(), &mut names, &mut inner)?;
                let m = Metadata { line, inner, names };
                Some((number, m))
            })
            .collect::<Option<_>>()?;
        Some(Parts {
            head,
            named,
            entries,
            metadata,
            index,
            count: 1,
        })
    }

    /// Gives every definition its part, and finds the shared ones.
    fn place(&mut self, part_bytes: usize) {
        let functions = |e: &&Entry| e.kind == Kind::Function;
        let total: usize = (self.entries.iter())
            .filter(functions)
            .map(|e| e.text.len())
            .sum();
        let count = (total / part_bytes).max(1);
        let mut before = 0;
        for i in 0..self.entries.len() {
            if self.entries[i].kind != Kind::Function {
                continue;
            }
            let part = (before * count / total.max(1)).min(count - 1) as u32;
            before += self.entries[i].text.len();
            self.entries[i].part = part;
            let mut todo = self.entries[i].names.clone();
            while let Some(g) = todo.pop() {
                let global = &mut self.entries[g as usize];
                if global.kind == Kind::Global && global.part == u32::MAX {
                    global.part = part;
                    todo.extend(&global.names);
                }
            }
        }
        // What no function uses (a list for the linker), and an alias, which lies with its function.
        for i in 0..self.entries.len() {
            let e = &self.entries[i];
            if e.part == u32::MAX {
                let of = match e.kind {
                    // Its text names itself too.
                    Kind::Alias => (e.names.iter())
                        .find(|&&n| n as usize != i)
                        .map(|&n| self.entries[n as usize].part),
                    _ => None,
                };
                self.entries[i].part = of.filter(|&p| p != u32::MAX).unwrap_or(0);
            }
        }
        // A large function alone can leave a part empty: the parts are numbered without those.
        let mut used = vec![false; count];
        for e in self.entries.iter().filter(|e| e.kind != Kind::Declared) {
            used[e.part as usize] = true;
        }
        let number: Vec<u32> = (used.iter())
            .scan(0, |n, &u| {
                *n += u32::from(u);
                Some(n.saturating_sub(1))
            })
            .collect();
        self.count = used.iter().filter(|&&u| u).count() as u32;
        for e in &mut self.entries {
            e.part = number[e.part as usize];
        }
        for i in 0..self.entries.len() {
            let part = self.entries[i].part;
            for n in self.entries[i].names.clone() {
                let named = &mut self.entries[n as usize];
                named.shared |= named.part != part;
            }
        }
        // What metadata names goes with it to any part.
        for m in self.metadata.values() {
            for &n in &m.names {
                self.entries[n as usize].shared = true;
            }
        }
        // An alias can't be declared from its line alone: its part's neighbours would need its type.
        if (self.entries.iter()).any(|e| e.kind == Kind::Alias && e.shared) {
            self.count = 1;
        }
    }

    /// `line` with `tag` behind every name of a local definition that several parts name.
    fn tagged<'t>(&self, line: &'t str, tag: &str) -> Cow<'t, str> {
        if tag.is_empty() {
            return line.into();
        }
        let mut out = String::new();
        let mut from = 0;
        let found = scan_names(line, |at, name| {
            let entry = self.index.get(name).map(|&n| &self.entries[n as usize]);
            if entry.is_some_and(|e| e.shared && hidden(e.text).is_some()) {
                let end = at + name.len();
                // Within the quotes, if it has them.
                let end = end - usize::from(name.ends_with('"'));
                out.push_str(&line[from..end]);
                out.push_str(tag);
                from = end;
            }
            Some(())
        });
        debug_assert!(found.is_some(), "read before");
        if from == 0 {
            return line.into();
        }
        out.push_str(&line[from..]);
        out.into()
    }

    /// The text of part `part`. `tag` tells the module from the others of its program (empty: it
    /// is the only one).
    pub(super) fn text(&self, part: usize, tag: &str) -> Result<String, String> {
        let part = part as u32;
        let mut out = String::with_capacity(PART_BYTES + PART_BYTES / 4);
        let mut line = |l: &str| {
            out.push_str(l);
            out.push('\n');
        };
        for l in &self.head {
            line(l);
        }
        // The entries and the metadata the part names, each with what it names itself.
        let mut named = vec![false; self.entries.len()];
        let mut todo: Vec<u32> = Vec::new();
        let mut name = |names: &[u32], todo: &mut Vec<u32>| {
            for &n in names {
                let e = &self.entries[n as usize];
                if !std::mem::replace(&mut named[n as usize], true) && e.kind == Kind::Declared {
                    todo.extend(&e.metadata);
                }
            }
        };
        for l in &self.named {
            scan(l, |_| None, &mut Vec::new(), &mut todo);
        }
        for e in &self.entries {
            if e.kind == Kind::Declared || e.part != part {
                continue;
            }
            todo.extend(&e.metadata);
            name(&e.names, &mut todo);
            match e.shared.then(|| hidden(e.text)).flatten() {
                Some((before, after)) => {
                    let text = format!("{before}hidden {after}");
                    line(&self.tagged(&text, tag));
                }
                None => line(&self.tagged(e.text, tag)),
            }
        }
        let mut metadata = BTreeSet::new();
        while let Some(number) = todo.pop() {
            if let Some(m) = self.metadata.get(&number) {
                if metadata.insert(number) {
                    todo.extend(&m.inner);
                    name(&m.names, &mut todo);
                }
            }
        }
        for (e, _) in (self.entries.iter().zip(&named)).filter(|(_, &n)| n) {
            match e.kind {
                Kind::Declared => line(e.text),
                _ if e.part == part => {}
                _ => {
                    let text = declaration(e).ok_or_else(|| {
                        let first = e.text.lines().next().unwrap_or_default();
                        format!("ICE: no declaration for a part of the module from `{first}`")
                    })?;
                    line(&self.tagged(&text, tag));
                }
            }
        }
        for l in &self.named {
            line(l);
        }
        for number in metadata {
            line(&self.tagged(self.metadata[&number].line, tag));
        }
        Ok(out)
    }
}

/// The name `text` starts with: `@name` or `@"name"`.
fn name_at(text: &str) -> Option<&str> {
    let bytes = text.as_bytes();
    if bytes.first() != Some(&b'@') {
        return None;
    }
    let end = match bytes.get(1)? {
        b'"' => 3 + text[2..].find('"')?,
        _ => 1 + bytes[1..].iter().take_while(|&&b| in_name(b)).count(),
    };
    (end > 1).then(|| &text[..end])
}

/// [`name_at`] of a definition or declaration; `None` for one without a name (`@0`), which another
/// part couldn't name: LLVM numbers those by their order in the module.
fn own_name(text: &str) -> Option<&str> {
    name_at(text).filter(|n| !n[1..].bytes().all(|b| b.is_ascii_digit()))
}

fn in_name(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'$' | b'.' | b'_' | b'-')
}

/// Where the function's name starts in a `define` or `declare` line: the first `@`, as nothing
/// before it (linkage, convention, the result's type and attributes) names an entry or has quotes
/// with one.
fn function_name(line: &str) -> Option<usize> {
    let at = line.find('@')?;
    (!line[..at].contains('"')).then_some(at)
}

/// What the global `@x = <words>` is.
fn global_kind(words: &str) -> Option<Kind> {
    let mut kinds = words.split(' ');
    let first = kinds.clone().next()?;
    let kind = kinds.find(|w| matches!(*w, "global" | "constant" | "alias" | "ifunc"))?;
    match (kind, first) {
        ("ifunc", _) | (_, "available_externally") => None,
        ("alias", _) => Some(Kind::Alias),
        (_, "external" | "extern_weak") => Some(Kind::Declared),
        _ => Some(Kind::Global),
    }
}

/// Puts the entries (`find` gives a name's) and the numbers of the metadata that `text` names into
/// `names` and `metadata`, each once and ascending (added to what is there). `None`: a name `find` doesn't know.
fn scan(
    text: &str,
    find: impl Fn(&str) -> Option<u32>,
    names: &mut Vec<u32>,
    metadata: &mut Vec<u32>,
) -> Option<()> {
    let name = |_, name: &str| {
        names.push(find(name)?);
        Some(())
    };
    scan_both(text, name, |n| metadata.push(n))?;
    for list in [names, metadata] {
        list.sort_unstable();
        list.dedup();
    }
    Some(())
}

/// Calls `name` with every name of an entry in `text` and where it is.
fn scan_names(text: &str, name: impl FnMut(usize, &str) -> Option<()>) -> Option<()> {
    scan_both(text, name, |_| ())
}

/// [`scan_names`], and `number` with every number of metadata.
fn scan_both(
    text: &str,
    mut name: impl FnMut(usize, &str) -> Option<()>,
    mut number: impl FnMut(u32),
) -> Option<()> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            // A string, or a local name in quotes. LLVM writes a quote in one as `\22`.
            b'"' => i += 2 + text[i + 1..].find('"')?,
            b';' => i += text[i..].find('\n').unwrap_or(bytes.len() - i),
            b'@' => {
                let found = name_at(&text[i..])?;
                name(i, found)?;
                i += found.len();
            }
            b'!' => {
                let digits = (bytes[i + 1..].iter())
                    .take_while(|b| b.is_ascii_digit())
                    .count();
                if digits > 0 {
                    number(text[i + 1..i + 1 + digits].parse().ok()?);
                }
                i += 1 + digits;
            }
            _ => i += 1,
        }
    }
    Some(())
}

/// A definition's text before and after its local linkage, in whose place `hidden` goes; `None`
/// for one that other objects can name as it is.
fn hidden(text: &str) -> Option<(&str, &str)> {
    let start = match text.starts_with('@') {
        true => name_at(text)?.len() + " = ".len(),
        false => "define ".len(),
    };
    let rest = &text[start..];
    let rest = (rest.strip_prefix("internal ")).or_else(|| rest.strip_prefix("private "))?;
    Some((&text[..start], rest))
}

/// The line that declares the definition `e` in another part.
fn declaration(e: &Entry) -> Option<String> {
    let line = e.text.lines().next()?;
    let (before, rest) = hidden(line).unwrap_or_else(|| {
        let start = match e.kind {
            Kind::Function => "define ".len(),
            _ => name_at(line).map_or(0, str::len) + " = ".len(),
        };
        line.split_at(start)
    });
    let local = hidden(line).is_some();
    // A linkage of one definition among several (`weak`, `linkonce_odr`, `common`) is the definition's.
    let weak = ["weak", "linkonce", "common", "appending"];
    let rest = match rest.split_once(' ') {
        Some((word, after)) if weak.iter().any(|w| word.starts_with(w)) => after,
        _ => rest,
    };
    let hidden = if local { "hidden " } else { "" };
    match e.kind {
        Kind::Function => {
            let open = function_name(rest)?;
            let open = open + name_at(&rest[open..])?.len();
            let close = open + balanced(&rest[open..])?;
            // Of what follows the parameters, a declaration takes the attributes alone.
            let after: String = (rest[close..].split(' '))
                .filter(|w| w.ends_with("unnamed_addr") || w.starts_with('#'))
                .flat_map(|w| [" ", w])
                .collect();
            Some(format!("declare {hidden}{}{after}", &rest[..close]))
        }
        Kind::Global => {
            // The first of the words: the value may have them too, in a string.
            let word = (rest.split_inclusive(' '))
                .scan(0, |at, w| {
                    *at += w.len();
                    Some((*at, w))
                })
                .find(|(_, w)| matches!(*w, "global " | "constant "));
            let kind = word?.0;
            let ty = kind + type_len(&rest[kind..])?;
            let end = &rest[ty..];
            let end = end.rfind('"').map_or(end, |q| &end[q..]);
            let align = end.rfind(", align ").map_or("", |a| {
                let number = &end[a + ", align ".len()..];
                let digits = number.bytes().take_while(u8::is_ascii_digit).count();
                &end[a..a + ", align ".len() + digits]
            });
            Some(format!("{before}external {hidden}{}{align}", &rest[..ty]))
        }
        Kind::Alias | Kind::Declared => None,
    }
}

/// The length of the bracketed text `text` starts with.
fn balanced(text: &str) -> Option<usize> {
    let (mut depth, mut quoted) = (0usize, false);
    for (i, b) in text.bytes().enumerate() {
        match b {
            b'"' => quoted = !quoted,
            _ if quoted => {}
            b'(' | b'[' | b'{' | b'<' => depth += 1,
            b')' | b']' | b'}' | b'>' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ if depth == 0 => return None,
            _ => {}
        }
    }
    None
}

/// The length of the type `text` starts with.
fn type_len(text: &str) -> Option<usize> {
    let first = match text.as_bytes().first()? {
        b'[' | b'{' | b'<' => balanced(text)?,
        b'%' if text[1..].starts_with('"') => 3 + text[2..].find('"')?,
        _ => text.find([' ', ',']).unwrap_or(text.len()),
    };
    // A pointer into a space of its own: `ptr addrspace(1)`.
    let space = (text[first..].strip_prefix(" addrspace("))
        .and_then(|s| s.find(')'))
        .map_or(0, |e| " addrspace(".len() + e + 1);
    Some(first + space)
}

#[cfg(test)]
mod tests;
