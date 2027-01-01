//! A digest of what a program says of one of its definitions, equal in two programs exactly where
//! they say the same (#5249). Std's unit keeps it per definition, and lowering answers the
//! question "what is `D`" with it: code kept from another build stands where it is the same.
//!
//! It is made in two steps, as the last part is each program's own ([`Digests::own`] has the first
//! two). What goes in, in this order:
//! 1. The definition as [`Contents::of_moved`] writes it: name, signature, body, places. The
//!    program's own numbers are left out there. The places count from where the definition starts,
//!    and the lines they are on from its line ([`Digests::lines`]): a line added above changes no
//!    digest. Where it starts is beside the digest ([`Own::place`]), for whoever goes by lines.
//! 2. Those numbers, in the order they came, each as what it means ([`Digests::aside`]): a
//!    definition by its name, a type by its structure ([`Digests::ty`]), an implementation by its
//!    interface and type, a C export and a slot by name, a place in another file by the module's
//!    name, line and column.
//! 3. What the program's tables say of it ([`Digests::beside`]): sets by their name where they
//!    have it, then the tables' entries, then its decorators.
//!
//! A definition behind a name or a type is named, not described: who looks into it asks for its
//! digest too. An object type without a name is its fields. There is no digest of a definition
//! that mentions one whose name is another's too ([`ModuleNames::tells`]), or a type whose number is
//! sema's alone (`TyOp::Alias`, `Convert`, `Inline`,
//! `ErrSite`): the same number means something else in another program.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use rustc_hash::FxHashMap;
use velt_common::{FileId, Room, Span};

use crate::hir::{
    AdtKind, ConstTree, DecoratorTarget, Def, DefId, FnWrapped, FreshClosure, Program, TyId,
    TyKind, TyOp,
};
use crate::{Aside, Contents, ModuleNames, Near};

/// 128 bits, the same for one compiler: a store's key names the compiler.
pub type Digest = u128;

/// What digests go by of the program's files.
pub trait Files {
    /// Where each of its lines starts, in order. Nothing for a file that isn't known, or that is
    /// the same whole in every program that is asked (std's): its offsets say all.
    fn lines(&self, file: FileId) -> &[u32];
    /// The spare blanks its columns leave out.
    fn room(&self, file: FileId) -> Option<&Room>;
}

/// What a definition itself says ([`Digests::own`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Own {
    pub digest: Digest,
    /// Where it starts, which the digest doesn't tell, and the part of the file its places are in:
    /// the code of a function has lines, and that of a class's initializers. `None` when it says no
    /// place.
    pub place: Option<Near>,
}

/// A type's digest, and the outermost object type being read that it goes back to
/// ([`Digests::open`]).
#[derive(Clone, Copy)]
struct Ty {
    digest: Digest,
    back: usize,
}

/// Works out digests of `p`'s definitions; what it found of the types serves the next.
pub struct Digests<'p> {
    p: &'p Program,
    names: Rc<ModuleNames>,
    files: Box<dyn Files + 'p>,
    contents: Contents,
    tys: FxHashMap<TyId, Digest>,
    /// The object types without a name being read, outermost first: one that is met again is its
    /// place here.
    open: Vec<DefId>,
}

/// `x` as a digest.
pub fn hashed(x: impl Hash) -> Digest {
    let half = |salt: u8| {
        let mut s = DefaultHasher::new();
        salt.hash(&mut s);
        x.hash(&mut s);
        u128::from(s.finish())
    };
    half(0) << 64 | half(1)
}

impl<'p> Digests<'p> {
    pub fn new(p: &'p Program, names: Rc<ModuleNames>, files: impl Files + 'p) -> Self {
        Digests {
            p,
            names,
            files: Box::new(files),
            contents: Contents::default(),
            tys: FxHashMap::default(),
            open: vec![],
        }
    }

    /// The digest of `d` (module docs); `None` where it mentions what only this program knows.
    pub fn of(&mut self, d: DefId) -> Option<Own> {
        let own = self.own(d)?;
        let digest = self.with_tables(own.digest, d)?;
        Some(Own { digest, ..own })
    }

