//! What a definition or a type of a checked program is called on disk, where another version of the program,
//! another program of the package or another checkout looks it up (#7066): never by a number of one check, nor
//! by where a checkout lies.
//!
//! A definition has the root its file is in ([`Root`]), the module's path below that and its name there. The
//! names of the program itself ([`FnDef::name`]) don't do: they go from the program's first file, so a module
//! has another one in a test's program than in the package's, and a directory `models` of the program and
//! a package `models` have the same. A closure is called after the function it is in and its place among that one's own,
//! in the order of the source: `velt dev` numbers them otherwise (`closure_names.rs`).
//!
//! A type that nobody declared (a union, an object type) is named in the program by its text, in which
//! two classes `User` of two modules read the same. It has the hash of its structure here. An interface that
//! nobody declared has no name if it has methods, nor has a deferred type (`TyOp`) that sema has by a number:
//! what tells them from others isn't in the program, or goes by the program's own names.
//!
//! **A name says where to look, not that what is there still holds**: the reader compares what the record was
//! made of. A closure written before others moves their names, so theirs find another's record or none.
//! What a type is made of is in the name of one without a declaration only. And what can't be told from another
//! definition of the program has no name, and nothing is kept of it.
//!
//! [`FnDef::name`]: crate::hir::FnDef::name

mod rings;

use std::fmt::Write as _;

use rustc_hash::{FxHashMap, FxHashSet};
use velt_common::FileId;

use super::CLOSURE;
use crate::hir::{self, Def, DefId, FnDef, TyId, TyKind};
use rings::Rings;

/// The modules generators make (veltc `generate`).
const GENERATED: &str = "<generated>";

/// What a file is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Root {
    Std,
    /// The program's own package, a member of its workspace or a package by path.
    Own {
        package: String,
    },
    /// One of the registry, of git or a URL.
    Fetched {
        package: String,
        version: String,
    },
    Npm {
        package: String,
    },
}

/// Where a module is, wherever its root lies.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub root: Root,
    /// The path below the root, with `/` on every system (`src/store.velt`).
    pub path: String,
    /// The module's file in this check, which tells the class `C` in the function `f` of the program's first
    /// module (`f::C`) from the class `C` of a module `f`.
    pub file: FileId,
}

/// A name and its hash. What is kept under the hash has the text beside it.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DiskName {
    pub text: String,
    pub hash: [u8; 32],
}

impl DiskName {
    fn new(text: String) -> DiskName {
        let hash = *blake3::hash(text.as_bytes()).as_bytes();
        DiskName { text, hash }
    }

    fn hex(&self) -> String {
        self.hash.iter().map(|b| format!("{b:02x}")).collect()
    }
}

/// The names of a program's definitions and types.
pub struct DiskNames<'p> {
    p: &'p hir::Program,
    place: &'p dyn Fn(&str) -> Option<Place>,
    /// Each module's place as names have it, and its file.
    places: FxHashMap<&'p str, Option<(String, FileId)>>,
    /// Of each closure its place among those of the function it is in.
    closures: FxHashMap<DefId, usize>,
    /// The functions by the program's names; `None` where two have one.
    by_name: FxHashMap<&'p str, Option<DefId>>,
    /// Those that have a name in common with another.
    alike: FxHashSet<DefId>,
    /// The types nobody declared that have themselves in them, by way of each other, with the number of their ring.
    rings: Rings,
    /// The ring whose members' texts are being made.
    within: Option<usize>,
    /// The structures of a ring's members, together.
    ring_texts: FxHashMap<usize, Option<String>>,
    defs: FxHashMap<DefId, Option<DiskName>>,
    tys: FxHashMap<TyId, Option<DiskName>>,
}

