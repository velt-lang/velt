//! Source locations for lowering (`velt_vir::lower_with`): spans → 1-based `SrcLoc`s via
//! precomputed line tables, the per-function "current location" that every emitted statement
//! records, and the ` at <path>:<line>:<col>` suffix of compiler-emitted panics.
//!
//! Texts compiled into the program name a standard-library file relative to the std root
//! (`std/encoding/json/scan.velt:12:3`), so they are the same on every machine: code compiled once and
//! shared, such as a cached std object (#1728), must not carry one machine's paths. The other files
//! are named by `LowerOptions::file_names`: those of a package by the package, so that a program
//! doesn't tell where it was built. Debug info keeps a path a debugger finds the file by.
//!
//! Functions defined in the standard library that panic on behalf of their caller (`unwrap`,
//! `assert*`, …) *track the caller*, like Rust's `#[track_caller]`: a small one gets an instance
//! per direct call site (`Work::Tracked`) whose panics report the call site, a larger one takes
//! it as a parameter (`ARG_LOC`; see track_caller.rs).

use std::rc::Rc;

use rustc_hash::FxHashMap;
use velt_common::{FileId, Room, SourceFile, SourceMap, Span};
use velt_sema::property_order::SYMBOL_KEY_PREFIX;

use super::hook_calls::{self as hooks, ty, HookTy};
use super::FnLower;
use crate::vir::{self, Operand, SrcLoc, Ty};
use crate::{FileName, LowerOptions};

/// The caller location of a caller-tracking instance called from glue, which has none: its
/// panics report no location (`FnLower::panic_suffix`).
pub(super) const UNKNOWN_LOC: SrcLoc = SrcLoc {
    file: u32::MAX,
    line: 0,
    col: 0,
};

/// The caller location of a caller-tracking instance that takes it as its last parameter
/// (`FnLower::caller_arg`), one instance for all call sites (track_caller.rs).
pub(super) const ARG_LOC: SrcLoc = SrcLoc {
    file: u32::MAX,
    line: 1,
    col: 0,
};

/// Any place in std's own code, where the build doesn't tell them apart
/// (`LowerOptions::std_places_short`): a fault there is ` at std`.
pub(super) const STD_LOC: SrcLoc = SrcLoc {
    file: u32::MAX,
    line: 2,
    col: 0,
};

/// Line tables of every source file, plus the paths reported in `vir::Program::files`.
pub(super) struct LocMap {
    /// Display path per `FileId` (forward slashes), for debug info.
    pub files: Vec<String>,
    /// Path per `FileId` in texts the program prints: as `files`, but `std/<path>` for a
    /// standard-library file.
    shown: Vec<String>,
    /// Byte offset of the start of each line, per file: made on the first location asked of it (a
    /// program has places in a few of its files, and std's are many).
    line_starts: Vec<std::sync::OnceLock<Vec<u32>>>,
    /// Paths (per `FileId`) that belong to the standard library.
    std_files: Vec<bool>,
    /// `LowerOptions::std_places_short`.
    short_std: bool,
    /// Those edited while the program runs (`LowerOptions::edited_files`), per `FileId`; none: empty.
    pub(super) edited: Rc<[bool]>,
    /// Each file as the source map has it: the path the names above are made of, the text its lines
    /// are of, and the spare blanks in it, which its columns leave out.
    of: Vec<SourceFile>,
}

/// The byte offset of the start of each line of `text`. Eight bytes at a time: a searcher that starts
/// again at every line costs more than the short lines it finds, and one byte at a time is slow in a
/// large generated file (a table, #3457).
fn line_starts_of(text: &str) -> Vec<u32> {
    const LOW: u64 = u64::from_le_bytes([0x7f; 8]);
    const ENDS: u64 = u64::from_le_bytes([b'\n'; 8]);
    let mut out = vec![0];
    let (words, rest) = text.as_bytes().as_chunks::<8>();
    for (i, w) in words.iter().enumerate() {
        // The high bit of each byte that is a line end, and no other bit.
        let x = u64::from_le_bytes(*w) ^ ENDS;
        let mut found = !(((x & LOW) + LOW) | x | LOW);
        while found != 0 {
            out.push((i * 8) as u32 + found.trailing_zeros() / 8 + 1);
            found &= found - 1;
        }
    }
    let at = text.len() - rest.len();
    let last = rest.iter().enumerate().filter(|(_, b)| **b == b'\n');
    out.extend(last.map(|(i, _)| (at + i) as u32 + 1));
    out
}

