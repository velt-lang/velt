//! Globals loaded on demand (`std/prelude/global/*.velt`): names that are in scope everywhere
//! without an import, like the prelude's, but whose modules a program loads only when it
//! mentions one of them. Node's web globals (`fetch`, `Response`, `URL`, `AbortController`, …)
//! sit on top of large parts of std (the HTTP client, the URL parser, cancellation), which a
//! program that never names them should not pay for in compile time.
//!
//! A global module consists only of re-exports (`export { fetch, Response } from "velt/net/http";`);
//! the names it re-exports are its triggers. A non-std module whose code names one of them as a
//! whole word (not a comment or a string's text: [`in_code`]) loads the global module, which then
//! becomes part of the prelude (its canonical path starts with `std/prelude/`), unless the module
//! binds that name itself at the top level (an import, as `import { Response } from "./api"`
//! does, or a declaration), which hides the global, except for a name the module also writes as
//! `globalThis.<name>`, which reaches past its own binding.
//! A regular expression literal (`/a+/`, which the parser reads as `new RegExp(…)`) counts as
//! naming `RegExp`. std modules import what they use, so they never trigger one.
//!
//! A **conditional** global names nothing: it holds a `// load when <module> uses: <words>`
//! line and imports what it adds (`import "velt/net/http/fetch/typed";`, `extend` blocks that give
//! `Response` its `bytes()`). It is loaded once the program has loaded std module `<module>`
//! (`std/fetch/response`) and a non-std module mentions one of the words (`bytes`): a method
//! whose result type lives in modules that most users of the class never need. A word written
//! `.name` matches only a read of the property (`res.body`, `res["body"]`, `const { body } =
//! res`; not `{ body: … }`).
//!
//! A global's name loads it only where the name is in code, not in a comment or a string's text
//! ([`in_code`]): a false positive there would cost more than loading time when the global's
//! module holds module state (`sessionStorage`, `navigator`), which keeps a program's tasks and a
//! server's connections on one worker.

mod bigint_type;
mod console_json;
mod in_code;
mod later;
mod perf_now;
mod run_time_accessors;

pub(super) use in_code::in_code;
pub use later::LaterGlobals;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use velt_syntax::ast;
use velt_syntax::visit::{self, Visit};

/// A global module: its file and the names that load it.
pub(super) struct Global {
    pub file: PathBuf,
    pub names: Vec<String>,
    /// A conditional global's `// load when <module> uses: <words>` line: the std module
    /// (canonical path) and the words.
    pub when: Option<(String, Vec<String>)>,
}

#[cfg(test)]
thread_local! {
    /// How many times [`Said::due`] split a module's words (tests).
    pub(super) static SPLITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What the non-std modules scanned so far say to the conditional globals: each module's words
/// are split once per load, not again each time the loader looks for globals due (once per
/// extra root: `velt check` of every std file adds hundreds).
#[derive(Default)]
pub(super) struct Said {
    /// `modules[..scanned]` are scanned.
    scanned: usize,
    /// The files of the conditional globals one of them mentions a word of.
    files: HashSet<PathBuf>,
    /// The marks of the modules already walked for the other globals, by file.
    marks: std::collections::HashMap<velt_common::FileId, std::rc::Rc<Marks>>,
}

impl Said {
    /// The [`Words`] of the module in `file`, whose text is `src`: its text is walked once.
    pub(super) fn words<'s>(&mut self, file: velt_common::FileId, src: &'s str) -> Words<'s> {
        let marks = self.marks.entry(file);
        let marks = marks.or_insert_with(|| std::rc::Rc::new(Marks::of(src)));
        Words {
            src,
            marks: marks.clone(),
        }
    }

    /// The files of the conditional globals of `globals` due: their std module is loaded and a
    /// non-std module of `modules` (which only grows between calls) mentions one of their words.
    /// What a source generator of the program writes is not read here ([`LaterGlobals`]).
    pub fn due(
        &mut self,
        globals: &[Global],
        modules: &[velt_sema::SourceModule],
        sm: &velt_common::SourceMap,
    ) -> HashSet<PathBuf> {
        let loaded = |g: &Global| match &g.when {
            Some((module, _)) => modules.iter().any(|m| m.is_std && m.path == *module),
            None => false,
        };
        // Split the words of the modules added since only when a global could be due.
        if (globals.iter()).any(|g| !self.files.contains(&g.file) && loaded(g)) {
            let new = modules.get(self.scanned..).unwrap_or_default();
            for m in new.iter().filter(|m| !m.is_std) {
                let said = self.words(m.file, sm.get(m.file).text());
                #[cfg(test)]
                SPLITS.with(|n| n.set(n.get() + 1));
                for g in globals {
                    if let Some((_, words)) = &g.when {
                        if says_any(&said, &m.ast, words) {
                            self.files.insert(g.file.clone());
                        }
                    }
                }
            }
            self.scanned = modules.len();
        }
        (globals.iter())
            .filter(|g| self.files.contains(&g.file) && loaded(g))
            .map(|g| g.file.clone())
            .collect()
    }
}