impl<'p> DiskNames<'p> {
    /// `place` says where a module is that the program calls so (`std/fs`), the first one of the program `""`;
    /// `None` for one without a place of its own (generated code).
    pub fn new(p: &'p hir::Program, place: &'p dyn Fn(&str) -> Option<Place>) -> Self {
        let mut names = Self {
            p,
            place,
            places: FxHashMap::default(),
            closures: closures(p),
            by_name: FxHashMap::default(),
            alike: FxHashSet::default(),
            rings: Rings::new(p),
            within: None,
            ring_texts: FxHashMap::default(),
            defs: FxHashMap::default(),
            tys: FxHashMap::default(),
        };
        for (d, def) in p.defs.iter().enumerate() {
            if let Def::Fn(f) = def {
                let of_name = names.by_name.entry(f.name.as_str());
                let two = of_name.and_modify(|other| *other = None);
                two.or_insert(Some(DefId(d as u32)));
            }
        }
        names.name_undeclared();
        let mut first: FxHashMap<String, DefId> = FxHashMap::default();
        for d in (0..p.defs.len()).map(|d| DefId(d as u32)) {
            let Some(name) = names.definition(d) else {
                continue;
            };
            if let Some(&other) = first.get(&name.text) {
                // Several modules declare a function of C's or the runtime's: it is one all the same.
                if !matches!(p.def(d), Def::ExternFn(_)) {
                    names.alike.extend([d, other]);
                }
            } else {
                first.insert(name.text, d);
            }
        }
        if !names.alike.is_empty() {
            // Neither has what is named after one.
            names.defs.clear();
            names.tys.clear();
            names.ring_texts.clear();
            names.name_undeclared();
        }
        names
    }

    /// Names the types nobody declared, each after those in it: asked for in another order, one deep in others
    /// would be a call within a call for each.
    fn name_undeclared(&mut self) {
        for d in std::mem::take(&mut self.rings.order) {
            self.definition(d);
            self.rings.order.push(d);
        }
    }

    pub fn definition(&mut self, d: DefId) -> Option<DiskName> {
        if let Some(name) = self.defs.get(&d) {
            return name.clone();
        }
        let name = match self.alike.contains(&d) {
            true => None,
            false => self.text_of(d).map(DiskName::new),
        };
        self.defs.insert(d, name.clone());
        name
    }

    /// The name of type `t`; of one with a definition without a name none.
    pub fn ty(&mut self, t: TyId) -> Option<DiskName> {
        if let Some(name) = self.tys.get(&t) {
            return name.clone();
        }
        let name = self.text_of_ty(t).map(DiskName::new);
        self.tys.insert(t, name.clone());
        name
    }

    /// The text of the undeclared type `d`: its own structure, or one of a ring's all the members', in which
    /// they name each other as the program does.
    fn undeclared(&mut self, d: DefId) -> Option<String> {
        let Some(&ring) = self.rings.of.get(&d) else {
            return self.structure(d);
        };
        if !self.ring_texts.contains_key(&ring) {
            let text = self.ring(ring);
            self.ring_texts.insert(ring, text);
        }
        let all = self.ring_texts[&ring].as_ref()?;
        let name = rings::without_digests(rings::name(self.p.def(d))?);
        Some(format!("{name:?} of {all}"))
    }

    fn ring(&mut self, ring: usize) -> Option<String> {
        let members = self.rings.of.iter().filter(|(_, of)| **of == ring);
        let members: Vec<DefId> = members.map(|(d, _)| *d).collect();
        // Two of one name would not be told apart in the others.
        let plain = |m: &DefId| rings::name(self.p.def(*m)).map(rings::without_digests);
        let names: FxHashSet<_> = members.iter().map(plain).collect();
        (names.len() == members.len()).then_some(())?;
        // A type with a member in it has another text in the ring than elsewhere.
        let elsewhere = (self.within.replace(ring), std::mem::take(&mut self.tys));
        let texts: Option<Vec<String>> = members.iter().map(|m| self.structure(*m)).collect();
        (self.within, self.tys) = elsewhere;
        let mut texts = texts?;
        texts.sort_unstable();
        Some(format!("ring {}", texts.join(" ")))
    }

    fn structure(&mut self, d: DefId) -> Option<String> {
        match self.p.def(d) {
            Def::Adt(a) => self.object(a),
            Def::Enum(e) => self.union(e),
            Def::Interface(i) => self.interface(i),
            _ => None,
        }
    }

    fn text_of(&mut self, d: DefId) -> Option<String> {
        let p = self.p;
        let (kind, name, span) = match p.defs.get(d.0 as usize)? {
            Def::Fn(f) => return self.text_of_fn(d, f),
            Def::ExternFn(f) => return self.foreign(f),
            def if rings::name(def).is_some() => return self.undeclared(d),
            Def::Adt(a) => ("type", &a.name, a.span),
            Def::Enum(e) => ("type", &e.name, e.span),
            Def::Interface(i) => ("interface", &i.name, i.span),
            Def::Global(g) => ("global", &g.name, g.span),
            Def::Absent => return None,
        };
        Some(format!("{kind} {}", self.item(name, span.file)?))
    }

