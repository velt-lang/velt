//! Questions in a form that holds in every program (#5249): what a function asked (record.rs) is
//! about types, definitions and places by number, and the numbers are the program's. A [`Book`]
//! has them spelled out, to be read back in another program and asked again there (again.rs).
//!
//! What a book names and a program hasn't can't be asked there: the function is lowered.

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::{FileId, Span};
use velt_sema::hir::{Def, DefId, Nothing, TyId, TyKind};

use super::book::{self, Book, Maker};
use super::code::{Code as _, Out};
use super::unsay::SCALARS;
use crate::lower::record::{Asked, Said, Say as _};
use crate::lower::{Cx, FuncId};
use crate::vir::{DebugTyId, StaticId, Ty};

/// The tags of rows: types first, then what else a question is about.
pub(super) mod tag {
    pub const LEAF: u32 = 0;
    pub const ADT: u32 = 1;
    pub const DYN: u32 = 2;
    pub const ARRAY: u32 = 3;
    pub const MAP: u32 = 4;
    pub const TUPLE: u32 = 5;
    pub const RESULT: u32 = 6;
    pub const PROMISE: u32 = 7;
    pub const SHARED: u32 = 8;
    pub const CLOSURE: u32 = 9;
    pub const FN: u32 = 10;
    pub const OPTION: u32 = 11;
    pub const PTR: u32 = 12;
    pub const PARAM: u32 = 13;
    /// An object type or a union without a name: its members.
    pub const OBJECT: u32 = 14;
    pub const UNION: u32 = 15;
    pub const NUM: u32 = 20;
    pub const TY: u32 = 21;
    pub const DEF: u32 = 22;
    /// The definition of a type.
    pub const DEF_OF: u32 = 34;
    pub const TEXT: u32 = 23;
    pub const AT: u32 = 24;
    pub const LIST: u32 = 25;
    pub const IMP: u32 = 26;
    /// A function, by what it is built for (works.rs).
    pub const FUNC: u32 = 27;
    pub const FILE: u32 = 28;
    /// A layout: its name, size and alignment, and its fields (0 and a scalar, or 1 and another
    /// layout, and where it is).
    pub const AGG: u32 = 29;
    /// Read-only data: its alignment, whether equal data may be one, its length and bytes, and
    /// what it points to (where, a row).
    pub const DATA: u32 = 30;
    /// A static there is one of, by its kind and key (`Cx::static_keys`).
    pub const STATIC: u32 = 31;
    /// An extern: its symbol, whether it returns (1), is variadic (2) and has a C declaration (4),
    /// that, its result and parameters.
    pub const EXTERN: u32 = 32;
    /// The debug type of a type.
    pub const DEBUG: u32 = 33;
}

/// Where rows go: a book, or a print of them.
pub(in crate::lower) trait Sink {
    /// A text or a row that went there, or a number.
    type Word: Copy + Ord + From<u32>;
    fn text(&mut self, t: &str) -> Self::Word;
    fn row(&mut self, r: Vec<Self::Word>) -> Self::Word;
    fn seen(&mut self) -> &mut Seen<Self::Word>;
}

/// What went to a [`Sink`] already.
pub(in crate::lower) struct Seen<W> {
    tys: FxHashMap<TyId, Option<W>>,
    defs: FxHashMap<DefId, Option<W>>,
    /// The definitions' names that two have (`Cx::texts_twice`).
    twice: Option<FxHashSet<String>>,
    /// What the functions of the pass are built for.
    pub(super) works: Option<FxHashMap<FuncId, Said>>,
    /// The statics there is one of, and the types of debug types.
    pub(super) statics: Option<FxHashMap<StaticId, (&'static str, Said)>>,
    pub(super) debug: Option<FxHashMap<DebugTyId, TyId>>,
}

impl<W> Default for Seen<W> {
    fn default() -> Self {
        Seen {
            tys: FxHashMap::default(),
            defs: FxHashMap::default(),
            twice: None,
            works: None,
            statics: None,
            debug: None,
        }
    }
}

/// What writes a book.
#[derive(Default)]
pub(in crate::lower) struct Writer {
    book: Maker,
    seen: Seen<u32>,
}

impl Writer {
    pub(in crate::lower) fn new(options: String) -> Writer {
        Writer {
            book: Maker::new(options),
            ..Writer::default()
        }
    }

