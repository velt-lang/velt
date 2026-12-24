//! A book (book.rs) read back in another program: its rows as this program's types, definitions,
//! functions and statics.

use std::rc::Rc;

use rustc_hash::FxHashMap;
use velt_common::{FileId, Span};
use velt_sema::hir::{DefId, TyId, TyKind};

use super::book::Book;
use super::rows::{nothing, tag, NOTHINGS};
use super::unsay::{Unsay as _, SCALARS};
use crate::lower::record::Said;
use crate::lower::Cx;
use crate::vir::{AggLayout, Ty};

/// What a book names, in this program.
pub(in crate::lower) struct Reader {
    pub(super) book: Rc<Book>,
    defs: FxHashMap<String, Option<DefId>>,
    leaves: FxHashMap<String, TyId>,
    files: FxHashMap<String, FileId>,
    imps: FxHashMap<(DefId, TyId, Vec<TyId>), u32>,
    rows: Vec<Option<Option<Read>>>,
}

#[derive(Clone, PartialEq)]
enum Read {
    Ty(TyId),
    Said(Said),
}

impl Reader {
    pub(in crate::lower) fn new(book: Rc<Book>, cx: &Cx) -> Reader {
        let mut defs: FxHashMap<String, Option<DefId>> = FxHashMap::default();
        let mut all: FxHashMap<String, Vec<DefId>> = FxHashMap::default();
        for i in 0..cx.hir.all_defs().len() as u32 {
            // Two of a name, or of a name and place: neither is meant.
            if let Some(name) = cx.def_text(DefId(i)) {
                all.entry(name).or_default().push(DefId(i));
            }
        }
        for (name, ds) in all {
            if let [d] = ds[..] {
                defs.insert(name, Some(d));
                continue;
            }
            for d in ds {
                if let Some(at) = cx.def_text_at(d, &name) {
                    (defs.entry(at).and_modify(|d| *d = None)).or_insert(Some(d));
                }
            }
        }
        let mut leaves = FxHashMap::default();
        for i in 0..cx.types.len() as u32 {
            let k = cx.types.kind(TyId(i));
            if is_leaf(k) {
                leaves.insert(format!("{k:?}"), TyId(i));
            }
        }
        let files = (cx.locs.iter())
            .flat_map(|l| l.shown_paths().enumerate())
            .map(|(i, p)| (p.to_string(), FileId(i as u32)))
            .collect();
        let imps = (cx.hir.all_impls().iter().enumerate())
            .map(|(i, x)| ((x.iface, x.ty, x.iface_args.clone()), i as u32))
            .collect();
        Reader {
            rows: vec![None; book.rows()],
            book,
            defs,
            leaves,
            files,
            imps,
        }
    }

    pub(in crate::lower) fn text(&self, i: u32) -> Option<&str> {
        self.book.text(i)
    }

    fn def(&self, cx: &Cx, text: u32) -> Option<DefId> {
        let text = self.book.text(text)?;
        if let Some(d) = self.defs.get(text) {
            return *d;
        }
        // One of several of its name there, the only one here.
        let (name, _) = text.split_once('\n')?;
        let d = (*self.defs.get(name)?)?;
        (cx.def_text_at(d, name)? == *text).then_some(d)
    }

    pub(super) fn ty(&mut self, cx: &mut Cx, row: u32) -> Option<TyId> {
        match self.read(cx, row)? {
            Read::Ty(t) => Some(t),
            Read::Said(_) => None,
        }
    }

    fn tys(&mut self, cx: &mut Cx, rows: &[u32]) -> Option<Vec<TyId>> {
        rows.iter().map(|r| self.ty(cx, *r)).collect()
    }

    pub(in crate::lower) fn said(&mut self, cx: &mut Cx, row: u32) -> Option<Said> {
        match self.read(cx, row)? {
            Read::Said(s) => Some(s),
            Read::Ty(_) => None,
        }
    }

    fn read(&mut self, cx: &mut Cx, row: u32) -> Option<Read> {
        if let Some(r) = self.rows.get(row as usize)? {
            return r.clone();
        }
        let r = self.read_row(cx, row);
        self.rows[row as usize] = Some(r.clone());
        r
    }

