//! What a definition, a type and a place are called when functions ask (record.rs): the same in
//! every build that has them, wherever its files are on disk (`velt_sema::ModuleNames`).
//!
//! Another program, or the same one after an edit, may have something else of a name. A function
//! that depends on what it is asks for that too, and gets another answer (`Said::Content`), so a
//! name need only be one thing's in its own program. Where the files are is a question too, for
//! what shows it (`Cx::path_shown`).

use std::rc::Rc;

use rustc_hash::FxHashMap;
use velt_common::{FileId, Span};
use velt_sema::hir::{Def, DefId, TyId};
use velt_sema::{ModuleNames, Own};

use super::record::{asked, Said, Say};
use super::srcloc::LocMap;
use crate::vir::SrcLoc;

/// The names of the program's modules, and the digests of the definitions functions asked about.
pub(super) struct Names<'h> {
    modules: Rc<ModuleNames>,
    known: std::cell::RefCell<FxHashMap<DefId, Option<Own>>>,
    digests: std::cell::RefCell<velt_sema::Digests<'h>>,
}

/// Where `span` starts, `http-server/bytes:12:11`: a line of the module, which says it wherever its
/// folder is. `None` when another file has the module's name.
fn place(locs: &LocMap, modules: &ModuleNames, span: Span) -> Option<String> {
    let at = locs.loc(span)?;
    if locs.is_std(span) {
        return Some(locs.describe(at));
    }
    let module = modules.name(span.file)?;
    Some(format!("{module}:{}:{}", at.line, at.col))
}