/// Whether module `module` (its source's words `said`) mentions one of a conditional global's
/// `words`.
fn says_any(said: &Words, module: &ast::Module, words: &[String]) -> bool {
    let says =
        |w: &String| mentions_word(said, module, w) || (w == "Proxy" && makes_proxy(said, module));
    words.iter().any(says)
}

impl super::Loader<'_, '_> {
    /// [`global_modules`], read and parsed through std's snapshot when the load has one.
    pub(super) fn global_modules(&mut self, std_root: &Path) -> Vec<Global> {
        global_modules(std_root, |file| {
            let src = self.read(file).ok()?;
            let module = self.parse_std_unplaced(file, &src);
            Some((src, module))
        })
    }
}

/// The global modules under `<std>/prelude/global/`, sorted by file name (empty if none);
/// `source` reads a file and parses it (spans unread).
pub(super) fn global_modules(
    std_root: &Path,
    mut source: impl FnMut(&Path) -> Option<(String, ast::Module)>,
) -> Vec<Global> {
    let Ok(entries) = vpm::probe::read_dir(&std_root.join("prelude").join("global")) else {
        return vec![];
    };
    let mut files: Vec<PathBuf> = entries
        .into_iter()
        .map(|e| e.path())
        .filter(|p| vpm::probe::is_file(p) && p.extension().is_some_and(|e| e == "velt"))
        .collect();
    files.sort();
    files
        .into_iter()
        .filter_map(|file| {
            let (src, module) = source(&file)?;
            let mut names = reexported_names(&module);
            if names.is_empty() {
                let marked = [(THIS_FN_LINE, THIS_FN), (ASYNC_HOST_LINE, ASYNC_HOST)];
                names.extend(
                    marked
                        .iter()
                        .filter(|m| src.contains(m.0))
                        .map(|m| m.1.into()),
                );
            }
            let when = load_when(&src);
            Some(Global { file, names, when })
        })
        .collect()
}

/// The names a global module's `export { … } from "…"` items re-export (under their aliases).
fn reexported_names(module: &ast::Module) -> Vec<String> {
    let mut names = vec![];
    for item in &module.items {
        if let ast::ItemKind::Import(imp) = &item.kind {
            if item.exported {
                for n in &imp.names {
                    names.push(n.alias.as_ref().unwrap_or(&n.name).name.clone());
                }
            }
        }
    }
    names
}

/// A conditional global's condition: the std module and the words of its first
/// `// load when <module> uses: <word> <word> …` line (none: not conditional).
fn load_when(src: &str) -> Option<(String, Vec<String>)> {
    let line = src
        .lines()
        .find_map(|l| l.trim().strip_prefix("// load when "))?;
    let (module, words) = line.split_once(" uses:")?;
    let words: Vec<String> = words.split_whitespace().map(str::to_string).collect();
    (!words.is_empty()).then(|| (module.trim().to_string(), words))
}

