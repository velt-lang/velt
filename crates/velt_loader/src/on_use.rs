//! Prelude modules loaded on use (#2248): the modules `std/prelude/on_use.velt` lists are in
//! scope everywhere, like the rest of the prelude, but a program loads one only once a loaded
//! module, its own or std's, names one of the words the module adds: what it exports and the
//! members its `extend` blocks add (as the std index lists them, [`crate::std_index`]). std code
//! counts too, since it calls the prelude's methods without importing them; loading a module
//! adds modules, so the scan goes on until nothing more is due.
//!
//! A word counts where it is in code, not in a comment or a string's text ([`in_code`], as for
//! the globals): std's comments name the prelude's types and methods everywhere. The scan errs
//! towards loading (a field or a string's method of the same name loads the module too), which
//! costs only time, as an on-use module holds no module state and changes no type relation (the
//! rules on std/prelude/on_use.velt, checked by tests/prelude_on_use.rs). The
//! compiler never names what one adds unless through a hook row, which demands its module, so a
//! program that uses a member names it. A module sema demands during the check is scanned too
//! ([`crate::load_more`]): an on-use module it names cannot be served in place (it extends a
//! type of another module), so the check is refused and starts again with it loaded up front.
//!
//! Neither costs a compile a scan of std: the modules' words are listed in
//! std/prelude/on_use.velt ([`listed_words`]), and the words a std file names are kept in the
//! build cache by its contents ([`crate::std_ast::StdParser::words_named`]), so only the program's
//! modules and a std file edited since are scanned (#4615).

use std::collections::VecDeque;
use std::path::PathBuf;

use velt_sema::SourceModule;
use velt_syntax::ast;

use crate::globals::{in_code, mentions};
use crate::std_ast::{StdParser, NO_FILE};

/// An on-use module not loaded yet: its file and the words that load it.
#[derive(Clone, Debug)]
pub(crate) struct OnUse {
    pub file: PathBuf,
    pub words: Vec<String>,
}

/// A load's on-use modules: the ones not loaded yet, how many of the load's modules were
/// scanned for their words, and whether the rest loads last (the whole prelude,
/// `LoadOptions::whole_prelude`).
#[derive(Default)]
pub(crate) struct State {
    pub pending: Vec<OnUse>,
    pub scanned: usize,
    pub all: bool,
    /// The words of every on-use module, loaded or not, once each: a std file's words found in
    /// code are kept for all of them ([`StdParser::words_named`]), so they serve any later load.
    pub words: Vec<String>,
    /// The words each std file names as std lists them ([`crate::on_use_named`]), for a file
    /// with no cache entry.
    pub named: crate::on_use_named::Named,
}

/// The words of every module of `on_use`, once each, in order.
pub(crate) fn all_words(on_use: &[OnUse]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for w in on_use.iter().flat_map(|o| &o.words) {
        if !out.contains(w) {
            out.push(w.clone());
        }
    }
    out
}

impl crate::Loader<'_, '_> {
    /// Take the on-use modules out of the prelude's `files` (`files[core..]`,
    /// [`crate::std_root::prelude_parts`]); with `all`, the ones no scan finds load last
    /// ([`Self::load_on_use_rest`]).
    pub(crate) fn start_on_use(&mut self, files: &mut Vec<PathBuf>, core: usize, all: bool) {
        let list = (self.opts.std_root.as_ref())
            .map(|std| std.join(velt_common::std_modules::PRELUDE_ON_USE))
            .and_then(|path| vpm::probe::read_to_string(&path).ok());
        let listed = list.as_deref().map(listed_words).unwrap_or_default();
        let (pending, unread) = on_use_modules(&files[core..], &self.std_parser, &listed);
        let words = all_words(&pending);
        let named = (self.opts.std_root.as_ref())
            .map(|std| std.join(crate::on_use_named::NAMED_LIST))
            .and_then(|path| vpm::probe::read_to_string(&path).ok())
            .map(|src| crate::on_use_named::Named::read(&src, &words))
            .unwrap_or_default();
        self.on_use = State {
            words,
            pending,
            scanned: 0,
            all,
            named,
        };
        files.truncate(core);
        files.extend(unread);
    }