    pub(in crate::lower) fn done(self) -> Book {
        self.book.done()
    }
}

impl Sink for Writer {
    type Word = u32;

    fn text(&mut self, t: &str) -> u32 {
        self.book.text(t)
    }

    fn row(&mut self, r: Vec<u32>) -> u32 {
        self.book.row(r)
    }

    fn seen(&mut self) -> &mut Seen<u32> {
        &mut self.seen
    }
}

pub(super) fn scalar(t: Ty) -> Option<u32> {
    Some(SCALARS.iter().position(|s| *s == t)? as u32)
}

pub(super) fn nothing(n: Nothing) -> u32 {
    n as u32
}

pub(super) const NOTHINGS: [Nothing; 3] = [Nothing::Null, Nothing::Undefined, Nothing::Both];

impl Cx<'_> {
    /// Adds what the functions of the pass asked to `w`.
    pub(in crate::lower) fn write_book(
        &mut self,
        asked: &FxHashMap<FuncId, Asked>,
        last: bool,
        w: &mut Writer,
    ) {
        // The numbers of functions are the pass's.
        (w.seen.works, w.seen.statics, w.seen.debug) = (None, None, None);
        self.prints.new_pass();
        let mut all: Vec<_> = asked.iter().filter(|(_, a)| a.own.is_none()).collect();
        all.sort_by_key(|(f, _)| f.0);
        for (f, a) in all {
            if self.funcs[f.0 as usize].is_some() {
                self.write_fn(*f, a, last, w);
            }
        }
    }

    /// Adds function `f`, unless something it asked or told is the program's.
    fn write_fn(&mut self, fid: FuncId, a: &Asked, last: bool, w: &mut Writer) -> Option<()> {
        let symbol = self.funcs[fid.0 as usize].as_ref()?.symbol.clone();
        let works = w.seen.works.get_or_insert_with(|| self.works());
        let said = works.get(&fid)?.clone();
        let print = self.print_said(&said)?;
        let work = self.write_said(&said, w)?;
        let mut asked = Vec::with_capacity(a.questions.len());
        let mut told = Vec::with_capacity(a.told.len());
        for (what, of, is) in &a.questions {
            let of = self.write_said(of, w)?;
            let is = self.print_said(is)?;
            let what = w.text(what);
            asked.push(w.book.asked(book::Asked { what, of, is }));
        }
        for (what, of) in &a.told {
            let of = self.write_said(of, w)?;
            let what = w.text(what);
            told.push(w.book.told(what, of));
        }
        asked.sort_unstable();
        told.sort_unstable();
        let symbol = w.text(&symbol);
        let mut code = vec![];
        if last {
            let f = self.funcs[fid.0 as usize].take()?;
            let mut o = Out {
                cx: self,
                w,
                bytes: vec![],
            };
            let put = f.put(&mut o);
            code = o.bytes;
            self.funcs[fid.0 as usize] = Some(f);
            put?;
        }
        w.book
            .function((work, print), (symbol, last), &asked, &told, &code);
        Some(())
    }

    /// What each function of the pass is built for.
    fn works(&self) -> FxHashMap<FuncId, Said> {
        (self.work_map.iter()).map(|(w, f)| (*f, w.say())).collect()
    }

