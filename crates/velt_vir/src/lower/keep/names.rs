//! What a record names things by, as bytes that mean the same in another program ([`Names`]): a
//! definition by its qualified name, a type by its structure, a function by what it is built for,
//! an implementation by what implements which interface, a place by its file and offsets.
//!
//! A name is no proof: another program can have another definition under it. That one says the same
//! is what the function's questions ask (its digest). What must hold here is that a name means one
//! thing in a program: one that two definitions have means none, and what has no name in bytes
//! (`None`) is only in functions that are lowered in every build.
//!
//! Bytes that are damaged, or name what isn't here, give `None`, never a panic: the store's
//! checksum finds damage, and this doesn't rely on it.

use rustc_hash::FxHashMap;
use velt_common::{FileId, Span};
use velt_sema::hir::{Def, DefId, TyId, TyKind, TyOp};
use velt_sema::map_children;

use super::Unsay;
use crate::lower::record::{self, Said, Say};
use crate::lower::{Cx, LkMode, Work};
use crate::vir::AggId;

/// A name longer than this is none: a type's parts are written each time they come, so a type of
/// types can be far longer than it is large.
const MOST: usize = 16 << 10;
/// What is in one another deeper than this has no name.
const DEEPEST: u32 = 64;

const NUM: u8 = 0;
const TEXT: u8 = 1;
const DEF: u8 = 2;
const TYPE: u8 = 3;
const LIST: u8 = 4;
const LAYOUT: u8 = 5;
const CONTENT: u8 = 6;
const FUNC: u8 = 7;
const IMP: u8 = 8;
const AT: u8 = 9;
/// Functions that are built last (`Cx::built_last`).
const TABLE: u8 = 10;
const LATE: u8 = 11;
/// The C function of an export, by its C name: `Work` has its place in the program's list.
const EXPORT: u8 = 12;

/// The names of a program.
#[derive(Default)]
pub(in crate::lower) struct Names {
    /// `None`: several definitions have it.
    defs: FxHashMap<String, Option<DefId>>,
    /// `None`: several files are shown as it.
    files: FxHashMap<String, Option<FileId>>,
    /// The type aliases that have a name (`Program::alias_names`).
    aliases: FxHashMap<String, u32>,
    /// By what [`Names::write`] writes of one, made when the first is read.
    imps: Option<FxHashMap<Vec<u8>, Option<u32>>>,
    /// The texts of the pass's layouts so far.
    layouts: std::cell::RefCell<FxHashMap<AggId, String>>,
}

impl Names {
    pub(in crate::lower) fn of(cx: &Cx) -> Names {
        let mut names = Names::default();
        let defs = record::table(|all| cx.hir.all_defs(all).len());
        for d in (0..defs as u32).map(DefId) {
            let name = cx.spelled_def(d);
            (names.defs.entry(name))
                .and_modify(|known| *known = None)
                .or_insert(Some(d));
        }
        let files = cx.locs.iter().flat_map(|m| &m.files).enumerate();
        for (i, file) in files {
            (names.files.entry(file.clone()))
                .and_modify(|known| *known = None)
                .or_insert(Some(FileId(i as u32)));
        }
        let aliases = cx.hir.alias_names().iter().zip(0..);
        names.aliases = (aliases.filter(|(name, _)| !name.is_empty()))
            .map(|(name, i)| (name.clone(), i))
            .collect();
        names
    }

    /// Append `said` by name; `None`: it has none, and `out` is of no use.
    pub(in crate::lower) fn write(&self, cx: &Cx, said: &Said, out: &mut Vec<u8>) -> Option<()> {
        self.write_in(cx, said, out, 0)
    }

    fn write_in(&self, cx: &Cx, said: &Said, out: &mut Vec<u8>, depth: u32) -> Option<()> {
        if depth > DEEPEST || out.len() > MOST {
            return None;
        }
        match said {
            Said::Num(n) => {
                out.push(NUM);
                put_num(*n, out);
            }
            Said::Text(t) => {
                out.push(TEXT);
                put_bytes(t.as_bytes(), out);
            }
            Said::Def(d) => {
                out.push(DEF);
                self.write_def(cx, *d, out)?;
            }
            Said::Ty(t) => {
                out.push(TYPE);
                self.write_type(cx, *t, out, depth)?;
            }
            Said::List(l) => {
                out.push(LIST);
                put_num(l.len() as u64, out);
                for s in l {
                    self.write_in(cx, s, out, depth + 1)?;
                }
            }
            Said::Agg(a) => {
                out.push(LAYOUT);
                put_bytes(
                    cx.agg_text(*a, &mut self.layouts.borrow_mut()).as_bytes(),
                    out,
                );
            }
            Said::Content(d) => {
                out.push(CONTENT);
                out.extend_from_slice(&cx.digest(*d)?.digest.to_le_bytes());
            }
            Said::Func(f) => {
                let work = cx.works.as_ref()?.get(f)?;
                if let Work::CExport(i) = work {
                    out.push(EXPORT);
                    put_bytes(cx.hir.c_export(*i).name.as_bytes(), out);
                    return Some(());
                }
                out.push(match cx.built_last.get(f) {
                    None => FUNC,
                    Some(false) => TABLE,
                    Some(true) => LATE,
                });
                self.write_in(cx, &work.say(), out, depth + 1)?;
            }
            Said::Imp(i) => {
                out.push(IMP);
                self.write_imp(cx, *i, out, depth)?;
            }
            Said::At(s) => {
                out.push(AT);
                let file = cx.locs.as_ref()?.files.get(s.file.0 as usize)?;
                // One file of the name, or it would be read as another.
                if self.files.get(file) != Some(&Some(s.file)) {
                    return None;
                }
                put_bytes(file.as_bytes(), out);
                put_num(s.lo.into(), out);
                put_num(s.hi.into(), out);
            }
            Said::Unsaid => return None,
        }
        Some(())
    }