/// `path` with forward slashes.
fn slashed(path: &std::path::Path) -> String {
    forward(path.to_string_lossy().into_owned())
}

/// `path`, a path's text, with forward slashes.
fn forward(path: String) -> String {
    match path.contains('\\') {
        true => path.replace('\\', "/"),
        false => path,
    }
}

/// The names given to files so far: a symbol has its file's name in it (`Cx::file_tag`), so no two
/// files have one.
#[derive(Default)]
struct Named(FxHashMap<String, std::path::PathBuf>);

impl Named {
    /// What the program calls the file at `path`, whose path's text is `text`.
    fn name(&mut self, path: &std::path::Path, text: String, opts: &LowerOptions) -> FileName {
        let mut name = (opts.file_names.and_then(|of| of(path))).unwrap_or(FileName {
            shown: text,
            debug: None,
        });
        let first = name.shown.clone();
        let mut n = 1;
        while (self.0.get(&name.shown)).is_some_and(|other| other != path) {
            n += 1;
            // `levels~2/src/lib.velt`
            let at = first.find('/').unwrap_or(first.len());
            name.shown = format!("{}~{n}{}", &first[..at], &first[at..]);
        }
        (self.0).insert(name.shown.clone(), path.to_path_buf());
        name
    }
}

/// Where the source map holds the code generated for std's modules (veltc `GENERATED_DIR`).
const GENERATED_STD: &str = "<generated>/std/";

impl LocMap {
    /// Tables for every file of `sm`. `LowerOptions::std_root` marks standard-library files, and
    /// `LowerOptions::file_names` names the others.
    pub(super) fn new(sm: &SourceMap, opts: &LowerOptions) -> LocMap {
        let std_root = opts.std_root;
        let mut named = Named::default();
        let mut files = vec![];
        let mut line_starts = vec![];
        let mut std_files = vec![];
        let mut edited = vec![];
        let mut shown = vec![];
        let mut of = vec![];
        // The loader names a file a conditional import picks (`#name`, std/imports.velt) by its
        // canonical path, which a std root spelled another way (`crates/x/../../std`, a symlink,
        // another drive-letter case) doesn't prefix, and a file it reaches by a plain import by
        // the path it was given, which a canonical root (Windows' `\\?\C:\…`) doesn't prefix:
        // a file the root doesn't prefix as it is is compared canonically too. A std file the
        // root prefixes costs no call.
        let canonical_root = std_root.and_then(|r| std::fs::canonicalize(r).ok());
        // Nearly every file of std has the root's own text before it: no path is taken apart then. As
        // the system spells them: a `\` is part of a name on Unix. (`C:` is no root.)
        let root_text = std_root.and_then(|r| r.to_str());
        let root_text = root_text.filter(|r| !r.ends_with(':'));
        let root_text = root_text.map(|r| format!("{r}{}", std::path::MAIN_SEPARATOR));
        for (_, f) in sm.files() {
            let path = forward(velt_common::shown::shown(&f.path).to_string());
            let below = root_text.as_deref().zip(f.path.to_str());
            let in_std = below
                .and_then(|(r, file)| file.strip_prefix(r))
                .filter(|rel| !rel.starts_with(['/', '\\', '.']))
                // (With forward slashes it is as long.)
                .map(|rel| ["std/", &path[path.len() - rel.len()..]].concat())
                .or_else(|| {
                    let rel = f.path.strip_prefix(std_root?).ok()?;
                    Some(format!("std/{}", slashed(rel)))
                })
                .or_else(|| {
                    let root = canonical_root.as_ref()?;
                    let file = std::fs::canonicalize(&f.path).ok()?;
                    let rel = file.strip_prefix(root).ok()?;
                    Some(format!("std/{}", slashed(rel)))
                });
            let generated_std = path.starts_with(GENERATED_STD);
            line_starts.push(std::sync::OnceLock::new());
            of.push(f.copy());
            // Code a std generator wrote for a std module (`<generated>/std/…`, veltc's
            // generated modules) is std's too: an error it throws is reported at the user's
            // call, as one thrown in std is.
            let in_std_file = in_std.is_some() || generated_std;
            std_files.push(in_std_file);
            let name = match in_std {
                Some(std) => FileName {
                    shown: std,
                    debug: Some(path),
                },
                None => named.name(&f.path, path, opts),
            };
            let debug = name.debug.filter(|_| !opts.debug_as_shown);
            if let Some(is) = opts.edited_files {
                edited.push(!in_std_file && is(&f.path));
            }
            files.push(debug.unwrap_or_else(|| name.shown.clone()));
            shown.push(name.shown);
        }
        LocMap {
            files,
            shown,
            line_starts,
            std_files,
            short_std: opts.std_places_short,
            edited: edited.into(),
            of,
        }
    }