/// The names `module` binds at its top level: what it imports and what it declares.
pub(super) fn bound_names(module: &ast::Module) -> HashSet<&str> {
    let mut names = HashSet::new();
    for item in &module.items {
        match &item.kind {
            ast::ItemKind::Import(imp) => {
                if !item.exported || imp.from.is_empty() {
                    names.extend(
                        imp.names
                            .iter()
                            .map(|n| n.alias.as_ref().unwrap_or(&n.name).name.as_str()),
                    );
                }
                names.extend(imp.namespace.iter().map(|n| n.name.as_str()));
            }
            ast::ItemKind::Function(f) => {
                names.insert(f.sig.name.name.as_str());
            }
            ast::ItemKind::ExternFn(f) => {
                names.insert(f.name.name.as_str());
            }
            ast::ItemKind::Struct(t) | ast::ItemKind::Class(t) => {
                names.insert(t.name.name.as_str());
            }
            ast::ItemKind::Interface(i) => {
                names.insert(i.name.name.as_str());
            }
            ast::ItemKind::Enum(e) => {
                names.insert(e.name.name.as_str());
            }
            ast::ItemKind::TypeAlias(a) => {
                names.insert(a.name.name.as_str());
            }
            ast::ItemKind::Var(v) => {
                if let ast::PatternKind::Ident(id) = &v.pattern.kind {
                    names.insert(id.name.as_str());
                }
            }
            ast::ItemKind::Namespace(n) => {
                names.insert(n.name.name.as_str());
            }
            ast::ItemKind::Extend(_) | ast::ItemKind::Augment(_) => {}
        }
    }
    names
}

/// Whether module `module` (its source's `words`) names global `name`: as a whole word of its
/// source that is in its code (`in_code`, asked only then: [`in_code`]), for `RegExp` also by a
/// regular expression literal (`performance` only for more than `performance.now`:
/// [`perf_now`]), and for `Proxy` by a literal nothing put where its type may have
/// none (`null!`, `null as any`), which a view of the nothing holds (velt_vir
/// `lower/any_view.rs`), or by an object literal that is one ([`run_time_accessors`]).
pub(super) fn names_global(
    words: &Words,
    module: &ast::Module,
    name: &str,
    in_code: impl FnOnce() -> bool,
) -> bool {
    (words.has(name) && in_code() && (name != "performance" || perf_now::beyond_now(module)))
        || (name == "RegExp" && words.src.contains('/') && has_regex(module))
        || (name == "Proxy"
            && (words.has("null") || words.has("undefined"))
            && has_nothing_slot(module))
        || (name == "Proxy" && makes_proxy(words, module))
        || (name == THIS_FN && words.has("this") && has_this_fn(module))
        || (name == ASYNC_HOST && words.has("host") && has_async_host(module))
}

/// Whether module `module` (its source's `words`) holds an object literal that sema makes a
/// `Proxy` of ([`run_time_accessors`]): it needs what a mention of `Proxy` loads, the global and
/// the conditional ones.
fn makes_proxy(words: &Words, module: &ast::Module) -> bool {
    (words.has("get") || words.has("set")) && run_time_accessors::has_run_time_accessor(module)
}

/// Whether module `module` (its source's `words`) needs global `name` for code the compiler
/// writes, whatever the module binds itself: `JSON` for a `console.log("%j", x)`, whose `%j`
/// sema writes through std's `jsonText` ([`console_json`]), `BigInt` for the type `bigint`
/// ([`bigint_type`]), and `AggregateError` for a read of `Promise.any`, which rejects with one.
pub(super) fn compiler_needs_global(words: &Words, module: &ast::Module, name: &str) -> bool {
    (name == "JSON"
        && words.has("console")
        && words.src.contains("%j")
        && console_json::has_console_json(module))
        || (name == "BigInt" && words.has("bigint") && bigint_type::names_bigint(module))
        || (name == "AggregateError"
            && words.has("Promise")
            && mentions_word(words, module, ".any"))
}