    /// The first part of `said` that has no name, by its kind: why [`Self::write`] gave `None`.
    pub(super) fn unnamed(&self, cx: &Cx, said: &Said) -> String {
        let has = |s: &Said| self.write(cx, s, &mut vec![]).is_some();
        let part = |of: Vec<Said>| of.iter().find(|s| !has(s)).map(|s| self.unnamed(cx, s));
        let of = match said {
            Said::List(l) => part(l.clone()),
            Said::Func(f) => match cx.works.as_ref().and_then(|w| w.get(f)) {
                Some(work) => part(vec![work.say()]),
                None => Some("a function of no work".into()),
            },
            Said::Imp(i) => {
                let imp = cx.hir.imp(*i);
                part(vec![(imp.iface, imp.iface_args.as_slice(), imp.ty).say()])
            }
            Said::Ty(t) if cx.is_ph(*t) => Some("a type's place in a shared body".into()),
            Said::Ty(t) => {
                let mut parts = vec![];
                map_children(cx.raw_kind(*t), &mut |p| {
                    parts.push(Said::Ty(p));
                    p
                });
                match def_of(cx.raw_kind(*t)) {
                    None => Some("a type that is put off".into()),
                    Some(def) => part(def.into_iter().map(Said::Def).chain(parts).collect()),
                }
            }
            Said::Def(d) => {
                let kind = match cx.hir.def(*d) {
                    velt_sema::hir::Def::Fn(_) => "a function",
                    velt_sema::hir::Def::Adt(_) => "a type",
                    velt_sema::hir::Def::Global(_) => "a global",
                    _ => "another definition",
                };
                Some(format!("{kind} whose name several have"))
            }
            Said::Content(_) => Some("a definition without a digest".into()),
            Said::At(_) => Some("a place".into()),
            Said::Unsaid => Some("what is never said".into()),
            Said::Num(_) | Said::Text(_) | Said::Agg(_) => None,
        };
        of.unwrap_or_else(|| "a name too long".into())
    }

    fn write_def(&self, cx: &Cx, d: DefId, out: &mut Vec<u8>) -> Option<()> {
        let name = cx.spelled_def(d);
        if self.defs.get(&name) != Some(&Some(d)) {
            return None;
        }
        put_bytes(name.as_bytes(), out);
        Some(())
    }

    fn write_imp(&self, cx: &Cx, i: u32, out: &mut Vec<u8>, depth: u32) -> Option<()> {
        let imp = cx.hir.imp(i);
        let of = (imp.iface, imp.iface_args.as_slice(), imp.ty).say();
        self.write_in(cx, &of, out, depth + 1)
    }

    /// The kind with its parts numbered from 0, then the definition it names, then the parts.
    fn write_type(&self, cx: &Cx, t: TyId, out: &mut Vec<u8>, depth: u32) -> Option<()> {
        if depth > DEEPEST || out.len() > MOST || cx.is_ph(t) {
            return None;
        }
        let kind = cx.raw_kind(t);
        let def = def_of(kind)?;
        let mut parts = vec![];
        let numbered = map_children(kind, &mut |part| {
            parts.push(part);
            TyId(parts.len() as u32 - 1)
        });
        let alias = alias_of(kind);
        let bytes = velt_sema::kind_to_bytes(&with_alias(with_def(numbered, DefId(0)), 0));
        put_bytes(&bytes, out);
        if let Some(a) = alias {
            let name = cx.hir.alias_names().get(a as usize)?;
            if name.is_empty() {
                return None;
            }
            put_bytes(name.as_bytes(), out);
        }
        if let Some(d) = def {
            self.write_def(cx, d, out)?;
        }
        for part in parts {
            self.write_type(cx, part, out, depth + 1)?;
        }
        Some(())
    }