    /// Where each line of file `i` starts.
    fn starts(&self, i: usize) -> Option<&[u32]> {
        let starts = self.line_starts.get(i)?;
        Some(starts.get_or_init(|| line_starts_of(self.of[i].text())))
    }

    /// The tables for `sm`, a reload's files: those of the files it shares with the ones at hand
    /// stay.
    pub(super) fn again(mut self, sm: &SourceMap, opts: &LowerOptions) -> LocMap {
        let files: Vec<&SourceFile> = sm.files().map(|(_, f)| f).collect();
        let same = self.files.len() == files.len()
            && (self.of.iter().zip(&files)).all(|(had, f)| had.path == f.path);
        if !same {
            return LocMap::new(sm, opts);
        }
        for (i, f) in files.into_iter().enumerate() {
            // (The text of one read on its first use may be read by now.)
            if f.is_deferred() || !std::sync::Arc::ptr_eq(&self.of[i].src, &f.src) {
                self.line_starts[i] = std::sync::OnceLock::new();
            }
            self.of[i] = f.copy();
        }
        debug_assert!(
            self.is_of(&LocMap::new(sm, opts)),
            "ICE: the line tables kept are other files'"
        );
        self
    }

    /// Are these the tables `new` has, as far as both know?
    #[cfg(debug_assertions)]
    fn is_of(&self, new: &LocMap) -> bool {
        self.files == new.files
            && self.shown == new.shown
            && self.std_files == new.std_files
            && self.edited == new.edited
            && (self.of.iter().zip(&new.of))
                .all(|(a, b)| format!("{:?}", a.room()) == format!("{:?}", b.room()))
            && (self.line_starts.iter().zip(&new.line_starts))
                .all(|(a, b)| a.get().zip(b.get()).is_none_or(|(a, b)| a == b))
    }

    #[cfg(not(debug_assertions))]
    fn is_of(&self, _: &LocMap) -> bool {
        true
    }

    /// Location of the start of `span`; `None` for unknown files.
    pub(super) fn loc(&self, span: Span) -> Option<SrcLoc> {
        let i = span.file.0 as usize;
        let starts = self.starts(i)?;
        let line = starts.partition_point(|&s| s <= span.lo).max(1);
        let start = starts[line - 1];
        let col = span.lo - start - self.of[i].room().within(start, span.lo) + 1;
        Some(SrcLoc {
            file: span.file.0,
            line: line as u32,
            col,
        })
    }

    /// The lines of `file` as they were written; none where it isn't read.
    pub(super) fn lines(&self, file: velt_common::FileId) -> Vec<String> {
        let of = self.of.get(file.0 as usize).filter(|f| !f.is_deferred());
        of.map_or(vec![], |f| {
            f.written().split('\n').map(String::from).collect()
        })
    }

    /// Whether `span` lies in a standard-library file.
    pub(super) fn is_std(&self, span: Span) -> bool {
        self.std_files
            .get(span.file.0 as usize)
            .copied()
            .unwrap_or(false)
    }

    /// The path of `file` as texts of the program show it.
    pub(super) fn shown_path(&self, file: velt_common::FileId) -> Option<&str> {
        self.shown.get(file.0 as usize).map(String::as_str)
    }