    /// Load the on-use modules that a module loaded since the last scan names; whether any was.
    pub(crate) fn load_on_use(&mut self, queue: &mut VecDeque<usize>) -> bool {
        let Some(std) = self.opts.std_root.clone() else {
            return false;
        };
        let from = self.on_use.scanned;
        let overlay = &self.overlay;
        // A std file read from disk (not an editor's unsaved buffer): its words found in code are
        // kept in the build cache.
        let kept = |m: &SourceModule| {
            m.is_std
                && (overlay.is_empty()
                    || !overlay.contains_key(&crate::paths::file_key(&self.sm.get(m.file).path)))
        };
        let state = &mut self.on_use;
        let named = |m: &SourceModule, words: &[&str]| {
            let src = &self.sm.get(m.file).src;
            if !kept(m) {
                return named_words(src, &m.ast, words);
            }
            let path = &self.sm.get(m.file).path;
            let wanted = |found: &[String]| -> Vec<String> {
                (found.iter())
                    .filter(|w| words.contains(&w.as_str()))
                    .cloned()
                    .collect()
            };
            // As std lists them, while the file is the one listed; else kept in the build cache.
            let listed = crate::on_use_named::list_path(&std, path)
                .and_then(|file| state.named.get(&file, src).map(wanted));
            if let Some(listed) = listed {
                return listed;
            }
            let plain_ts = vpm::sources::is_plain_ts(path);
            let all: Vec<&str> = state.words.iter().map(String::as_str).collect();
            let found = self
                .std_parser
                .words_named(src, plain_ts, &all, || named_words(src, &m.ast, &all));
            wanted(&found)
        };
        let due = due(&mut state.pending, &self.modules, from, named);
        self.on_use.scanned = self.modules.len();
        let mut loaded = false;
        // `VELT_DEBUG_ON_USE=1`: which were loaded, so a test sees it.
        let debug = std::env::var_os("VELT_DEBUG_ON_USE").is_some_and(|v| v == "1");
        for d in due {
            if let Some(new) = self.load_prelude(&d.file, &std) {
                if debug {
                    let path = &self.modules[new].path;
                    eprintln!("velt debug-on-use: loaded {path}: `{}` in {}", d.word, d.by);
                }
                queue.push_back(new);
                loaded = true;
            }
        }
        loaded
    }

    /// With the whole prelude ([`State::all`]): the on-use modules no scan found, last, in list
    /// order, and what they import.
    pub(crate) fn load_on_use_rest(&mut self, queue: &mut VecDeque<usize>) {
        let Some(std) = self.opts.std_root.clone().filter(|_| self.on_use.all) else {
            return;
        };
        for o in std::mem::take(&mut self.on_use.pending) {
            if let Some(new) = self.load_prelude(&o.file, &std) {
                queue.push_back(new);
            }
        }
        self.on_use.scanned = self.modules.len();
        self.resolve_all(queue);
    }
}

/// The on-use modules `files` (`std/prelude/on_use.velt`'s, [`crate::std_root::prelude_parts`]),
/// with their words: as `listed` has them for a module whose source hashes as the list says
/// ([`listed_words`]), else read off its parse. A file that cannot be read loads with the rest
/// of the prelude instead, where reading it reports the error (returned in `up_front`).
pub(crate) fn on_use_modules(
    files: &[PathBuf],
    parser: &StdParser,
    listed: &Listed,
) -> (Vec<OnUse>, Vec<PathBuf>) {
    let mut on_use = vec![];
    let mut up_front = vec![];
    for file in files {
        match vpm::probe::read_to_string(file) {
            Ok(src) => {
                let name = file.file_name().map(|n| n.to_string_lossy().into_owned());
                let words = match name.and_then(|n| listed.get(&n)) {
                    Some((hash, words)) if *hash == source_hash(&src) => words.clone(),
                    _ => words_of(&parser.parse(NO_FILE, &src, false, true).0),
                };
                on_use.push(OnUse {
                    words,
                    file: file.clone(),
                });
            }
            Err(_) => up_front.push(file.clone()),
        }
    }
    (on_use, up_front)
}

/// The words of each on-use module as `std/prelude/on_use.velt` lists them, by file name: the
/// source's hash ([`source_hash`]) and the words. Parsing the modules to learn them cost every
/// compile a parse of each (#4615); the list is generated (`VELT_BLESS=1 cargo test -p
/// velt_loader on_use` writes it) and a test fails when it is stale, and a module whose source
/// does not hash as listed is parsed, so an edited std never loads by stale words.
pub(crate) type Listed = std::collections::HashMap<String, (String, Vec<String>)>;

/// The start of a line of the list: `// words <file> <hash> <word>...` (a module's words may
/// go on over several lines).
const LISTED: &str = "// words ";

/// [`Listed`] from the source of `std/prelude/on_use.velt`.
pub(crate) fn listed_words(src: &str) -> Listed {
    let mut out = Listed::new();
    for line in src.lines() {
        let Some(rest) = line.strip_prefix(LISTED) else {
            continue;
        };
        let mut parts = rest.split_whitespace();
        let (Some(file), Some(hash)) = (parts.next(), parts.next()) else {
            continue;
        };
        let entry = out
            .entry(file.to_string())
            .or_insert_with(|| (hash.to_string(), vec![]));
        // Lines of one file disagreeing on its hash: none of them is used.
        if entry.0 != hash {
            entry.0.clear();
        }
        entry.1.extend(parts.map(str::to_string));
    }
    out
}