    fn text_of_fn(&mut self, d: DefId, f: &'p FnDef) -> Option<String> {
        // The parts of a closure's name: the function's, and a number for each closure around it.
        let Some(at) = f.name.rfind(CLOSURE) else {
            return self.function(&f.name, f);
        };
        let place = *self.closures.get(&d)?;
        let outer = &f.name[..at];
        let outer = match self.by_name.get(outer) {
            Some(Some(around)) => self.definition(*around)?.text,
            // A getter's or a variable's: they are called otherwise themselves.
            _ if !outer.contains(CLOSURE) => format!("in {}", self.item(outer, f.span.file)?),
            _ => return None,
        };
        Some(format!("{outer}{CLOSURE}{place}}}"))
    }

    fn function(&mut self, name: &'p str, f: &FnDef) -> Option<String> {
        if let Some(of) = f.self_ty.filter(|t| self.is_undeclared(*t)) {
            // After the type's text comes the method's name.
            let (_, method) = name.rsplit_once('.')?;
            return Some(format!("fn of {}.{method}", self.ty(of)?.hex()));
        }
        // What a generator made is numbered by the program, and has a module that isn't one of a package.
        if name.starts_with(['<', '(', '{']) && !name.starts_with(GENERATED) {
            // Made by sema for the types in its text.
            let mut text = format!("fn made {}", rings::without_digests(name));
            let of: Vec<TyId> = f.params.iter().map(|p| p.ty).chain([f.ret]).collect();
            self.list(&mut text, &of)?;
            return Some(text);
        }
        Some(format!("fn {}", self.item(name, f.span.file)?))
    }

    /// A function of C's or the runtime's, called as there and without a module.
    fn foreign(&mut self, f: &hir::ExternFnDef) -> Option<String> {
        let hir::ExternFnDef {
            name,
            symbol,
            params,
            ret,
            is_async,
            host,
            c,
            is_decorator,
            span: _,
        } = f;
        // `CImport` and `HostImport` hold no numbers of a check.
        let mut text = format!("extern {name} {symbol} {is_async} {is_decorator} {host:?} {c:?}");
        self.list(&mut text, params)?;
        self.list(&mut text, &[*ret])?;
        Some(text)
    }

    /// Is `t` a type that nobody declared, or one of the language's?
    fn is_undeclared(&self, t: TyId) -> bool {
        match self.p.types.kind(t) {
            TyKind::Adt(d, _) | TyKind::Dyn(d, _) => rings::name(self.p.def(*d)).is_some(),
            // The implementor of an interface: the method is the interface's.
            TyKind::Param(_) => false,
            _ => true,
        }
    }

    /// `name`, an item of a module, with the module's place in place of the program's name for it. `file`: where
    /// it is, which isn't the module's for some that sema makes.
    fn item(&mut self, name: &'p str, file: FileId) -> Option<String> {
        // A module's path and an item's own name may both have `::` in them.
        let cuts = name
            .match_indices("::")
            .map(|(at, _)| (&name[..at], &name[at + 2..]));
        let of: Vec<_> = (cuts.chain([("", name)]))
            .filter_map(|(module, own)| Some((module, own, self.place(module)?)))
            .collect();
        let one = |of: Vec<&(&'p str, &'p str, (String, FileId))>| match of[..] {
            [(_, own, (at, _))] => Some(format!("{at}::{own}")),
            _ => None,
        };
        let here: Vec<_> = of.iter().filter(|(.., (_, its))| *its == file).collect();
        if !here.is_empty() {
            return one(here);
        }
        // The program's first module names its items without one.
        one(of
            .iter()
            .filter(|(m, ..)| m.is_empty() != name.contains("::"))
            .collect())
    }

    fn place(&mut self, module: &'p str) -> Option<(String, FileId)> {
        let place = self.places.entry(module).or_insert_with(|| {
            let Place { root, path, file } = (self.place)(module)?;
            let at = match root {
                Root::Std => format!("std:{path}"),
                Root::Own { package } => format!("own:{package}:{path}"),
                Root::Fetched { package, version } => format!("fetched:{package}@{version}:{path}"),
                Root::Npm { package } => format!("npm:{package}:{path}"),
            };
            Some((at, file))
        });
        place.clone()
    }