    /// Writes what is said to `w`; `None` when it is of the program itself, or has no form that
    /// holds in others.
    pub(in crate::lower) fn write_said<S: Sink>(&mut self, s: &Said, w: &mut S) -> Option<S::Word> {
        let n = S::Word::from;
        let row = match s {
            Said::Num(x) => vec![n(tag::NUM), n(*x as u32), n((*x >> 32) as u32)],
            Said::Ty(t) => vec![n(tag::TY), self.write_ty(*t, w)?],
            // An object type or a union without a name is what it is made of: several can have
            // one text.
            Said::Def(d) if self.unnamed(*d) => {
                let t = self.intern(TyKind::Adt(*d, vec![]));
                vec![n(tag::DEF_OF), self.write_ty(t, w)?]
            }
            Said::Def(d) => vec![n(tag::DEF), self.write_def(*d, w)?],
            Said::Text(t) => vec![n(tag::TEXT), w.text(t)],
            Said::At(at) => {
                let locs = self.locs.as_ref()?;
                vec![
                    n(tag::AT),
                    w.text(locs.shown_path(at.file)?),
                    n(at.lo),
                    n(at.hi),
                ]
            }
            Said::List(l) => {
                let mut row = vec![n(tag::LIST)];
                for s in l {
                    row.push(self.write_said(s, w)?);
                }
                row
            }
            Said::Imp(i) => {
                let i = self.hir.imp(*i);
                let mut row = vec![
                    n(tag::IMP),
                    self.write_def(i.iface, w)?,
                    self.write_ty(i.ty, w)?,
                ];
                for a in &i.iface_args {
                    row.push(self.write_ty(*a, w)?);
                }
                row
            }
            Said::Func(f) => {
                let works = w.seen().works.get_or_insert_with(|| self.works());
                let work = works.get(f)?.clone();
                vec![n(tag::FUNC), self.write_said(&work, w)?]
            }
            Said::File(f) => {
                let start = Span {
                    file: FileId(*f),
                    ..Span::DUMMY
                };
                let locs = self.locs.as_ref()?;
                vec![n(tag::FILE), w.text(locs.shown_path(start.file)?)]
            }
            Said::Agg(a) => {
                let l = self.aggs[a.0 as usize].clone();
                let mut row = vec![n(tag::AGG), w.text(&l.name), n(l.size), n(l.align)];
                for (t, at) in l.fields {
                    row.extend(match t {
                        Ty::Agg(i) => [n(1), self.write_said(&Said::Agg(i), w)?, n(at)],
                        t => [n(0), n(scalar(t)?), n(at)],
                    });
                }
                row
            }
            Said::Static(id) => self.static_row(*id, w)?,
            Said::Extern(id) => self.extern_row(*id, w)?,
            Said::Debug(id) => self.debug_row(*id, w)?,
            Said::Content(..) | Said::Unsaid => return None,
        };
        Some(w.row(row))
    }

    /// Is `d` an object type or a union that types spell by its members ([`Self::write_ty`])?
    fn unnamed(&self, d: DefId) -> bool {
        match self.hir.def(d) {
            // A literal with methods or accessors is not told by its fields.
            Def::Adt(a) => {
                a.kind == velt_sema::hir::AdtKind::Anon
                    && a.generics == 0
                    && !a.name.ends_with(" literal")
            }
            Def::Enum(e) => e.is_union && e.generics == 0,
            _ => false,
        }
    }

    /// `d` by its kind and name.
    pub(super) fn write_def<S: Sink>(&self, d: DefId, w: &mut S) -> Option<S::Word> {
        if let Some(&known) = w.seen().defs.get(&d) {
            return known;
        }
        let name = self.def_text(d)?;
        let twice = w.seen().twice.get_or_insert_with(|| self.texts_twice());
        let word = match twice.contains(&name) {
            true => {
                let at = self.def_text_at(d, &name);
                at.filter(|t| !twice.contains(t)).map(|t| w.text(&t))
            }
            false => Some(w.text(&name)),
        };
        w.seen().defs.insert(d, word);
        word
    }

    /// The names two definitions have, and of those the names with their places that two have:
    /// neither is told from the other then.
    fn texts_twice(&self) -> FxHashSet<String> {
        let mut names: FxHashMap<String, Vec<DefId>> = FxHashMap::default();
        for d in (0..self.hir.all_defs().len() as u32).map(DefId) {
            if let Some(n) = self.def_text(d) {
                names.entry(n).or_default().push(d);
            }
        }
        let (mut out, mut places) = (FxHashSet::default(), FxHashSet::default());
        for (n, ds) in names.into_iter().filter(|(_, ds)| ds.len() > 1) {
            let at = ds.iter().filter_map(|d| self.def_text_at(*d, &n));
            out.extend(at.filter(|t| !places.insert(t.clone())));
            out.insert(n);
        }
        out
    }

