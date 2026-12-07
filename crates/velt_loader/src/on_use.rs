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
}

impl crate::Loader<'_, '_> {
    /// Take the on-use modules out of the prelude's `files` (`files[core..]`,
    /// [`crate::std_root::prelude_parts`]); with `all`, the ones no scan finds load last
    /// ([`Self::load_on_use_rest`]).
    pub(crate) fn start_on_use(&mut self, files: &mut Vec<PathBuf>, core: usize, all: bool) {
        let (pending, unread) = on_use_modules(&files[core..], &self.std_parser);
        self.on_use = State {
            pending,
            scanned: 0,
            all,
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
        let due = due(&mut self.on_use.pending, &self.modules, from, self.sm);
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
/// with their words. A file that cannot be read loads with the rest of the prelude instead, where
/// reading it reports the error (returned in `up_front`).
pub(crate) fn on_use_modules(files: &[PathBuf], parser: &StdParser) -> (Vec<OnUse>, Vec<PathBuf>) {
    let mut on_use = vec![];
    let mut up_front = vec![];
    for file in files {
        match vpm::probe::read_to_string(file) {
            Ok(src) => {
                let (module, _) = parser.parse(NO_FILE, &src, false, true);
                on_use.push(OnUse {
                    words: words_of(&module),
                    file: file.clone(),
                });
            }
            Err(_) => up_front.push(file.clone()),
        }
    }
    (on_use, up_front)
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
/// order), taken out of `pending`.
///
/// Each source is read once, identifier by identifier, each looked up among the pending words:
/// the scan covers every loaded module, std's too, and splitting each into a set of its words
/// cost a quarter of checking hello.
pub(crate) fn due(
    pending: &mut Vec<OnUse>,
    modules: &[SourceModule],
    from: usize,
    sm: &velt_common::SourceMap,
) -> Vec<Due> {
    if pending.is_empty() {
        return vec![];
    }
    let mut hit: Vec<Option<(String, String)>> = vec![None; pending.len()];
    let mut left = pending.len();
    // The pending words of identifier characters, by word: the modules they load. The rest (none
    // in std today) are searched for in each source.
    let mut by_word: foldhash::HashMap<&str, Vec<usize>> = Default::default();
    let mut other: Vec<(&str, usize)> = vec![];
    for (i, o) in pending.iter().enumerate() {
        for w in &o.words {
            if !w.is_empty() && w.bytes().all(ident_byte) {
                by_word.entry(w.as_str()).or_default().push(i);
            } else {
                other.push((w.as_str(), i));
            }
        }
    }
    for m in modules.get(from..).unwrap_or_default() {
        let src = &sm.get(m.file).src;
        let mut code = None;
        // The words of this module looked at already (a word in a comment is found again at
        // each of its places, and `in_code` searches the whole source).
        let mut seen: Vec<String> = vec![];
        let mut found = |w: &str, is: &[usize], code: &mut _| {
            if is.iter().all(|&i| hit[i].is_some()) || seen.iter().any(|s| s == w) {
                return;
            }
            seen.push(w.to_string());
            if in_code(src, &m.ast, w, code) {
                for &i in is {
                    if hit[i].is_none() {
                        hit[i] = Some((w.to_string(), m.path.clone()));
                        left -= 1;
                    }
                }
            }
        };
        for w in identifiers(src) {
            if let Some(is) = by_word.get(w) {
                found(w, is, &mut code);
            }
        }
        for &(w, i) in &other {
            if mentions(src, w) {
                found(w, &[i], &mut code);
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