    fn union(&mut self, e: &hir::EnumDef) -> Option<String> {
        let hir::EnumDef {
            // Its members' types don't say all that their texts do: `readonly u8[]` and `u8[]` are one type.
            name,
            generics,
            variants,
            is_copy: _,
            is_union,
            span: _,
        } = e;
        let name = rings::without_digests(name);
        let mut text = format!("union {generics} {is_union} {name:?}");
        for v in variants {
            let hir::VariantDef {
                name: _,
                payload,
                discriminant,
                str_value,
            } = v;
            let _ = write!(text, " {discriminant} {str_value:?}");
            self.list(&mut text, payload)?;
        }
        Some(text)
    }

    fn object(&mut self, a: &hir::AdtDef) -> Option<String> {
        let hir::AdtDef {
            name,
            kind,
            generics,
            fields,
            base,
            // Of a type somebody declared, or what the fields say.
            is_copy: _,
            declared_struct: _,
            c_struct: _,
            c_type: _,
            absent: _,
            private_fields: _,
            opaque: _,
            inherited_inits: _,
            ctor: _,
            dispose: _,
            to_string: _,
            to_json: _,
            inspect: _,
            accessors: _,
            vtable: _,
            span: _,
        } = a;
        let name = rings::without_digests(name);
        let mut text = format!("object {kind:?} {generics} {name:?}");
        self.fields(&mut text, fields)?;
        self.list(&mut text, base.as_slice())?;
        Some(text)
    }

    /// One without methods. What a method takes and gives isn't in the program: its digest beside the text
    /// (`iface_names.rs`) is all that tells it from another, and that is made of the program's names.
    fn interface(&mut self, i: &hir::InterfaceDef) -> Option<String> {
        let hir::InterfaceDef {
            name,
            generics,
            fields,
            methods,
            span: _,
        } = i;
        methods.is_empty().then_some(())?;
        let name = rings::without_digests(name);
        let mut text = format!("interface {generics} {name:?}");
        self.fields(&mut text, fields)?;
        Some(text)
    }

    fn fields(&mut self, text: &mut String, fields: &[hir::FieldDef]) -> Option<()> {
        for f in fields {
            let hir::FieldDef {
                name,
                ty,
                default: _, // An expression.
                optional,
                private,
                presence,
                hidden,
                cell,
                weak,
                declared_only,
            } = f;
            let flags = [
                optional,
                private,
                presence,
                hidden,
                cell,
                weak,
                declared_only,
            ];
            let _ = write!(text, " {name:?} {flags:?}");
            self.list(text, &[*ty])?;
        }
        Some(())
    }

    fn text_of_ty(&mut self, t: TyId) -> Option<String> {
        let (text, d, of) = rings::parts(self.p.types.kind(t));
        let mut text = text?;
        if let Some(d) = d {
            let ring = self.rings.of.get(&d).copied();
            let name = match ring.is_some() && ring == self.within {
                true => format!("{:?}", rings::without_digests(rings::name(self.p.def(d))?)),
                false => self.definition(d)?.hex(),
            };
            let _ = write!(text, " <{name}>");
        }
        self.list(&mut text, &of)?;
        Some(text)
    }

    /// The hashes of `of` and not their texts, which would grow with each type around another.
    fn list(&mut self, text: &mut String, of: &[TyId]) -> Option<()> {
        text.push('(');
        for &t in of {
            text.push_str(&self.ty(t)?.hex());
            text.push(',');
        }
        text.push(')');
        Some(())
    }
}

/// Each closure's place among those directly in the same function, in the order of the source. Of two at one
/// place (a wrapper sema makes) the one with the lower number is first.
fn closures(p: &hir::Program) -> FxHashMap<DefId, usize> {
    type Own = (u32, u32, u32, DefId);
    let mut of: FxHashMap<(FileId, &str), Vec<Own>> = FxHashMap::default();
    for (d, def) in p.defs.iter().enumerate() {
        let Def::Fn(f) = def else { continue };
        let Some((outer, number)) = f.name.rsplit_once(CLOSURE) else {
            continue;
        };
        let Some(number) = number.strip_suffix('}').and_then(|n| n.parse().ok()) else {
            continue;
        };
        let own = (f.span.lo, f.span.hi, number, DefId(d as u32));
        of.entry((f.span.file, outer)).or_default().push(own);
    }
    let mut places = FxHashMap::default();
    for mut own in of.into_values() {
        own.sort_unstable();
        places.extend((own.into_iter().enumerate()).map(|(place, (.., d))| (d, place)));
    }
    places
}