/// Whether module `module` (its source's `words`), which binds the names `own` itself, needs a
/// global that `names` load. `code`: see [`in_code()`].
pub(super) fn names_any(
    names: &[String],
    (words, module): (&Words, &ast::Module),
    own: &HashSet<&str>,
    code: &mut Option<in_code::Code>,
) -> bool {
    names.iter().any(|n| {
        (names_global(words, module, n, || in_code(words.src, module, n, code))
            && (!own.contains(n.as_str()) || through_global_this(words.src, n)))
            || compiler_needs_global(words, module, n)
    })
}

/// Whether `src` writes `globalThis.<name>` (a type or value that names the global past the
/// module's own binding of `name`, which otherwise hides it).
pub(super) fn through_global_this(src: &str, name: &str) -> bool {
    let path = format!("globalThis.{name}");
    src.match_indices(&path).any(|(at, _)| {
        let before = src[..at].chars().next_back().is_none_or(|c| !ident(c));
        let after = src[at + path.len()..]
            .chars()
            .next()
            .is_none_or(|c| !ident(c));
        before && after
    })
}

/// The trigger of the global an async host function loads (std/prelude/global/host_async.velt:
/// the hooks that await its call's promise). No source can mention it as a word.
const ASYNC_HOST: &str = "<async host function>";

/// The line that marks that global ([`ASYNC_HOST`]).
const ASYNC_HOST_LINE: &str = "// load for: an async host function";

/// Whether `module` declares an async host function (`declare host("m") async function`).
fn has_async_host(module: &ast::Module) -> bool {
    module.items.iter().any(
        |item| matches!(&item.kind, ast::ItemKind::ExternFn(f) if f.host.is_some() && f.is_async),
    )
}

/// The trigger of the global a function expression with a `this` parameter loads
/// (std/prelude/global/this_fn.velt, which re-exports nothing: its value's class and calls are
/// compiler hooks, velt_common `std_hooks.rs`). No source can mention it as a word.
const THIS_FN: &str = "<function with this>";

/// The line that marks that global ([`THIS_FN`]).
const THIS_FN_LINE: &str = "// load for: a function expression with a `this` parameter";

/// Whether `module` holds a function expression (not a generator) whose `this` parameter its
/// body uses (sema's `this_fn_expr`, whose value is a `ThisFn`), or a function declared with a
/// `this` parameter that may be used as a value (not generic, async or a generator: sema's
/// `this_fn_value` makes a `ThisFn` of it).
fn has_this_fn(module: &ast::Module) -> bool {
    struct Find(bool);
    impl<'a> Visit<'a> for Find {
        fn expr(&mut self, e: &'a ast::Expr) {
            if let ast::ExprKind::Function(d) = &e.kind {
                self.0 |= d.sig.this_param.is_some() && !d.sig.is_generator;
            }
        }
        fn function(&mut self, sig: &'a ast::FnSig, _body: &'a ast::Block) {
            self.0 |= sig.this_param.is_some()
                && sig.generics.is_empty()
                && !sig.is_async
                && !sig.is_generator;
        }
    }
    let mut find = Find(false);
    visit::walk_module(module, &mut find);
    find.0
}

/// Whether `module` asserts a literal `null` or `undefined` non-null (`null!`) or casts one to a
/// type written without a nothing (`null as any`, `null as Foo`; not `null as Foo | null`).
fn has_nothing_slot(module: &ast::Module) -> bool {
    fn nothing(e: &ast::Expr) -> bool {
        match &e.kind {
            ast::ExprKind::Paren(inner) => nothing(inner),
            ast::ExprKind::Lit(ast::Lit::Null | ast::Lit::Undefined) => true,
            _ => false,
        }
    }
    fn names_nothing(t: &ast::TypeExpr) -> bool {
        match &t.kind {
            ast::TypeExprKind::Union(parts) => parts.iter().any(names_nothing),
            ast::TypeExprKind::Null | ast::TypeExprKind::Undefined => true,
            _ => false,
        }
    }
    struct Find(bool);
    impl<'a> Visit<'a> for Find {
        fn expr(&mut self, e: &'a ast::Expr) {
            match &e.kind {
                ast::ExprKind::NonNull(inner) => self.0 |= nothing(inner),
                ast::ExprKind::Cast { expr, ty } => self.0 |= nothing(expr) && !names_nothing(ty),
                _ => {}
            }
        }
    }
    let mut find = Find(false);
    visit::walk_module(module, &mut find);
    find.0
}