    /// `d`, one of several named `name`, by where it is too.
    pub(super) fn def_text_at(&self, d: DefId, name: &str) -> Option<String> {
        let at = match self.hir.def(d) {
            Def::Fn(f) => f.span,
            Def::ExternFn(f) => f.span,
            Def::Adt(a) => a.span,
            Def::Enum(e) => e.span,
            Def::Interface(i) => i.span,
            Def::Global(g) => g.span,
            Def::Absent => return None,
        };
        let file = self.locs.as_ref()?.shown_path(at.file)?;
        Some(format!("{name}\n{file} {} {}", at.lo, at.hi))
    }

    pub(super) fn def_text(&self, d: DefId) -> Option<String> {
        let (kind, name) = match self.hir.def(d) {
            Def::Fn(f) => ("f", &f.name),
            Def::ExternFn(f) => ("x", &f.name),
            Def::Adt(a) => ("a", &a.name),
            Def::Enum(e) => ("e", &e.name),
            Def::Interface(i) => ("i", &i.name),
            Def::Global(g) => ("g", &g.name),
            Def::Absent => return None,
        };
        Some(format!("{kind} {name}"))
    }

    pub(super) fn write_ty<S: Sink>(&mut self, t: TyId, w: &mut S) -> Option<S::Word> {
        let t = self.canon(t);
        if let Some(&r) = w.seen().tys.get(&t) {
            return r;
        }
        // One that reaches itself without a name on the way is not written.
        w.seen().tys.insert(t, None);
        let row = self.ty_row(t, w).map(|r| w.row(r));
        w.seen().tys.insert(t, row);
        row
    }

    fn ty_row<S: Sink>(&mut self, t: TyId, w: &mut S) -> Option<Vec<S::Word>> {
        if self.is_ph(t) {
            return None;
        }
        let n = S::Word::from;
        // The parts after the tag, in their order.
        let (tag, first, parts) = match self.kind(t) {
            TyKind::Adt(d, args) => match self.hir.def(d) {
                Def::Adt(a) if args.is_empty() && self.unnamed(d) => {
                    let mut row = vec![n(tag::OBJECT)];
                    for f in &a.fields {
                        let flags = u32::from(f.optional) | u32::from(f.presence) << 1;
                        row.extend([w.text(&f.name), self.write_ty(f.ty, w)?, n(flags)]);
                    }
                    return Some(row);
                }
                Def::Enum(e) if args.is_empty() && self.unnamed(d) => {
                    let mut row = vec![n(tag::UNION)];
                    for v in &e.variants {
                        let [p] = v.payload.as_slice() else {
                            return None;
                        };
                        row.push(self.write_ty(*p, w)?);
                    }
                    // Their order is the program's.
                    row[1..].sort_unstable();
                    return Some(row);
                }
                _ => (tag::ADT, vec![self.write_def(d, w)?], args),
            },
            TyKind::Dyn(d, args) => (tag::DYN, vec![self.write_def(d, w)?], args),
            TyKind::Array(e) => (tag::ARRAY, vec![], vec![e]),
            TyKind::Map(a, b) => (tag::MAP, vec![], vec![a, b]),
            TyKind::Result(a, b) => (tag::RESULT, vec![], vec![a, b]),
            TyKind::Promise(a, b) => (tag::PROMISE, vec![], vec![a, b]),
            TyKind::Shared(e) => (tag::SHARED, vec![], vec![e]),
            TyKind::Ptr(e) => (tag::PTR, vec![], vec![e]),
            TyKind::Closure(d) => (tag::CLOSURE, vec![self.write_def(d, w)?], vec![]),
            TyKind::Option(e, x) => (tag::OPTION, vec![n(nothing(x))], vec![e]),
            TyKind::Param(x) => (tag::PARAM, vec![n(x)], vec![]),
            TyKind::FnPtr {
                mut params,
                ret,
                throws,
                rest,
            } => {
                params.extend([ret, throws]);
                (tag::FN, vec![n(u32::from(rest))], params)
            }
            TyKind::Tuple(es) => (tag::TUPLE, vec![], es),
            // Sema's number of a type alias is the program's.
            TyKind::Op(..) => return None,
            k => (tag::LEAF, vec![w.text(&format!("{k:?}"))], vec![]),
        };
        let mut row = vec![n(tag)];
        row.extend(first);
        for t in parts {
            row.push(self.write_ty(t, w)?);
        }
        Some(row)
    }
}