    /// What the definition itself says (parts 1 and 2 of the module docs): the same in every
    /// program that checked it, so std's unit can keep it. (A function left unchecked,
    /// `Program::unchecked`, has no body.)
    pub fn own(&mut self, d: DefId) -> Option<Own> {
        let mut contents = std::mem::take(&mut self.contents);
        let def = self.p.def(d);
        let f = matches!(def, Def::Fn(_));
        let (bytes, aside, near) = contents.of_moved(def);
        let said = hashed((bytes, near.map(|n| self.lines(n))));
        let meant: Option<Vec<Digest>> = aside.iter().map(|a| self.aside(*a)).collect();
        self.contents = contents;
        Some(Own {
            digest: hashed((said, meant?)),
            place: near.filter(|n| f || n.has_parts()),
        })
    }

    /// Where the lines and spare blanks of a part of a file are, from where the definition starts:
    /// with the distance of a place from there, this decides its line, counted from the
    /// definition's, and its column.
    fn lines(&self, near: Near) -> Digest {
        let from = |at: u32| i64::from(at) - i64::from(near.start.lo);
        let lines = self.files.lines(near.start.file);
        // From the line of the first place on.
        let first = (lines.partition_point(|&l| l <= near.first)).saturating_sub(1);
        let last = lines.partition_point(|&l| l <= near.last);
        let lines = lines.get(first..last).unwrap_or_default();
        let begin = lines.first().copied().unwrap_or(near.first);
        let gaps: Vec<_> = (self.files.room(near.start.file).into_iter())
            .flat_map(|r| r.gaps(begin, near.last))
            .map(|(at, len)| (from(at), len))
            .collect();
        hashed((lines.iter().map(|&l| from(l)).collect::<Vec<_>>(), gaps))
    }

    /// A place by its module, line and column.
    fn at(&self, at: Span) -> Option<Digest> {
        let lines = self.files.lines(at.file);
        let line = lines.partition_point(|&l| l <= at.lo);
        let begin = line.checked_sub(1).map_or(0, |l| lines[l]);
        let room = (self.files.room(at.file)).map_or(0, |r| r.within(begin, at.lo));
        let len = at.hi.wrapping_sub(at.lo);
        let name = self.names.name(at.file)?;
        Some(hashed((name, line, at.lo - begin - room, len)))
    }

    /// A place in the body of the function `of`, from where that starts: its line and column follow,
    /// as the function's own part has the lines of its body ([`Self::lines`]).
    fn within(&self, of: Option<&Def>, at: Span) -> Option<Digest> {
        match of {
            Some(Def::Fn(f)) if f.span.file == at.file && f.span.lo <= at.lo => {
                Some(hashed((at.lo - f.span.lo, at.hi.wrapping_sub(at.lo))))
            }
            _ => self.at(at),
        }
    }

    /// Where `d` starts and the part of its file its places are in ([`Own::place`]), also where it
    /// has no digest.
    pub fn place(&mut self, d: DefId) -> Option<Near> {
        self.contents.of_moved(self.p.def(d)).2
    }

    /// The digest of `d`, whose own part ([`Self::own`]) is `own`, in this program: what its tables
    /// say added, which reads no body.
    pub fn with_tables(&mut self, own: Digest, d: DefId) -> Option<Digest> {
        Some(hashed((own, self.beside(d)?)))
    }