    /// Whether `loc` lies in a standard-library file.
    pub(super) fn is_std_loc(&self, loc: SrcLoc) -> bool {
        self.std_files
            .get(loc.file as usize)
            .copied()
            .unwrap_or(false)
    }

    /// The std module a program imports the std module `module` (`std/fs/fd/open`) from: the
    /// nearest loaded folder module (`std/fs`, from `std/fs/index.velt`) at or above it, or
    /// `module` itself when none is loaded.
    pub(super) fn owner_module<'a>(&self, module: &'a str) -> std::borrow::Cow<'a, str> {
        let owner = self
            .shown
            .iter()
            .zip(&self.std_files)
            .filter(|(_, std)| **std)
            .filter_map(|(path, _)| path.strip_suffix("/index.velt"))
            .filter(|dir| {
                module == *dir
                    || module
                        .strip_prefix(*dir)
                        .is_some_and(|rest| rest.starts_with('/'))
            })
            .max_by_key(|dir| dir.len());
        match owner {
            Some(dir) => std::borrow::Cow::Owned(dir.to_string()),
            None => std::borrow::Cow::Borrowed(module),
        }
    }

    /// `path:line:col`, a std file's path relative to the std root.
    pub(super) fn describe(&self, loc: SrcLoc) -> String {
        let path = self
            .shown
            .get(loc.file as usize)
            .map_or("?", |s| s.as_str());
        format!("{path}:{}:{}", loc.line, loc.col)
    }
}

/// The files as the digests of definitions go by them; without a source map nothing has a place.
pub(super) struct DigestFiles(pub(super) Option<Rc<LocMap>>);

impl velt_sema::Files for DigestFiles {
    fn lines(&self, file: FileId) -> &[u32] {
        // (Std's needn't be found.)
        let own = self.0.as_ref().filter(|m| !m.is_std(Span::new(file, 0, 0)));
        let lines = own.and_then(|m| m.starts(file.0 as usize));
        lines.unwrap_or_default()
    }

    fn room(&self, file: FileId) -> Option<&Room> {
        Some(self.0.as_ref()?.of.get(file.0 as usize)?.room())
    }
}

impl FnLower<'_, '_> {
    /// `Intrinsic::SourceLocation`: `"path:line:col"` of `span` as a string constant (the user's
    /// file as it was given to the compiler).
    pub(super) fn source_location(&mut self, span: Span) -> Operand {
        let place = self.cx.locs.as_ref().and_then(|m| m.loc(span));
        let text = place.and_then(|l| self.cx.described(l));
        let text = text.unwrap_or_else(|| "an unknown location".into());
        // Read from its object, so that the code holds neither the text nor its length.
        let id = self.cx.position_object(&text, place);
        let p = self.rvalue_temp(
            Ty::Ptr,
            vir::Rvalue::Use(Operand::Const(vir::Const::Static(id), Ty::Ptr)),
        );
        match p {
            Operand::Copy(p) => Operand::Copy(super::operand::proj(
                &p,
                vir::Proj::Deref(Ty::Agg(vir::STR_AGG)),
            )),
            _ => super::ice("a temporary that is not a place"),
        }
    }

    /// Make `span` the location of the statements emitted from now on; returns the previous
    /// location for [`FnLower::restore_loc`]. Empty spans (compiler-synthesized nodes,
    /// `Span::DUMMY`) keep the enclosing location.
    pub(super) fn enter_span(&mut self, span: Span) -> Option<SrcLoc> {
        let prev = self.loc;
        if span.hi <= span.lo {
            return prev;
        }
        if let Some(l) = self.cx.locs.as_ref().and_then(|m| m.loc(span)) {
            // A debugger finds the file by it.
            self.cx.path_shown(span.file);
            self.loc = Some(l);
        }
        prev
    }

    /// `span` becomes the user code being lowered (`Cx::user_site`) when it is in a user file;
    /// returns the previous one.
    pub(super) fn enter_site(&mut self, span: Span) -> Span {
        let prev = self.cx.user_site;
        if span.hi > span.lo && self.cx.locs.as_ref().is_some_and(|m| !m.is_std(span)) {
            self.cx.user_site = span;
        }
        prev
    }