    fn read_row(&mut self, cx: &mut Cx, row: u32) -> Option<Read> {
        let book = self.book.clone();
        let r = book.row(row)?;
        let text = |i: u32| book.text(i);
        let kind = match r {
            [tag::LEAF, t] => return self.leaves.get(text(*t)?).copied().map(Read::Ty),
            [tag::ADT, d, args @ ..] => TyKind::Adt(self.def(cx, *d)?, self.tys(cx, args)?),
            [tag::DYN, d, args @ ..] => TyKind::Dyn(self.def(cx, *d)?, self.tys(cx, args)?),
            [tag::ARRAY, e] => TyKind::Array(self.ty(cx, *e)?),
            [tag::MAP, a, b] => TyKind::Map(self.ty(cx, *a)?, self.ty(cx, *b)?),
            [tag::TUPLE, es @ ..] => TyKind::Tuple(self.tys(cx, es)?),
            [tag::RESULT, a, b] => TyKind::Result(self.ty(cx, *a)?, self.ty(cx, *b)?),
            [tag::PROMISE, a, b] => TyKind::Promise(self.ty(cx, *a)?, self.ty(cx, *b)?),
            [tag::SHARED, e] => TyKind::Shared(self.ty(cx, *e)?),
            [tag::PTR, e] => TyKind::Ptr(self.ty(cx, *e)?),
            [tag::CLOSURE, d] => TyKind::Closure(self.def(cx, *d)?),
            [tag::PARAM, n] => TyKind::Param(*n),
            [tag::OPTION, n, e] => TyKind::Option(
                self.ty(cx, *e)?,
                *NOTHINGS.iter().find(|x| nothing(**x) == *n)?,
            ),
            [tag::FN, rest, params @ .., ret, throws] => TyKind::FnPtr {
                params: self.tys(cx, params)?,
                ret: self.ty(cx, *ret)?,
                throws: self.ty(cx, *throws)?,
                rest: *rest != 0,
            },
            [tag::OBJECT, fields @ ..] => {
                let mut key = vec![];
                for f in fields.chunks_exact(3) {
                    key.push((
                        text(f[0])?.to_string(),
                        self.ty(cx, f[1])?,
                        f[2] & 1 != 0,
                        f[2] & 2 != 0,
                    ));
                }
                TyKind::Adt(cx.concrete_anon(&key)?, vec![])
            }
            [tag::UNION, members @ ..] => {
                let mut members = self.tys(cx, members)?;
                members.sort_unstable_by_key(|t| t.0);
                TyKind::Adt(*cx.hir.union_shapes().get(&members)?, vec![])
            }
            [tag::NUM, lo, hi] => {
                return Some(Read::Said(Said::Num(u64::from(*lo) | u64::from(*hi) << 32)))
            }
            [tag::TY, t] => return Some(Read::Said(Said::Ty(self.ty(cx, *t)?))),
            [tag::DEF, d] => return Some(Read::Said(Said::Def(self.def(cx, *d)?))),
            [tag::DEF_OF, t] => {
                let t = self.ty(cx, *t)?;
                let TyKind::Adt(d, _) = cx.kind(t) else {
                    return None;
                };
                return Some(Read::Said(Said::Def(d)));
            }
            [tag::TEXT, t] => return Some(Read::Said(Said::Text(text(*t)?.into()))),
            [tag::AT, file, lo, hi] => {
                let file = *self.files.get(text(*file)?)?;
                return Some(Read::Said(Said::At(Span {
                    file,
                    lo: *lo,
                    hi: *hi,
                })));
            }
            [tag::FILE, file] => {
                let file = *self.files.get(text(*file)?)?;
                return Some(Read::Said(Said::File(file.0)));
            }
            [tag::AGG, name, size, align, fields @ ..] => {
                let mut l = AggLayout {
                    name: text(*name)?.to_string(),
                    size: *size,
                    align: *align,
                    fields: vec![],
                };
                for f in fields.as_chunks::<3>().0 {
                    let t = match f[0] {
                        0 => *SCALARS.get(f[1] as usize)?,
                        _ => match self.said(cx, f[1])? {
                            Said::Agg(a) => Ty::Agg(a),
                            _ => return None,
                        },
                    };
                    l.fields.push((t, f[2]));
                }
                return Some(Read::Said(Said::Agg(cx.push_agg(l))));
            }
            all @ [tag::DATA | tag::STATIC | tag::EXTERN | tag::DEBUG, ..] => {
                return self.read_code(cx, all).map(Read::Said);
            }
            [tag::FUNC, work] => {
                let work = crate::lower::Work::unsay(&self.said(cx, *work)?)?;
                return Some(Read::Said(Said::Func(cx.func_of(work, None))));
            }
            [tag::LIST, items @ ..] => {
                let l: Option<Vec<Said>> = items.iter().map(|i| self.said(cx, *i)).collect();
                return Some(Read::Said(Said::List(l?)));
            }
            [tag::IMP, iface, ty, args @ ..] => {
                let key = (
                    self.def(cx, *iface)?,
                    self.ty(cx, *ty)?,
                    self.tys(cx, args)?,
                );
                return Some(Read::Said(Said::Imp(*self.imps.get(&key)?)));
            }
            _ => return None,
        };
        let t = cx.intern(kind);
        Some(Read::Ty(cx.canon(t)))
    }
}

/// A type without parts, spelled as it is.
fn is_leaf(k: &TyKind) -> bool {
    !matches!(
        k,
        TyKind::Adt(..)
            | TyKind::Dyn(..)
            | TyKind::Array(_)
            | TyKind::Map(..)
            | TyKind::Tuple(_)
            | TyKind::Option(..)
            | TyKind::Result(..)
            | TyKind::Promise(..)
            | TyKind::Shared(_)
            | TyKind::Ptr(_)
            | TyKind::FnPtr { .. }
            | TyKind::Closure(_)
            | TyKind::Param(_)
            | TyKind::Op(..)
    )
}