    /// The name of `d`, where no other definition has it.
    fn name(&self, d: DefId) -> Option<&'p str> {
        let def = self.p.defs.get(d.0 as usize)?;
        let name = match def {
            Def::Fn(f) => &f.name,
            Def::ExternFn(f) => &f.name,
            Def::Adt(a) => &a.name,
            Def::Enum(e) => &e.name,
            Def::Global(g) => &g.name,
            Def::Interface(i) => &i.name,
            Def::Absent => return Some(""),
        };
        self.names.tells(def).then_some(name)
    }

    /// `d` where it is mentioned: by name, or by its fields when it has none.
    fn def(&mut self, d: DefId) -> Option<Ty> {
        let a = match self.p.defs.get(d.0 as usize) {
            Some(Def::Adt(a)) if a.kind == AdtKind::Anon => a,
            // Several modules may declare one.
            Some(Def::ExternFn(f)) => {
                let (name, module) = (self.name(d)?, self.names.name(f.span.file));
                return Some(Ty::closed(hashed((3u8, name, module))));
            }
            _ => return Some(Ty::closed(hashed((0u8, self.name(d)?)))),
        };
        if let Some(at) = self.open.iter().position(|o| *o == d) {
            return Some(Ty {
                digest: hashed((1u8, self.open.len() - at)),
                back: at,
            });
        }
        let at = self.open.len();
        self.open.push(d);
        let fields: Option<Vec<_>> = (a.fields.iter())
            .map(|f| Some((&f.name, f.optional, f.presence, self.part(f.ty)?)))
            .collect();
        self.open.pop();
        let fields = fields?;
        let back = fields.iter().map(|(.., t)| t.back).min();
        let fields: Vec<_> = fields
            .iter()
            .map(|(n, o, p, t)| (*n, *o, *p, t.digest))
            .collect();
        Some(Ty {
            // The name too: one with code (a literal with methods) isn't told by its fields.
            digest: hashed((2u8, &a.name, fields)),
            back: back.filter(|b| *b < at).unwrap_or(usize::MAX),
        })
    }

    /// The digest of type `t`, by structure.
    pub fn ty(&mut self, t: TyId) -> Option<Digest> {
        self.part(t).map(|t| t.digest)
    }

    fn part(&mut self, t: TyId) -> Option<Ty> {
        if let Some(&digest) = self.tys.get(&t) {
            return Some(Ty::closed(digest));
        }
        let kind = self.p.types.kind(t);
        let own = match kind {
            TyKind::Adt(d, _) | TyKind::Dyn(d, _) | TyKind::Closure(d) => self.def(*d)?,
            TyKind::Op(
                TyOp::Alias(_) | TyOp::Convert(_) | TyOp::Inline(_) | TyOp::ErrSite(_),
                _,
            ) => return None,
            TyKind::Option(_, n) => Ty::closed(hashed(n)),
            TyKind::FnPtr { params, rest, .. } => Ty::closed(hashed((params.len(), rest))),
            TyKind::Op(op, _) => Ty::closed(hashed(op)),
            TyKind::Array(_)
            | TyKind::Map(..)
            | TyKind::Tuple(_)
            | TyKind::Result(..)
            | TyKind::Promise(..)
            | TyKind::Shared(_)
            | TyKind::Ptr(_) => Ty::closed(0),
            // Without parts: itself.
            k => Ty::closed(hashed(k)),
        };
        let mut back = own.back;
        let mut parts = vec![];
        for c in crate::types::children(kind) {
            let c = self.part(c)?;
            back = back.min(c.back);
            parts.push(c.digest);
        }
        let digest = hashed((std::mem::discriminant(kind), own.digest, parts));
        // One that goes back to a type being read has another digest when read by itself.
        if back == usize::MAX {
            self.tys.insert(t, digest);
        }
        Some(Ty { digest, back })
    }

    /// A number of the program's own as what it means.
    fn aside(&mut self, a: Aside) -> Option<Digest> {
        Some(match a {
            Aside::Def(d) => self.def(d)?.digest,
            Aside::Ty(t) => self.ty(t)?,
            Aside::File(f) => hashed(self.names.name(f)?),
            Aside::At(s) => self.at(s)?,
            Aside::Impl(i) => {
                let p = self.p;
                let i = p.impls.get(i as usize)?;
                let args = self.tys_of(&i.iface_args)?;
                hashed((self.name(i.iface)?, args, self.ty(i.ty)?))
            }
            Aside::Export(i) => hashed(&self.p.c_exports.get(i as usize)?.name),
            Aside::Slot(i) => {
                let m = self.p.module_state.as_ref()?;
                let at = *m.in_order().get(i as usize)?;
                hashed(self.name(*m.slots.get(at as usize)?)?)
            }
        })
    }

    /// A decorator's argument, with an enum by its name.
    fn constant(&self, c: &ConstTree) -> Option<Digest> {
        Some(match c {
            ConstTree::Array(xs) => {
                let xs: Option<Vec<_>> = xs.iter().map(|x| self.constant(x)).collect();
                hashed((0u8, xs?))
            }
            ConstTree::Object(ps) => {
                let ps = ps.iter().map(|(n, x)| Some((n, self.constant(x)?)));
                hashed((1u8, ps.collect::<Option<Vec<_>>>()?))
            }
            ConstTree::EnumMember(d, v) => hashed((2u8, self.name(*d)?, v)),
            // No number of the program is in it: its text is what it is.
            c => hashed((3u8, format!("{c:?}"))),
        })
    }

    fn tys_of(&mut self, ts: &[TyId]) -> Option<Vec<Digest>> {
        ts.iter().map(|&t| self.ty(t)).collect()
    }

    /// What the program's tables say of `d`. Lowering reads these through types that ask for the
    /// digest (velt_vir lower/whole.rs `DefSet`, `DefTable`): one that is read so has to be here,
    /// which its test compares.
    fn beside(&mut self, d: DefId) -> Option<Digest> {
        let p = self.p;
        let sets: Vec<&str> = (sets_of_defs(p).into_iter())
            .filter(|(_, s)| s.contains(&d))
            .map(|(name, _)| name)
            .collect();
        let upcasts: Option<Vec<_>> = (p.upcasts.get(&d).into_iter().flatten())
            .map(|&d| Some(self.def(d)?.digest))
            .collect();
        let fresh = match p.fresh_closures.get(&d) {
            None => None,
            Some(FreshClosure::New(t)) => Some((0u8, self.ty(*t)?, 0)),
            Some(FreshClosure::Several(t)) => Some((1, self.ty(*t)?, 0)),
            Some(FreshClosure::Converts { from, to }) => Some((2, self.ty(*from)?, self.ty(*to)?)),
        };
        let wraps = match p.fn_wrappers.get(&d) {
            None => None,
            Some(FnWrapped::Local(l)) => Some((0u8, l.0, "", vec![], "")),
            Some(FnWrapped::Fn(f, ts)) => Some((1, 0, self.name(*f)?, self.tys_of(ts)?, "")),
            Some(FnWrapped::Rest(l)) => Some((2, l.0, "", vec![], "")),
            Some(FnWrapped::Method(l)) => Some((7, l.0, "", vec![], "")),
            Some(FnWrapped::Hidden(e)) => Some((3, 0, self.name(*e)?, vec![], "")),
            Some(FnWrapped::Entry(h)) => Some((4, 0, self.name(*h)?, vec![], "")),
            Some(FnWrapped::HiddenLocal(l, e)) => Some((5, l.0, self.name(*e)?, vec![], "")),
            Some(FnWrapped::HiddenFn(f, ts, e)) => {
                Some((6, 0, self.name(*f)?, self.tys_of(ts)?, self.name(*e)?))
            }
        };
        let mut bounds = vec![];
        for (i, ts) in p.dyn_bounds.get(&d).into_iter().flatten() {
            bounds.push((self.name(*i)?, self.tys_of(ts)?));
        }
        let decorators: Option<Vec<_>> = (p.decorators.get(&DecoratorTarget::Def(d)))
            .into_iter()
            .flatten()
            .map(|u| {
                let args: Option<Vec<_>> = u.args.iter().map(|a| self.constant(a)).collect();
                Some((self.name(u.def)?, args?))
            })
            .collect();
        let copied = match p.whole_copies.get(&d) {
            None => None,
            Some((m, own, hidden)) => Some((self.name(*m)?, *own, hidden)),
        };
        let targets = p.cpu_targets.get(&d);
        let changes = match p.closure_changes.get(&d) {
            None => None,
            Some((alone, all)) => {
                let of = p.defs.get(d.0 as usize);
                let all = all.iter().map(|(n, at)| Some((n, self.within(of, *at)?)));
                Some((*alone, all.collect::<Option<Vec<_>>>()?))
            }
        };
        Some(hashed((
            sets,
            upcasts?,
            targets,
            fresh,
            wraps,
            bounds,
            copied,
            decorators?,
            changes,
        )))
    }
}

impl Ty {
    fn closed(digest: Digest) -> Self {
        Ty {
            digest,
            back: usize::MAX,
        }
    }
}

/// A set of definitions as the program has it.
pub type DefSet = rustc_hash::FxHashSet<DefId>;

/// The program's sets of definitions that say something of each: part of its digest.
pub fn sets_of_defs(p: &Program) -> [(&'static str, &DefSet); 13] {
    [
        ("assigned_objects", &p.assigned_objects),
        ("kept_closures", &p.kept_closures),
        ("freezable", &p.freezable),
        ("disposed_explicitly", &p.disposed_explicitly),
        ("changes_held", &p.changes_held),
        ("runs_code", &p.runs_code),
        ("code_written", &p.code_written),
        ("weak_crossed", &p.weak_crossed),
        ("arg_free_generic_fns", &p.arg_free_generic_fns),
        ("lock_free_callbacks", &p.lock_free_callbacks),
        ("ends_uncaught", &p.ends_uncaught),
        ("viewless_callbacks", &p.viewless_callbacks),
        ("unchecked", &p.unchecked),
    ]
}

#[cfg(test)]
#[path = "def_digest_tests.rs"]
mod tests;