    /// What [`Self::write`] wrote, as this program has it: types and functions nobody asked for yet
    /// are made, as asking for them does. `from` is left after it.
    ///
    /// Only right in the order of `Cx::take_over`: a record's questions one after the other up to
    /// the first that has another answer, then what it told. What reading makes up to there is what
    /// lowering the function would ask for too, also where a name is found missing half way. And
    /// only between functions: the one being built would be noted as naming what is read.
    pub(in crate::lower) fn read(&mut self, cx: &mut Cx, from: &mut &[u8]) -> Option<Said> {
        debug_assert!(!record::on(), "noted as the function's being built");
        self.read_in(cx, from, 0)
    }

    fn read_in(&mut self, cx: &mut Cx, from: &mut &[u8], depth: u32) -> Option<Said> {
        if depth > DEEPEST {
            return None;
        }
        let (&tag, rest) = from.split_first()?;
        *from = rest;
        Some(match tag {
            NUM => Said::Num(get_num(from)?),
            TEXT => Said::Text(get_text(from)?.into()),
            DEF => Said::Def(self.read_def(from)?),
            TYPE => Said::Ty(self.read_type(cx, from, depth)?),
            LIST => {
                let n = usize::try_from(get_num(from)?).ok()?;
                let mut list = Vec::with_capacity(n.min(from.len()));
                for _ in 0..n {
                    list.push(self.read_in(cx, from, depth + 1)?);
                }
                Said::List(list)
            }
            FUNC => {
                let work = Work::unsay(&self.read_in(cx, from, depth + 1)?)?;
                Said::Func(cx.func_in_mode(work, LkMode::Plain))
            }
            EXPORT => {
                let name = get_text(from)?;
                let all = record::table(|o| cx.hir.c_exports().all(o));
                let i = all.iter().position(|e| e.name == name)?;
                Said::Func(cx.func_in_mode(Work::CExport(i as u32), LkMode::Plain))
            }
            TABLE | LATE => match Work::unsay(&self.read_in(cx, from, depth + 1)?)? {
                Work::Glue(g, t) if tag == LATE => Said::Func(cx.late_glue(g, t)),
                Work::Glue(g, t) => Said::Func(cx.fn_table_of(g, t)),
                _ => return None,
            },
            IMP => {
                let start = *from;
                self.read_in(cx, from, depth + 1)?;
                let of = &start[..start.len() - from.len()];
                Said::Imp((*self.implementations(cx).get(of)?)?)
            }
            AT => {
                let file = (*self.files.get(get_text(from)?)?)?;
                let lo = get_num(from)?.try_into().ok()?;
                let hi = get_num(from)?.try_into().ok()?;
                Said::At(Span::new(file, lo, hi))
            }
            // An answer is compared as it is written: nothing asks about these.
            LAYOUT | CONTENT => return None,
            _ => return None,
        })
    }

    fn read_def(&self, from: &mut &[u8]) -> Option<DefId> {
        *self.defs.get(get_text(from)?)?
    }

    fn read_type(&mut self, cx: &mut Cx, from: &mut &[u8], depth: u32) -> Option<TyId> {
        if depth > DEEPEST {
            return None;
        }
        let kind = velt_sema::kind_from_bytes(get_bytes(from)?)?;
        let def = match def_of(&kind)? {
            Some(_) => self.read_def(from)?,
            None => DefId(0),
        };
        let kind = match alias_of(&kind) {
            Some(_) => with_alias(kind, *self.aliases.get(get_text(from)?)?),
            None => kind,
        };
        let mut n = 0;
        map_children(&kind, &mut |part| {
            n += 1;
            part
        });
        let mut parts = Vec::new();
        for _ in 0..n {
            parts.push(self.read_type(cx, from, depth + 1)?);
        }
        let mut at = 0;
        let kind = map_children(&kind, &mut |_| {
            at += 1;
            parts[at - 1]
        });
        let kind = with_def(kind, def);
        is_there(cx, &kind).then(|| cx.types.intern(kind))
    }

    fn implementations(&mut self, cx: &Cx) -> &FxHashMap<Vec<u8>, Option<u32>> {
        if self.imps.is_none() {
            let mut imps = FxHashMap::default();
            let all = record::table(|all| cx.hir.all_impls(all).len());
            for i in 0..all as u32 {
                let mut name = vec![];
                if self.write_imp(cx, i, &mut name, 0).is_some() {
                    (imps.entry(name))
                        .and_modify(|known| *known = None)
                        .or_insert(Some(i));
                }
            }
            self.imps = Some(imps);
        }
        self.imps.get_or_insert_default()
    }
}