/// Whether `module` holds a `new RegExp(…)` (what the parser makes of a regex literal).
fn has_regex(module: &ast::Module) -> bool {
    struct Find(bool);
    impl<'a> Visit<'a> for Find {
        fn expr(&mut self, e: &'a ast::Expr) {
            if let ast::ExprKind::New { class, .. } = &e.kind {
                if let ast::TypeExprKind::Named { path, .. } = &class.kind {
                    self.0 |= matches!(path.as_slice(), [id] if id.name == "RegExp");
                }
            }
        }
    }
    let mut find = Find(false);
    visit::walk_module(module, &mut find);
    find.0
}

/// Whether module `module` (its source's `words`) uses a conditional global's word: mentions
/// `name` as a whole identifier, or for `.name` reads property `name` ([`reads_property`]).
pub(super) fn mentions_word(words: &Words, module: &ast::Module, word: &str) -> bool {
    match word.strip_prefix('.') {
        Some(prop) => words.has(prop) && reads_property(module, prop),
        None => words.has(word),
    }
}

/// Whether `module` reads property `prop`: `x.prop`, `x["prop"]`, or a destructuring pattern
/// with the key `prop` (`const { prop } = x`, and in parameters, `for…of` and `catch`). An
/// object literal's `{ prop: … }` is not a read.
fn reads_property(module: &ast::Module, prop: &str) -> bool {
    struct Find<'p> {
        prop: &'p str,
        found: bool,
    }
    impl Find<'_> {
        fn pattern(&mut self, p: &ast::Pattern) {
            match &p.kind {
                ast::PatternKind::Ident(_) | ast::PatternKind::Wildcard => {}
                ast::PatternKind::Object { fields, .. } => {
                    for (key, p) in fields {
                        self.found |= key.name == self.prop;
                        self.pattern(p);
                    }
                }
                ast::PatternKind::Array { elems, .. } => elems.iter().for_each(|p| self.pattern(p)),
                ast::PatternKind::Default { pattern, .. } => self.pattern(pattern),
            }
        }
    }
    impl<'a> Visit<'a> for Find<'_> {
        fn function(&mut self, sig: &'a ast::FnSig, _body: &'a ast::Block) {
            sig.params
                .iter()
                .flat_map(|p| &p.pattern)
                .for_each(|p| self.pattern(p));
        }
        fn stmt(&mut self, s: &'a ast::Stmt) {
            match &s.kind {
                ast::StmtKind::ForOf { pattern, .. } => self.pattern(pattern),
                ast::StmtKind::Try {
                    catch: Some((Some(pattern), _)),
                    ..
                } => self.pattern(pattern),
                _ => {}
            }
        }
        fn var_decl(&mut self, v: &'a ast::VarDecl) {
            self.pattern(&v.pattern);
        }
        fn expr(&mut self, e: &'a ast::Expr) {
            match &e.kind {
                ast::ExprKind::Member { prop, .. } => self.found |= prop.name == self.prop,
                ast::ExprKind::Index { index, .. } => {
                    self.found |= matches!(&index.kind,
                        ast::ExprKind::Lit(ast::Lit::Str(key)) if key == self.prop);
                }
                ast::ExprKind::Arrow { params, .. } => {
                    params
                        .iter()
                        .flat_map(|p| &p.pattern)
                        .for_each(|p| self.pattern(p));
                }
                _ => {}
            }
        }
    }
    let mut find = Find { prop, found: false };
    visit::walk_module(module, &mut find);
    find.found
}

/// An identifier character, as the lexer reads them: an ASCII letter or digit, `_` or `$`.
fn ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '$'
}