impl<'h> super::Cx<'h> {
    fn names(&self) -> &Names<'h> {
        self.names.get_or_init(|| {
            let (hir, locs) = (self.hir, self.locs.clone());
            let std = |f| (locs.as_deref()).is_some_and(|l| l.is_std(Span::new(f, 0, 0)));
            let modules = super::record::table(|o| ModuleNames::of(hir.program(o), std));
            let modules = Rc::new(modules);
            let files = super::srcloc::DigestFiles(locs);
            Names {
                digests: hir.digests(modules.clone(), files).into(),
                known: Default::default(),
                modules,
            }
        })
    }

    /// What sema says of `d`, as another program says it (`velt_sema::Digests`), and where it is.
    pub(super) fn digest(&self, d: DefId) -> Option<Own> {
        let names = self.names();
        let mut known = names.known.borrow_mut();
        *(known.entry(d)).or_insert_with(|| names.digests.borrow_mut().of(d))
    }

    /// Where `d`'s definition is: code all of whose lines in that file are within it holds wherever
    /// the definition moves to (`Own::place`). `None` without a source map, and for a definition
    /// that is in no file.
    #[allow(dead_code)] // For the reader of kept code (#5249).
    pub(super) fn extent(&self, d: DefId) -> Option<crate::vir::Extent> {
        let near = self.names().digests.borrow_mut().place(d)?;
        let locs = self.locs.as_deref()?;
        let last = near.last.saturating_sub(1).max(near.start.lo);
        Some(crate::vir::Extent {
            start: locs.loc(near.start)?,
            last: locs.loc(Span::new(near.start.file, last, last))?.line,
        })
    }

    /// Where `span` starts, and whether that is one place of the program.
    pub(super) fn place(&self, span: Span) -> (String, bool) {
        let at = (self.locs.as_deref()).and_then(|l| place(l, &self.names().modules, span));
        let known = at.is_some();
        (at.unwrap_or_else(|| "?".into()), known)
    }

    /// The path of `file` as its debug information has it: where the file is, as the build was told.
    /// Asked, as the same module is elsewhere in a copy of the program; std's is the same in every
    /// program.
    pub(super) fn path_loaded(&self, file: FileId) -> Option<&str> {
        let locs = self.locs.as_deref()?;
        let path = locs.loaded_path(file)?;
        let start = Span::new(file, 0, 0);
        if super::record::on() && !locs.is_std(start) {
            asked("path_loaded", || Said::At(start), || path.say());
        }
        Some(path)
    }

    /// The path of `file` as the program's texts and a symbol have it (`LowerOptions::shown`).
    /// Asked, as the same module may have another place in another program.
    pub(super) fn path_shown(&self, file: FileId) -> Option<&str> {
        let locs = self.locs.as_deref()?;
        let path = locs.shown_path(file)?;
        let start = Span::new(file, 0, 0);
        if super::record::on() && !locs.is_std(start) {
            asked("path_shown", || Said::At(start), || path.say());
        }
        Some(path)
    }

    /// `path:line:col` of `at`, for a text of the program.
    pub(super) fn described(&self, at: SrcLoc) -> Option<String> {
        self.path_shown(FileId(at.file));
        self.locs.as_deref().map(|l| l.describe(at))
    }

    /// [`Self::described`] of the start of `span`.
    pub(super) fn described_at(&self, span: Span) -> Option<String> {
        self.described(self.locs.as_deref()?.loc(span)?)
    }

    /// `d` by name, also what symbols don't name.
    pub(super) fn spelled_def(&self, d: DefId) -> String {
        match self.hir.def(d) {
            Def::Global(g) => g.name.clone(),
            // Several modules may declare one.
            Def::ExternFn(f) => {
                let file = f.span.file;
                let std = self.locs.as_deref().filter(|l| l.is_std(f.span));
                let module = std.and_then(|l| l.shown_path(file));
                let module = module.or_else(|| self.names().modules.name(file));
                format!("extern {} {}", f.name, module.unwrap_or("?"))
            }
            _ => self.def_name(d),
        }
    }

    /// Is `d` a function of the program's own, not std's?
    pub(super) fn is_written(&self, d: DefId) -> bool {
        let std = |span| self.locs.as_deref().is_some_and(|l| l.is_std(span));
        matches!(self.hir.def(d), Def::Fn(f) if !std(f.span))
    }

    /// Is `d` told from every other definition of the program by its name?
    pub(super) fn named(&self, d: DefId) -> bool {
        self.names().modules.tells(self.hir.def(d))
    }

    /// Does the spelling of `t` name one type of the program?
    pub(super) fn known_everywhere(&self, t: TyId, depth: u32) -> bool {
        use velt_sema::hir::{AdtKind, TyKind};
        // A type that deep is one of the program.
        if depth > 32 {
            return false;
        }
        // A placeholder is its shape, which its name spells.
        if self.is_ph(t) {
            return true;
        }
        let all = |ts: &[TyId]| ts.iter().all(|t| self.known_everywhere(*t, depth + 1));
        match self.raw_kind(t) {
            TyKind::Adt(d, args) => {
                let same = match self.hir.def(*d) {
                    // One with code (a literal with methods or accessors) isn't told by its
                    // fields.
                    Def::Adt(a) if a.name.ends_with(" literal") => self.named(*d),
                    Def::Adt(a) if a.kind == AdtKind::Anon => {
                        all(&a.fields.iter().map(|f| f.ty).collect::<Vec<_>>())
                    }
                    _ => self.named(*d),
                };
                same && all(args)
            }
            TyKind::Dyn(d, args) => self.named(*d) && all(args),
            TyKind::Closure(d) => self.named(*d),
            TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) | TyKind::Ptr(e) => {
                all(&[*e])
            }
            TyKind::Map(a, b) | TyKind::Result(a, b) | TyKind::Promise(a, b) => all(&[*a, *b]),
            TyKind::Tuple(es) => all(es),
            TyKind::FnPtr {
                params,
                ret,
                throws,
                ..
            } => all(params) && all(&[*ret, *throws]),
            TyKind::Op(_, args) => all(args),
            _ => true,
        }
    }
}

#[cfg(test)]
#[path = "names_tests.rs"]
mod tests;