/// The definition `kind` names, if it names one; `None` for a kind without a name in another
/// program: what sema puts off but for an alias ([`alias_of`]), whose numbers are its own, an
/// error.
fn def_of(kind: &TyKind) -> Option<Option<DefId>> {
    // Each kind by name: a new one is decided on here.
    match kind {
        TyKind::Adt(d, _) | TyKind::Dyn(d, _) | TyKind::Closure(d) => Some(Some(*d)),
        TyKind::Op(TyOp::Alias(_), _) => Some(None),
        TyKind::Op(..) | TyKind::Error => None,
        TyKind::Int(_)
        | TyKind::Float(_)
        | TyKind::Bool
        | TyKind::Str
        | TyKind::Unit
        | TyKind::Never
        | TyKind::Array(_)
        | TyKind::Map(..)
        | TyKind::Tuple(_)
        | TyKind::Option(..)
        | TyKind::Result(..)
        | TyKind::Promise(..)
        | TyKind::Shared(_)
        | TyKind::FnPtr { .. }
        | TyKind::Param(_)
        | TyKind::Literal(_)
        | TyKind::Symbol
        | TyKind::Ptr(_)
        | TyKind::Simd(_) => Some(None),
    }
}

/// Is the definition `kind` names one of that kind here, with as many type parameters? A class of
/// one build may be an interface of the same name in the next.
fn is_there(cx: &Cx, kind: &TyKind) -> bool {
    let (d, args) = match kind {
        TyKind::Adt(d, args) | TyKind::Dyn(d, args) => (*d, args.len()),
        TyKind::Closure(d) => (*d, 0),
        _ => return true,
    };
    let defs = record::table(|all| cx.hir.all_defs(all));
    match (kind, defs.get(d.0 as usize)) {
        (TyKind::Adt(..), Some(Def::Adt(a))) => a.generics as usize == args,
        (TyKind::Adt(..), Some(Def::Enum(e))) => e.generics as usize == args,
        (TyKind::Dyn(..), Some(Def::Interface(i))) => i.generics as usize == args,
        (TyKind::Closure(_), Some(Def::Fn(_))) => true,
        _ => false,
    }
}

/// The type alias `kind` applies, if it is one.
fn alias_of(kind: &TyKind) -> Option<u32> {
    match kind {
        TyKind::Op(TyOp::Alias(a), _) => Some(*a),
        _ => None,
    }
}

/// `kind`, applying `alias` where it applies one.
fn with_alias(kind: TyKind, alias: u32) -> TyKind {
    match kind {
        TyKind::Op(TyOp::Alias(_), args) => TyKind::Op(TyOp::Alias(alias), args),
        kind => kind,
    }
}

/// `kind`, naming `def` where it names one.
fn with_def(kind: TyKind, def: DefId) -> TyKind {
    match kind {
        TyKind::Adt(_, args) => TyKind::Adt(def, args),
        TyKind::Dyn(_, args) => TyKind::Dyn(def, args),
        TyKind::Closure(_) => TyKind::Closure(def),
        kind => kind,
    }
}

fn put_num(mut n: u64, out: &mut Vec<u8>) {
    while n >= 0x80 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

fn get_num(from: &mut &[u8]) -> Option<u64> {
    let mut n = 0u64;
    for shift in (0..64).step_by(7) {
        let (&byte, rest) = from.split_first()?;
        *from = rest;
        let bits = u64::from(byte & 0x7f);
        if (bits << shift) >> shift != bits {
            return None;
        }
        n |= bits << shift;
        if byte < 0x80 {
            return Some(n);
        }
    }
    None
}

/// Append what names nothing of a program: numbers, and lists of them.
pub(super) fn put_plain(said: &Said, out: &mut Vec<u8>) {
    match said {
        Said::Num(n) => {
            out.push(NUM);
            put_num(*n, out);
        }
        Said::List(l) => {
            out.push(LIST);
            put_num(l.len() as u64, out);
            l.iter().for_each(|s| put_plain(s, out));
        }
        _ => unreachable!("ICE: a name in what has none"),
    }
}

/// Is what [`Names::write`] wrote another thing than no, zero or an empty list?
pub(super) fn says_something(written: &[u8]) -> bool {
    !matches!(written, [] | [NUM, 0] | [LIST, 0])
}

pub(super) fn put_bytes(bytes: &[u8], out: &mut Vec<u8>) {
    put_num(bytes.len() as u64, out);
    out.extend_from_slice(bytes);
}

pub(super) fn get_bytes<'a>(from: &mut &'a [u8]) -> Option<&'a [u8]> {
    let len = usize::try_from(get_num(from)?).ok()?;
    let (bytes, rest) = from.split_at_checked(len)?;
    *from = rest;
    Some(bytes)
}

pub(super) fn get_text<'a>(from: &mut &'a [u8]) -> Option<&'a str> {
    std::str::from_utf8(get_bytes(from)?).ok()
}