/// [`ident`] of a byte of UTF-8 text.
fn ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

/// A module's source, asked whether it [`mentions`] each of the globals' many names. One walk
/// over it marks the hash of each of its identifiers ([`Marks`]): a name whose mark is missing is
/// not there, which is the answer for nearly all; the few others are searched for.
pub(super) struct Words<'s> {
    pub(super) src: &'s str,
    marks: std::rc::Rc<Marks>,
}

/// One bit per hash of the identifiers of a source.
pub(super) struct Marks([u64; Marks::WORDS]);

impl Marks {
    /// 16,384 bits: a file has some hundred different identifiers, so one name in fifty that it
    /// lacks is searched for in vain.
    const WORDS: usize = 256;

    /// The hash of an identifier's bytes, one step (FNV-1a); [`Self::at`] takes its high bits.
    fn step(hash: u32, byte: u8) -> u32 {
        (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
    }
    const START: u32 = 0x811c_9dc5;

    /// The word and the bit of `hash`.
    fn at(hash: u32) -> (usize, u64) {
        let bit = (hash >> 18) as usize;
        (bit / 64, 1 << (bit % 64))
    }

    fn of(src: &str) -> Marks {
        // By bytes: identifier characters are ASCII, and every byte of a longer UTF-8 character
        // is 0x80 or above, so a run of identifier bytes starts and ends on character boundaries.
        let mut marks = Marks([0; Marks::WORDS]);
        let mut hash = Marks::START;
        let mut within = false;
        for &b in src.as_bytes() {
            if ident_byte(b) {
                hash = Marks::step(hash, b);
                within = true;
            } else if within {
                marks.set(hash);
                hash = Marks::START;
                within = false;
            }
        }
        if within {
            marks.set(hash);
        }
        marks
    }

    fn set(&mut self, hash: u32) {
        let (word, bit) = Marks::at(hash);
        self.0[word] |= bit;
    }

    fn may_have(&self, name: &str) -> bool {
        let (word, bit) = Marks::at(name.bytes().fold(Marks::START, Marks::step));
        self.0[word] & bit != 0
    }
}

impl<'s> Words<'s> {
    pub(super) fn of(src: &'s str) -> Words<'s> {
        let marks = std::rc::Rc::new(Marks::of(src));
        Words { src, marks }
    }

    /// [`mentions`], for a name of identifier characters searched for only when its mark is there.
    pub(super) fn has(&self, name: &str) -> bool {
        let word = !name.is_empty() && name.bytes().all(ident_byte);
        (!word || self.marks.may_have(name)) && mentions(self.src, name)
    }
}

/// Whether `src` contains `name` as a whole identifier (not as part of a longer one; identifier
/// characters are ASCII letters, digits, `_` and `$`, as the lexer reads them).
pub(super) fn mentions(src: &str, name: &str) -> bool {
    src.match_indices(name).any(|(at, _)| {
        let before = src[..at].chars().next_back();
        let after = src[at + name.len()..].chars().next();
        !before.is_some_and(ident) && !after.is_some_and(ident)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::std_ast::{parse_source, StdParser, NO_FILE};

    /// [`super::global_modules`] reading the disk (the parser is the old signature's).
    fn global_modules(root: &Path, _: &StdParser) -> Vec<Global> {
        super::global_modules(root, |f| {
            let src = std::fs::read_to_string(f).ok()?;
            let module = parse_source(NO_FILE, &src, false).0;
            Some((src, module))
        })
    }

    /// [`super::reexported_names`] of `src`.
    fn reexported_names(src: &str, _: &StdParser) -> Vec<String> {
        super::reexported_names(&parse_source(NO_FILE, src, false).0)
    }
    use velt_common::SourceMap;

    #[test]
    fn global_this_paths() {
        assert!(through_global_this("let t: globalThis.Text | null", "Text"));
        assert!(!through_global_this(
            "let t: globalThis.TextDecoder",
            "Text"
        ));
        assert!(!through_global_this("let t: myglobalThis.Text", "Text"));
        assert!(!through_global_this("type Text = { a: 1 }", "Text"));
    }

    #[test]
    fn whole_words_only() {
        assert!(mentions("const r = await fetch(url);", "fetch"));
        assert!(mentions("fetch", "fetch"));
        assert!(!mentions(
            "prefetch(url); fetched; $fetch; fetch_all",
            "fetch"
        ));
        assert!(mentions("prefetch(); fetch()", "fetch"));
        // Identifiers are ASCII (as the lexer reads them): any other character ends one.
        assert!(mentions("Responseé", "Response"));
        assert!(!mentions("Response_x", "Response"));
    }

    #[test]
    fn words_find_what_the_search_finds() {
        let sources = [
            "const r = await fetch(url);",
            "fetch",
            "Responseé x$y _a b_ $ $$ a1 1a",
            "Response_x prefetch fetcher // fetch in a comment",
            "s = \"globalThis.x\"; global.y = 1; global[k]",
            "",
            // Characters of two to four bytes inside, before and after identifiers.
            "äb_c 日本x日本 zé 🙂fetch🙂 Response",
        ];
        let names = [
            "fetch",
            "Response",
            "x$y",
            "_a",
            "b_",
            "$",
            "$$",
            "a1",
            "1a",
            "x",
            "globalThis",
            "global.",
            "global[",
            "é",
            "",
            "Response_x",
            "comment",
            "b_c",
            "z",
            "日本",
        ];
        for src in sources {
            let words = Words::of(src);
            for name in names {
                assert_eq!(words.has(name), mentions(src, name), "{name:?} in {src:?}");
            }
        }
    }

    #[test]
    fn a_dot_word_is_a_property_read() {
        let uses = |src: &str, word: &str| {
            let mut sm = SourceMap::new();
            let file = sm.add(Path::new("m.velt"), src.to_string());
            let (module, _) = velt_syntax::parse_file(file, sm.get(file).text());
            mentions_word(&Words::of(src), &module, word)
        };
        assert!(uses("const b = res.body;", ".body"));
        assert!(uses(
            "async function f() { for await (const c of req.body) {} }",
            ".body"
        ));
        assert!(uses("const b = res?.body;", ".body"));
        assert!(uses("const b = res[\"body\"];", ".body"));
        assert!(uses("const { body, status } = res;", ".body"));
        assert!(uses("const { body: b } = res;", ".body"));
        assert!(uses("const [{ body }] = [res];", ".body"));
        assert!(uses("function f({ body }: Response) {}", ".body"));
        assert!(uses("const f = ({ body }: Response) => 1;", ".body"));
        assert!(uses("for (const { body } of rs) {}", ".body"));
        assert!(!uses("fetch(u, { body: s });", ".body"));
        assert!(!uses("const body = s; fetch(u, { body });", ".body"));
        assert!(!uses("res.bodyUsed", ".body"));
        assert!(!uses("const b = res[\"bodyUsed\"];", ".body"));
        assert!(!uses("// res.body\nconst s = \"res.body\";", ".body"));
        assert!(uses("const body = 1;", "body"));
    }

    #[test]
    fn a_nothing_in_a_slot_names_proxy() {
        let names = |src: &str| {
            let mut sm = SourceMap::new();
            let file = sm.add(Path::new("m.velt"), src.to_string());
            let (module, _) = velt_syntax::parse_file(file, sm.get(file).text());
            names_global(&Words::of(src), &module, "Proxy", || true)
        };
        assert!(names("class A {}\nconst a: A = null!;\n"));
        assert!(names("const a: { x: number } = null as any;\n"));
        assert!(names("const a = (undefined) as unknown as number[];\n"));
        assert!(!names("const a = null as string | null;\n"));
        assert!(!names("let a: string | null = null;\nconsole.log(a!);\n"));
    }

    #[test]
    fn a_regex_literal_names_regexp() {
        let names = |src: &str| {
            let mut sm = SourceMap::new();
            let file = sm.add(Path::new("m.velt"), src.to_string());
            let (module, _) = velt_syntax::parse_file(file, sm.get(file).text());
            names_global(&Words::of(src), &module, "RegExp", || true)
        };
        assert!(names(
            "function f(): bool {\n  return /a+/.test(\"caa\");\n}\n"
        ));
        assert!(!names("function f(): number {\n  return 4 / 2 / 1;\n}\n"));
        assert!(!names("// a /comment/\nfunction f() {}\n"));
    }

    #[test]
    fn names_are_the_reexports() {
        let src = "// globals\nexport { fetch, Response as R } from \"velt/net/http\";\n\
                   export { URL } from \"velt/net/url\";\n";
        assert_eq!(
            reexported_names(src, &StdParser::default()),
            ["fetch", "R", "URL"]
        );
    }

    #[test]
    fn a_conditional_global_names_its_module_and_words() {
        let src = "// Bytes.\n// load when std/net/http/fetch/response uses: bytes arrayBuffer\nimport \"velt/net/http/fetch/typed\";\n";
        assert_eq!(
            load_when(src),
            Some((
                "std/net/http/fetch/response".into(),
                vec!["bytes".into(), "arrayBuffer".into()]
            ))
        );
        assert!(reexported_names(src, &StdParser::default()).is_empty());
        assert_eq!(load_when("export { A } from \"velt/a\";\n"), None);
    }

    #[test]
    fn lists_global_modules_sorted() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(global_modules(tmp.path(), &StdParser::default()).is_empty());
        let dir = tmp.path().join("prelude/global");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("b.velt"), "export { B } from \"velt/b\";\n").unwrap();
        std::fs::write(dir.join("a.velt"), "export { A } from \"velt/a\";\n").unwrap();
        let g = global_modules(tmp.path(), &StdParser::default());
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].names, ["A"]);
        assert_eq!(g[1].file, dir.join("b.velt"));
    }