    pub(super) fn restore_loc(&mut self, prev: Option<SrcLoc>) {
        self.loc = prev;
    }

    /// The location a panic raised here reports: the tracked caller's call site, else the
    /// current location.
    pub(super) fn panic_loc(&self) -> Option<SrcLoc> {
        let at = self.caller_loc.or(self.loc)?;
        let short = (self.cx.locs.as_ref()).is_some_and(|m| m.short_std && m.is_std_loc(at));
        Some(if short { STD_LOC } else { at })
    }

    /// Whether the code being lowered now is standard-library code (not a caller-tracking
    /// instance, whose location is its user call site).
    pub(super) fn in_std(&self) -> bool {
        match (self.cx.locs.as_ref(), self.caller_loc, self.loc) {
            (Some(m), None, Some(l)) => m.is_std_loc(l),
            _ => false,
        }
    }

    /// ` at <path>:<line>:<col>` for a panic raised here (empty without location info), known
    /// when lowering: not in an instance that takes its caller's location (`panic_at`).
    pub(super) fn panic_suffix(&self) -> String {
        match (self.cx.locs.as_ref(), self.panic_loc()) {
            (Some(_), Some(ARG_LOC)) => {
                super::ice("panic_suffix in an instance that takes its caller's location")
            }
            (Some(_), Some(STD_LOC)) => " at std".into(),
            (Some(_), Some(l)) if l != UNKNOWN_LOC => {
                format!(" at {}", self.cx.described(l).unwrap_or_default())
            }
            _ => String::new(),
        }
    }

    /// This location as text, as a pointer to its `Str`, for a hook's stops: known when lowering,
    /// so not in an instance that takes its caller's location at run time.
    pub(super) fn site_text(&mut self) -> Operand {
        let place = self.panic_place().filter(|&l| l != ARG_LOC);
        let text = match self.panic_loc() {
            Some(STD_LOC) => Some("std".into()),
            _ => place.and_then(|l| self.cx.described(l)),
        };
        let text = text.unwrap_or_else(|| "an unknown location".into());
        let id = self.cx.position_object(&text, place);
        Operand::Const(vir::Const::Static(id), Ty::Ptr)
    }

    /// The place [`Self::panic_suffix`] names.
    fn panic_place(&self) -> Option<SrcLoc> {
        (self.panic_loc()).filter(|&l| l != UNKNOWN_LOC && l != STD_LOC)
    }

    /// Is this the function of std whose panic names a place of the program itself, the report of a
    /// closure two tasks hold (glue/closure_left.rs)?
    pub(super) fn names_place(&self) -> bool {
        self.cx.cur_def.is_some_and(|d| match self.cx.hir.def(d) {
            velt_sema::hir::Def::Fn(f) => {
                f.name == velt_common::std_item!(lang_hooks_transfer_watch, "reportHeld")
            }
            _ => false,
        })
    }

    /// Where a panic raised here is, as a pointer to the `Str` ` at <path>:<line>:<col>`: the
    /// parameter of an instance that takes its caller's location, else a static one (empty
    /// without location info).
    pub(super) fn panic_at(&mut self) -> Operand {
        if let (Some(ARG_LOC), Some(p)) = (self.panic_loc(), self.caller_arg) {
            return Operand::Copy(vir::Place::local(p));
        }
        let suffix = self.panic_suffix();
        let id = self.cx.position_object(&suffix, self.panic_place());
        Operand::Const(vir::Const::Static(id), Ty::Ptr)
    }