/// The lines of the list for `modules` (file name, source, words), at most 100 columns each (the
/// test that keeps std's list current writes them).
#[cfg(test)]
pub(crate) fn render_listed(modules: &[(String, String, Vec<String>)]) -> String {
    let mut out = String::new();
    for (file, src, words) in modules {
        let start = format!("{LISTED}{file} {}", source_hash(src));
        let mut line = start.clone();
        for w in words {
            if line.len() + 1 + w.len() > 100 && line.len() > start.len() {
                out.push_str(&line);
                out.push('\n');
                line = start.clone();
            }
            line.push(' ');
            line.push_str(w);
        }
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// The hash a module's source is listed with: the first 16 hex digits of its content hash.
pub(crate) fn source_hash(src: &str) -> String {
    vpm::probe::content_hash(src.as_bytes())[..16].to_string()
}

/// What module `module` adds that loads it: its exports' names and its `extend` members' names,
/// once each, in source order.
pub(crate) fn words_of(module: &ast::Module) -> Vec<String> {
    let index = crate::std_index::index_module("", module, &|s| s.to_string());
    let mut out: Vec<String> = vec![];
    let names = (index.exports.iter().map(|e| &e.name))
        .filter(|n| *n != "*")
        .chain(index.extends.iter().map(|e| &e.member));
    for n in names {
        if !out.contains(n) {
            out.push(n.clone());
        }
    }
    out
}

/// An on-use module due: its file, and the word and the module (canonical path) that named it.
pub(crate) struct Due {
    pub file: PathBuf,
    pub word: String,
    pub by: String,
}

/// The on-use modules of `pending` that a module of `modules[from..]` names (in `pending`'s
/// order), taken out of `pending`. `named(m, words)` is which of `words` module `m` names in code
/// ([`named_words`], or a std file's words kept in the build cache).
pub(crate) fn due(
    pending: &mut Vec<OnUse>,
    modules: &[SourceModule],
    from: usize,
    mut named: impl FnMut(&SourceModule, &[&str]) -> Vec<String>,
) -> Vec<Due> {
    if pending.is_empty() {
        return vec![];
    }
    let mut hit: Vec<Option<(String, String)>> = vec![None; pending.len()];
    let mut left = pending.len();
    for m in modules.get(from..).unwrap_or_default() {
        // The words of the modules no module named yet.
        let words: Vec<&str> = (pending.iter().zip(&hit))
            .filter(|(_, h)| h.is_none())
            .flat_map(|(o, _)| o.words.iter().map(String::as_str))
            .collect();
        for w in named(m, &words) {
            for (i, o) in pending.iter().enumerate() {
                if hit[i].is_none() && o.words.contains(&w) {
                    hit[i] = Some((w.clone(), m.path.clone()));
                    left -= 1;
                }
            }
        }
        if left == 0 {
            break;
        }
    }
    let mut out = vec![];
    let mut hits = hit.into_iter();
    pending.retain(|o| match hits.next().flatten() {
        Some((word, by)) => {
            out.push(Due {
                file: o.file.clone(),
                word,
                by,
            });
            false
        }
        None => true,
    });
    out
}

/// Which of `words` the module of `src` (`module`, its parse) names in code, in the order found.
///
/// The source is read once, identifier by identifier, each looked up among the words; a word of
/// other characters (none in std today) is searched for in the source.
pub(crate) fn named_words(src: &str, module: &ast::Module, words: &[&str]) -> Vec<String> {
    #[cfg(test)]
    SCANNED.with(|n| n.set(n.get() + 1));
    let mut idents: foldhash::HashSet<&str> = Default::default();
    let mut other = vec![];
    for &w in words {
        if !w.is_empty() && w.bytes().all(ident_byte) {
            idents.insert(w);
        } else {
            other.push(w);
        }
    }
    let mut code = None;
    // The words looked at already: a word in a comment is found again at each of its places,
    // and `in_code` searches the whole source.
    let mut seen: Vec<&str> = vec![];
    let mut out = vec![];
    let candidates = identifiers(src)
        .filter(|w| idents.contains(w))
        .chain(other.into_iter().filter(|w| mentions(src, w)));
    for w in candidates {
        if seen.contains(&w) {
            continue;
        }
        seen.push(w);
        if in_code(src, module, w, &mut code) {
            out.push(w.to_string());
        }
    }
    out
}

#[cfg(test)]
thread_local! {
    /// How many sources [`named_words`] scanned on this thread, so a test sees which were served
    /// from the cache.
    pub(crate) static SCANNED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// An identifier character, as the lexer reads them (ASCII letters, digits, `_` and `$`; the
/// bytes of a character past ASCII are none).
fn ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

/// The runs of identifier characters of `src`, in order (the words [`crate::globals`] splits a
/// source into, with no set built).
pub(crate) fn identifiers(src: &str) -> impl Iterator<Item = &str> {
    let bytes = src.as_bytes();
    let mut at = 0;
    std::iter::from_fn(move || {
        while at < bytes.len() && !ident_byte(bytes[at]) {
            at += 1;
        }
        let start = at;
        while at < bytes.len() && ident_byte(bytes[at]) {
            at += 1;
        }
        // Both ends at ASCII bytes or the ends of `src`: character boundaries.
        (start < at).then(|| &src[start..at])
    })
}
