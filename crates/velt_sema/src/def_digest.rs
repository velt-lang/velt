//! A digest of what a program says of one of its definitions, equal in two programs exactly where
//! they say the same (#5249). Std's unit keeps it per definition, and lowering answers the
//! question "what is `D`" with it: code kept from another build stands where it is the same.
//!
//! What goes in, in this order:
//! 1. The definition as [`Contents::of`] writes it: name, signature, body. The program's own
//!    numbers are left out there, and where the parts are.
//! 2. Those numbers, in the order they came, each as what it means ([`Digests::aside`]): a
//!    definition by its name, a type by its structure ([`Digests::ty`]), an implementation by its
//!    interface and type, a C export and a slot by name. A place in a function is what the reader
//!    calls it (its line, which the code says): one in another definition doesn't count, so an
//!    edit before a class changes nothing of it.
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
use velt_common::Span;

use crate::hir::{
    AdtKind, ConstTree, DecoratorTarget, Def, DefId, FnWrapped, FreshClosure, Program, TyId,
    TyKind, TyOp,
};
use crate::{Aside, Contents, ModuleNames};

/// 128 bits, the same for one compiler: a store's key names the compiler.
pub type Digest = u128;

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
    /// Where a span is, as every program says it.
    place: Box<dyn Fn(Span) -> Option<Digest> + 'p>,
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
    /// `place`: where a span is, as every program says it; `None` when only this one can.
    pub fn new(
        p: &'p Program,
        names: Rc<ModuleNames>,
        place: impl Fn(Span) -> Option<Digest> + 'p,
    ) -> Self {
        Digests {
            p,
            names,
            place: Box::new(place),
            contents: Contents::default(),
            tys: FxHashMap::default(),
            open: vec![],
        }
    }

    /// The digest of `d` (module docs); `None` where it mentions what only this program knows.
    pub fn of(&mut self, d: DefId) -> Option<Digest> {
        let mut contents = std::mem::take(&mut self.contents);
        let def = self.p.def(d);
        let (bytes, aside) = contents.of(def);
        let said = hashed(bytes);
        let counts = |a: &&Aside| !matches!(a, Aside::Place(_)) || matches!(def, Def::Fn(_));
        let meant: Option<Vec<Digest>> = (aside.iter().filter(counts))
            .map(|a| self.aside(*a))
            .collect();
        self.contents = contents;
        Some(hashed((said, meant?, self.beside(d)?)))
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
            .map(|f| Some((&f.name, f.optional, self.part(f.ty)?)))
            .collect();
        self.open.pop();
        let fields = fields?;
        let back = fields.iter().map(|(.., t)| t.back).min();
        let fields: Vec<_> = fields.iter().map(|(n, o, t)| (*n, *o, t.digest)).collect();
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
            Aside::Place(at) => (self.place)(at)?,
            Aside::Impl(i) => {
                let p = self.p;
                let i = p.impls.get(i as usize)?;
                let args = self.tys_of(&i.iface_args)?;
                hashed((self.name(i.iface)?, args, self.ty(i.ty)?))
            }
            Aside::Export(i) => hashed(&self.p.c_exports.get(i as usize)?.name),
            Aside::Slot(i) => {
                let slots = &self.p.module_state.as_ref()?.slots;
                hashed(self.name(*slots.get(i as usize)?)?)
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
        let targets = p.cpu_targets.get(&d);
        Some(hashed((
            sets,
            upcasts?,
            targets,
            fresh,
            wraps,
            bounds,
            decorators?,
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

/// The program's sets of definitions that say something of each: part of its digest.
pub fn sets_of_defs(p: &Program) -> [(&'static str, &std::collections::HashSet<DefId>); 11] {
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
        ("unchecked", &p.unchecked),
    ]
}

#[cfg(test)]
#[path = "def_digest_tests.rs"]
mod tests;