    /// The text `msg` with ` at …` for a panic raised here, as a pointer to its `Str`: a
    /// constant, or for an instance that takes its caller's location the two joined (the
    /// process ends right after, so the joined text is never freed).
    pub(super) fn panic_text(&mut self, msg: &str) -> Operand {
        let str_agg = Ty::Agg(vir::STR_AGG);
        if self.panic_loc() != Some(ARG_LOC) {
            let suffix = self.panic_suffix();
            if !suffix.is_empty() {
                let key = format!("{SYMBOL_KEY_PREFIX}Symbol(");
                let text = format!("{}{suffix}", msg.replace(&key, "Symbol("));
                let id = self.cx.position_object(&text, self.panic_place());
                return Operand::Const(vir::Const::Static(id), Ty::Ptr);
            }
            let lit = self.panic_lit(msg);
            return self.operand_addr(lit, str_agg);
        }
        let lit = self.panic_lit(msg);
        let head = self.operand_addr(lit, str_agg);
        let at = self.panic_at();
        // Not `concat`: no scope drops the text (a panic block may be built after the body's
        // scopes closed, as the division-by-zero ones are).
        let joined = self.temp(str_agg);
        let (h, a) = (ty::Str::arg(head), ty::Str::arg(at));
        hooks::str_concat(self, h, a).emit_to(self, vir::Place::local(joined));
        self.addr(vir::Place::local(joined))
    }

    /// A panic with the text `msg` raised here, which says where (`panic_at`).
    pub(super) fn panic_here(&mut self, msg: &str) {
        if self.panic_loc() != Some(ARG_LOC) || !self.panics_in_parts() {
            let text = self.panic_text(msg);
            return self.panic_call(text);
        }
        let lit = self.panic_lit(msg);
        let head = self.operand_addr(lit, Ty::Agg(vir::STR_AGG));
        let at = self.panic_at();
        self.panic_call_at(head, at);
    }

    /// The literal of a panic's message known when compiling: a member key naming a symbol is
    /// U+FFFF and `Symbol(desc)` (`SYMBOL_KEY_PREFIX`), and the message shows `Symbol(desc)`, as
    /// Node's does. Every literal message goes through this (`panic_text`, `panic_msg`, `panic`'s
    /// literal argument); a key known only at run time goes through std's `panicKeyText`
    /// (`panic_with_key`).
    pub(super) fn panic_lit(&mut self, msg: &str) -> Operand {
        self.str_lit(&panic_words(msg))
    }
}

/// What the message `msg` of a panic shows ([`FnLower::panic_lit`]).
pub(super) fn panic_words(msg: &str) -> String {
    msg.replace(&format!("{SYMBOL_KEY_PREFIX}Symbol("), "Symbol(")
}

#[cfg(test)]
mod tests {
    use super::*;
    use velt_common::FileId;