    #[test]
    fn the_global_of_this_functions_loads_on_its_marker_not_a_name() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("prelude/global");
        std::fs::create_dir_all(&dir).unwrap();
        let src = format!("{THIS_FN_LINE}\nimport \"velt/lang/this_fn\";\n");
        std::fs::write(dir.join("this_fn.velt"), src).unwrap();
        let g = global_modules(tmp.path(), &StdParser::default());
        assert_eq!(g[0].names, [THIS_FN]);
        let parse = |src: &str| {
            let mut sm = SourceMap::new();
            let file = sm.add(Path::new("main.velt"), src.to_string());
            velt_syntax::parse_file(file, sm.get(file).text()).0
        };
        let with = "const f = function (this: any) { return this; };\n";
        assert!(names_global(
            &Words::of(with),
            &parse(with),
            THIS_FN,
            || true
        ));
        // The class's name is no trigger: a program cannot name it.
        let named = "const ThisFn = 1;\n";
        assert!(!names_global(
            &Words::of(named),
            &parse(named),
            THIS_FN,
            || true
        ));
    }

    #[test]
    fn the_global_of_async_host_functions_loads_on_its_marker() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("prelude/global");
        std::fs::create_dir_all(&dir).unwrap();
        let src = format!("{ASYNC_HOST_LINE}\nimport \"velt/host/promise\";\n");
        std::fs::write(dir.join("host_async.velt"), src).unwrap();
        assert_eq!(
            global_modules(tmp.path(), &StdParser::default())[0].names,
            [ASYNC_HOST]
        );
        let parse = |src: &str| {
            let mut sm = SourceMap::new();
            let file = sm.add(Path::new("main.velt"), src.to_string());
            velt_syntax::parse_file(file, sm.get(file).text()).0
        };
        let with = "declare host(\"m\") async function f(): Promise<u32>;\n";
        assert!(names_global(
            &Words::of(with),
            &parse(with),
            ASYNC_HOST,
            || true
        ));
        let sync = "declare host(\"m\") function f(): u32;\n";
        assert!(!names_global(
            &Words::of(sync),
            &parse(sync),
            ASYNC_HOST,
            || true
        ));
    }
}