    fn below(std_root: &std::path::Path) -> LowerOptions<'_> {
        LowerOptions {
            std_root: Some(std_root),
            ..Default::default()
        }
    }

    /// Files are called what the build says, std's not, and no two the same: a symbol has the
    /// file's name in it.
    #[test]
    fn files_are_called_what_the_build_says_and_no_two_the_same() {
        let mut sm = SourceMap::new();
        for path in [
            "/a/levels/x.velt",
            "/b/levels/x.velt",
            "/c/x.velt",
            "/std/x.velt",
        ] {
            sm.add(path, "x");
        }
        sm.add("/a/levels/x.velt", "x");
        let names = |path: &std::path::Path| {
            let is_other = !path.starts_with("/c");
            is_other.then(|| FileName {
                shown: "levels/x.velt".into(),
                debug: path.starts_with("/a").then(|| "../levels/x.velt".into()),
            })
        };
        let opts = LowerOptions {
            file_names: Some(&names),
            ..below(std::path::Path::new("/std"))
        };
        let m = LocMap::new(&sm, &opts);
        let shown = [
            "levels/x.velt",
            "levels~2/x.velt",
            "/c/x.velt",
            "std/x.velt",
            "levels/x.velt",
        ];
        assert_eq!(m.shown, shown);
        let debug = [
            "../levels/x.velt",
            "levels~2/x.velt",
            "/c/x.velt",
            "/std/x.velt",
            "../levels/x.velt",
        ];
        assert_eq!(m.files, debug);
        let bare = LowerOptions {
            debug_as_shown: true,
            ..opts
        };
        assert_eq!(LocMap::new(&sm, &bare).files, shown);
        // A reload has them too.
        assert_eq!(m.again(&sm, &opts).shown, shown);
    }

    /// Every text of up to nine of these: line ends beside each other, across the words the search
    /// takes, and bytes one bit from a line end (`\u{8a}` holds 0x8a, a vertical tab is 0x0b).
    #[test]
    fn every_line_end_is_found() {
        let parts = ["\n", "a", "\u{8a}", "\u{b}\r"];
        let mut texts = vec![String::new()];
        for _ in 0..9 {
            let longer = |t: &String| parts.map(|p| format!("{t}{p}"));
            texts = texts.iter().flat_map(longer).collect();
            for t in &texts {
                let want = std::iter::once(0)
                    .chain(t.match_indices('\n').map(|(i, _)| i as u32 + 1))
                    .collect::<Vec<_>>();
                assert_eq!(line_starts_of(t), want, "{t:?}");
            }
        }
    }

    /// A file has one text whichever way its path is written: Windows' says what a kept function
    /// asked about it (`Cx::path_shown`) as the build that kept it did.
    #[test]
    fn a_path_is_shown_with_slashes() {
        let shown = |path: &str| {
            let mut sm = SourceMap::new();
            sm.add(path, "x");
            let m = LocMap::new(&sm, &LowerOptions::default());
            let at = m.loc(Span::new(FileId(0), 0, 0)).unwrap();
            (m.shown_path(FileId(0)).map(String::from), m.describe(at))
        };
        let windows = shown(r"C:\app\src\shapes.velt");
        assert_eq!(windows, shown("C:/app/src/shapes.velt"));
        assert_eq!(windows.1, "C:/app/src/shapes.velt:1:1");
        assert_eq!(shown(r"src\shapes.velt"), shown("src/shapes.velt"));
    }

    #[test]
    fn line_and_column() {
        let mut sm = SourceMap::new();
        sm.add("a.velt", "ab\ncd\n\nxyz");
        let m = LocMap::new(&sm, &LowerOptions::default());
        let at = |lo| m.loc(Span::new(FileId(0), lo, lo)).unwrap();
        assert_eq!((at(0).line, at(0).col), (1, 1));
        assert_eq!((at(1).line, at(1).col), (1, 2));
        assert_eq!((at(3).line, at(3).col), (2, 1));
        assert_eq!((at(6).line, at(6).col), (3, 1));
        assert_eq!((at(9).line, at(9).col), (4, 3));
        for lo in 0..10 {
            let (l, c) = sm.line_col(FileId(0), lo);
            assert_eq!((at(lo).line as usize, at(lo).col as usize), (l, c), "{lo}");
        }
        assert!(m.loc(Span::new(FileId(7), 0, 0)).is_none());
        assert_eq!(m.describe(at(9)), "a.velt:4:3");
    }

    /// A file whose text is read on its first use (a stub's) is read when a location in it is
    /// asked, not when the tables are made; one whose read fails is at line 1.
    #[test]
    fn a_deferred_file_is_read_on_its_first_location() {
        let mut sm = SourceMap::new();
        sm.add("a.velt", "ab\ncd");
        let read = sm.add_deferred("b.velt", Box::new(|| Ok("x\nyz\n".to_string())));
        let never = sm.add_deferred("c.velt", Box::new(|| Ok("z".to_string())));
        let failed = sm.add_deferred("d.velt", Box::new(|| Err("gone".to_string())));
        let m = LocMap::new(&sm, &LowerOptions::default());
        assert!(sm.get(read).is_unread() && sm.get(never).is_unread());
        let at = |file, lo| m.loc(Span::new(file, lo, lo)).map(|l| (l.line, l.col));
        assert_eq!(at(read, 3), Some((2, 2)));
        assert!(!sm.get(read).is_unread());
        assert!(sm.get(never).is_unread());
        assert_eq!(at(failed, 4), Some((1, 5)));
        assert_eq!(sm.read_failures(), vec![(failed, "gone".to_string())]);
        assert_eq!(at(FileId(0), 4), Some((2, 2)));
    }

    /// A program loads hundreds of std's files and has places in a few: only those are read for
    /// their lines.
    #[test]
    fn the_lines_of_a_file_are_found_when_a_place_in_it_is_asked() {
        let mut sm = SourceMap::new();
        for i in 0..100 {
            sm.add(format!("f{i}.velt"), "a\nb\n");
        }
        let m = LocMap::new(&sm, &LowerOptions::default());
        let made = || -> Vec<usize> {
            let made = |i: &usize| m.line_starts[*i].get().is_some();
            (0..100).filter(made).collect()
        };
        assert!(made().is_empty());
        assert_eq!(m.loc(Span::new(FileId(7), 2, 3)).map(|l| l.line), Some(2));
        assert!(m.shown_path(FileId(8)).is_some() && !m.is_std(Span::new(FileId(9), 0, 0)));
        assert_eq!(made(), [7]);
    }

    /// The root's text before a path says the same as the path taken apart.
    #[test]
    fn a_path_below_the_std_root_is_std_however_it_is_written() {
        let root = std::path::Path::new("/opt/velt/std");
        let shown = |path: &str| {
            let mut sm = SourceMap::new();
            sm.add(path, "x");
            let m = LocMap::new(&sm, &below(root));
            m.shown_path(FileId(0)).map(String::from).unwrap()
        };
        assert_eq!(shown("/opt/velt/std/fs/open.velt"), "std/fs/open.velt");
        assert_eq!(shown("/opt/velt/std//fs/open.velt"), "std/fs/open.velt");
        assert_eq!(shown("/opt/velt/std/./fs/open.velt"), "std/fs/open.velt");
        assert_eq!(
            shown("/opt/velt/std2/open.velt"),
            "/opt/velt/std2/open.velt"
        );
        assert_eq!(shown("/opt/velt/std"), "std/");
    }

    /// On Unix a backslash is part of a name: this file lies beside the root, not below it.
    #[cfg(unix)]
    #[test]
    fn a_file_beside_the_std_root_with_a_backslash_in_its_name_is_not_std() {
        let mut sm = SourceMap::new();
        sm.add(r"/opt/velt/std\app.velt", "x");
        sm.add(r"/opt/velt/std/a\b.velt", "x");
        let m = LocMap::new(&sm, &below(std::path::Path::new("/opt/velt/std")));
        let std = |i| m.is_std(Span::new(FileId(i), 0, 0));
        assert_eq!((std(0), std(1)), (false, true));
    }

    #[test]
    fn std_files_are_shown_relative_to_the_std_root() {
        let root = std::path::Path::new("/opt/velt/std");
        let mut sm = SourceMap::new();
        sm.add("/home/me/app.velt", "x");
        sm.add(root.join("encoding/json").join("scan.velt"), "\n y");
        let m = LocMap::new(&sm, &below(root));
        let loc = |file, line, col| SrcLoc { file, line, col };
        assert_eq!(m.describe(loc(0, 1, 1)), "/home/me/app.velt:1:1");
        assert_eq!(m.describe(loc(1, 2, 2)), "std/encoding/json/scan.velt:2:2");
        assert!(m.is_std_loc(loc(1, 2, 2)) && !m.is_std_loc(loc(0, 1, 1)));
        // Debug info keeps the path a debugger opens.
        assert_eq!(m.files[1], "/opt/velt/std/encoding/json/scan.velt");
    }

    /// A canonical std root (Windows' `\\?\C:\…`) and a std file spelled another way (through a
    /// `..`): the file is std's, compared canonically.
    #[test]
    fn a_std_file_spelled_apart_from_a_canonical_root_is_std() {
        let base = std::env::temp_dir().join(format!("velt-srcloc-{}", std::process::id()));
        let std = base.join("std");
        std::fs::create_dir_all(std.join("lang")).unwrap();
        std::fs::create_dir_all(base.join("other")).unwrap();
        std::fs::write(std.join("lang").join("a.velt"), "x").unwrap();
        let root = std::fs::canonicalize(&std).unwrap();
        let spelled = base
            .join("other")
            .join("..")
            .join("std")
            .join("lang")
            .join("a.velt");
        let mut sm = SourceMap::new();
        sm.add(spelled, "x");
        let m = LocMap::new(&sm, &below(&root));
        let _ = std::fs::remove_dir_all(&base);
        let loc = SrcLoc {
            file: 0,
            line: 1,
            col: 1,
        };
        assert!(m.is_std_loc(loc));
        assert_eq!(m.describe(loc), "std/lang/a.velt:1:1");
    }
}
