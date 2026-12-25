//! DWARF types of the debug types of source variables (`vir::Program::debug_types`).
//!
//! Each debug type keeps its source name, so a debugger shows `number`, `Point` or
//! `string[]`, and the LLDB formatters (editors/lldb) recognize a type by it:
//! - scalars: a typedef with the source name of the base type of the VIR type that holds the
//!   value (a `number` counter stored as an integer is `number`, a typedef of `i32`);
//! - `string`: a 24-byte structure of three words (rt_abi.md "Strings"), decoded by the
//!   formatters;
//! - arrays: `{ data: T*, len, cap }`; structs, tuples: structures with named members at
//!   their layout offsets;
//! - classes: a typedef named after the class, of a pointer to the object structure
//!   (`$vtable` first when objects have one);
//! - enums without payloads: enumerations over `i64`; tagged types: a typedef of a structure
//!   `<name> $tagged` holding the tag, then a union of one structure per variant (its view
//!   aggregate);
//! - options: the inner type (a pointer niche), a `boolean`, or a typedef of a structure
//!   `<name> $option` holding `{ some, value }`;
//!   `shared<T>`: a typedef of a pointer to `{ count, value }`;
//! - anything else: its raw words.
//!
//! A type is a [`CodeType`]: finished bytes that name the types they refer to by key, so that a
//! kept function's types and the program's are one where they are the same.

use std::hash::{Hash, Hasher};
use std::sync::{Mutex, OnceLock, PoisonError};

use cranelift_codegen::gimli;
use rustc_hash::{FxHashMap, FxHasher};
use velt_vir::vir::{self, AggId, DebugField, DebugKind, DebugTyId, Ty};

use super::bytes::{Bytes, Kind};
use crate::kept::{CodeType, Hole};

/// What a key stands for in this program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Node {
    /// A debug type; for a scalar or enum with the VIR type holding the value.
    Debug(DebugTyId, Option<Ty>),
    /// A raw VIR value.
    Raw(Ty),
}

/// The types of one program, asked from every thread that compiles its functions.
pub(crate) struct Types<'p> {
    program: &'p vir::Program,
    /// Keys mean the same in every program: kept functions have them too.
    lasting: bool,
    prints: OnceLock<Vec<u128>>,
    nodes: Mutex<FxHashMap<u128, Node>>,
}

/// How far below a type what it is made of still makes it another one ([`Types::prints`]).
const DEPTH: usize = 12;

impl<'p> Types<'p> {
    pub(crate) fn new(program: &'p vir::Program, lasting: bool) -> Self {
        Types {
            program,
            lasting,
            prints: OnceLock::new(),
            nodes: Mutex::default(),
        }
    }

    /// The key of a value of debug type `id`; `held` is the VIR type of the local or field
    /// holding it (the encoding of a scalar or enum, which optimizations may narrow), `None` for
    /// its natural one.
    pub(super) fn key(&self, id: DebugTyId, held: Option<Ty>) -> u128 {
        let held = match self.program.debug_ty(id).kind {
            DebugKind::Scalar(natural) => Some(held.unwrap_or(natural)),
            DebugKind::Enum { .. } => Some(held.unwrap_or(Ty::I64)),
            _ => None,
        };
        self.key_of(Node::Debug(id, held))
    }

    fn raw(&self, ty: Ty) -> u128 {
        self.key_of(Node::Raw(ty))
    }

    fn key_of(&self, node: Node) -> u128 {
        let key = match (self.lasting, node) {
            (false, _) => hash_twice(|h| node.hash(h)),
            (true, Node::Debug(id, held)) => {
                let print = self.prints().get(id.0 as usize).copied().unwrap_or(0);
                hash_twice(|h| (print, held).hash(h))
            }
            (true, Node::Raw(ty)) => hash_twice(|h| {
                1u8.hash(h);
                self.hash_raw(ty, h);
            }),
        };
        let mut nodes = self.nodes.lock().unwrap_or_else(PoisonError::into_inner);
        nodes.entry(key).or_insert(node);
        key
    }

    /// Per debug type: its name and layout, and those of the types it is made of, [`DEPTH`] deep
    /// (types contain themselves, and a class reaches most of a program's). Two that differ only
    /// further down would be shown as one of them.
    fn prints(&self) -> &[u128] {
        self.prints.get_or_init(|| {
            let types = &self.program.debug_types;
            let mut prints = vec![0u128; types.len()];
            for _ in 0..DEPTH {
                let next = types.iter().map(|t| {
                    hash_twice(|h| {
                        t.name.hash(h);
                        self.hash_kind(&t.kind, &prints, h);
                    })
                });
                prints = next.collect();
            }
            prints
        })
    }

    fn hash_kind(&self, kind: &DebugKind, prints: &[u128], h: &mut FxHasher) {
        let print = |t: &DebugTyId| prints.get(t.0 as usize);
        std::mem::discriminant(kind).hash(h);
        let fields = |agg: &AggId, fields: &[DebugField], h: &mut FxHasher| {
            self.hash_layout(*agg, h);
            for f in fields {
                (&f.name, f.index, print(&f.ty)).hash(h);
            }
        };
        match kind {
            DebugKind::Scalar(ty) | DebugKind::Opaque(ty) => self.hash_raw(*ty, h),
            DebugKind::Str => {}
            DebugKind::Array { elem } => print(elem).hash(h),
            DebugKind::Struct { agg, fields: f }
            | DebugKind::Class {
                obj: agg,
                fields: f,
            } => fields(agg, f, h),
            DebugKind::Enum { members } => members.hash(h),
            DebugKind::Tagged { agg, variants } => {
                self.hash_layout(*agg, h);
                for v in variants {
                    v.name.hash(h);
                    fields(&v.view, &v.fields, h);
                }
            }
            DebugKind::Option { inner, repr } => {
                print(inner).hash(h);
                self.hash_raw(*repr, h);
            }
            DebugKind::Shared { boxed, inner } => {
                print(inner).hash(h);
                self.hash_layout(*boxed, h);
            }
        }
    }

    /// An aggregate as its numbers' own program has it; nested ones by their layout only.
    fn hash_layout(&self, agg: AggId, h: &mut FxHasher) {
        let layout = self.program.agg(agg);
        (layout.size, layout.fields.len()).hash(h);
        for (ty, at) in &layout.fields {
            at.hash(h);
            match ty {
                Ty::Agg(a) => self.program.agg(*a).size.hash(h),
                scalar => scalar.hash(h),
            }
        }
    }

    fn hash_raw(&self, ty: Ty, h: &mut FxHasher) {
        match ty {
            Ty::Agg(a) => {
                self.program.agg(a).name.hash(h);
                self.hash_layout(a, h);
            }
            scalar => scalar.hash(h),
        }
    }

    /// The type of `key`, if this program has it.
    pub(crate) fn describe(&self, key: u128) -> Option<CodeType> {
        let nodes = self.nodes.lock().unwrap_or_else(PoisonError::into_inner);
        let node = *nodes.get(&key)?;
        drop(nodes);
        let mut b = Entry::default();
        match node {
            Node::Raw(ty) => self.raw_type(&mut b, ty),
            Node::Debug(id, held) => self.debug_type(&mut b, id, held),
        }
        Some(CodeType {
            entry: b.bytes.0,
            types: b.types,
        })
    }

    fn debug_type(&self, b: &mut Entry, id: DebugTyId, held: Option<Ty>) {
        let t = self.program.debug_ty(id);
        let name = &t.name;
        match &t.kind {
            // A typedef carries the source name: debuggers show C base types by their C names.
            DebugKind::Scalar(natural) => {
                b.typedef(name, Of::Key(self.raw(held.unwrap_or(*natural))))
            }
            // Its three words, which the LLDB formatters decode.
            DebugKind::Str => {
                b.structure(name, 24);
                let w = self.raw(Ty::U64);
                for (i, n) in ["w0", "w1", "w2"].into_iter().enumerate() {
                    b.member(n, Of::Key(w), 8 * i as u32);
                }
                b.bytes.end();
            }
            DebugKind::Array { elem } => {
                b.structure(name, 24);
                let data = b.member_later("data", 0);
                let w = self.raw(Ty::U64);
                b.member("len", Of::Key(w), 8);
                b.member("cap", Of::Key(w), 16);
                b.bytes.end();
                b.here(data);
                b.pointer(Of::Key(self.key(*elem, None)));
            }
            DebugKind::Struct { agg, fields } => {
                b.structure(name, self.program.agg(*agg).size);
                self.fields(b, *agg, fields);
                b.bytes.end();
            }
            DebugKind::Class { obj, fields } => self.class(b, name, *obj, fields),
            // An enumeration over the integer holding it.
            DebugKind::Enum { members } => {
                let repr = held.unwrap_or(Ty::I64);
                b.bytes.kind(Kind::Enumeration);
                b.bytes.string(name);
                b.bytes.uleb(repr.scalar_size().unwrap_or(8).into());
                b.of(Of::Key(self.raw(repr)));
                for (n, v) in members {
                    b.bytes.kind(Kind::Enumerator);
                    b.bytes.string(n);
                    b.bytes.sleb(*v);
                }
                b.bytes.end();
            }
            DebugKind::Tagged { agg, variants } => self.tagged(b, name, *agg, variants),
            DebugKind::Option { inner, repr } => self.option(b, name, *inner, *repr),
            DebugKind::Shared { boxed, inner } => {
                self.some_and_value(b, name, &format!("{name} box"), *boxed, *inner)
            }
            DebugKind::Opaque(repr) => self.opaque(b, name, *repr),
        }
    }

    /// A class: the typedef of a pointer to the object structure (`$vtable` first when objects
    /// have one).
    fn class(&self, b: &mut Entry, name: &str, obj: AggId, fields: &[DebugField]) {
        let pointer = b.typedef_later(name);
        b.here(pointer);
        let object = b.pointer_later();
        b.here(object);
        let layout = self.program.agg(obj);
        b.structure(&format!("{name} object"), layout.size);
        // The object's fields are the described ones, after a vtable pointer if any.
        if layout.fields.len() == fields.len() + 1 {
            b.member("$vtable", Of::Key(self.raw(Ty::Ptr)), 0);
        }
        self.fields(b, obj, fields);
        b.bytes.end();
    }

    /// A union or result: the typedef of a structure `<name> $tagged` holding the tag, then a
    /// union of one structure per variant (its view aggregate). The formatters recognize the
    /// structure's suffix.
    fn tagged(&self, b: &mut Entry, name: &str, agg: AggId, variants: &[vir::DebugVariant]) {
        let tagged = b.typedef_later(name);
        b.here(tagged);
        let layout = self.program.agg(agg);
        b.structure(&format!("{name} $tagged"), layout.size);
        if let Some(&(tag, _)) = layout.fields.first() {
            b.member("tag", Of::Key(self.raw(tag)), 0);
        }
        let union = b.bytes.len();
        b.bytes.kind(Kind::Union);
        b.bytes.uleb(layout.size.into());
        let views: Vec<Later> = (variants.iter())
            .map(|v| b.member_later(&v.name, 0))
            .collect();
        b.bytes.end();
        // An anonymous member at offset 0 holding the variants.
        b.bytes.kind(Kind::Holder);
        b.of(Of::Own(union));
        b.bytes.uleb(0);
        b.bytes.end();
        for (v, view) in variants.iter().zip(views) {
            b.here(view);
            b.structure(
                &format!("{name}::{}", v.name),
                self.program.agg(v.view).size,
            );
            self.fields(b, v.view, &v.fields);
            b.bytes.end();
        }
    }

    /// `T | null`: the typedef of the inner type (a pointer niche), of `boolean`, or of a
    /// structure `<name> $option` holding `{ some, value }` (the formatters recognize it).
    fn option(&self, b: &mut Entry, name: &str, inner: DebugTyId, repr: Ty) {
        match repr {
            Ty::Agg(a) => {
                let s = b.typedef_later(name);
                b.here(s);
                let layout = self.program.agg(a);
                b.structure(&format!("{name} $option"), layout.size);
                b.member("some", Of::Key(self.raw(Ty::Bool)), 0);
                self.value(b, layout, inner);
                b.bytes.end();
            }
            Ty::Bool => b.typedef(name, Of::Key(self.raw(Ty::Bool))),
            _ => b.typedef(name, Of::Key(self.key(inner, Some(repr)))),
        }
    }

    /// `shared<T>`: the typedef of a pointer to `<name> box` (`{ count, value }`).
    fn some_and_value(
        &self,
        b: &mut Entry,
        name: &str,
        boxed_name: &str,
        boxed: AggId,
        inner: DebugTyId,
    ) {
        let pointer = b.typedef_later(name);
        b.here(pointer);
        let object = b.pointer_later();
        b.here(object);
        let layout = self.program.agg(boxed);
        b.structure(boxed_name, layout.size);
        b.member("count", Of::Key(self.raw(Ty::U64)), 0);
        self.value(b, layout, inner);
        b.bytes.end();
    }

    /// The member `value` of a box of `inner`, its second field.
    fn value(&self, b: &mut Entry, layout: &vir::AggLayout, inner: DebugTyId) {
        if let Some(&(held, at)) = layout.fields.get(1) {
            b.member("value", Of::Key(self.key(inner, Some(held))), at);
        }
    }

    /// Anything else: the raw words of `repr`.
    fn opaque(&self, b: &mut Entry, name: &str, repr: Ty) {
        match repr {
            Ty::Agg(a) => self.words(b, name, a),
            Ty::Unit => {
                b.structure(name, 0);
                b.bytes.end();
            }
            scalar => {
                b.structure(name, scalar.scalar_size().unwrap_or(8));
                b.member("w0", Of::Key(self.raw(scalar)), 0);
                b.bytes.end();
            }
        }
    }

    /// Members for `fields` of aggregate `agg` at their layout offsets.
    fn fields(&self, b: &mut Entry, agg: AggId, fields: &[DebugField]) {
        let layout = self.program.agg(agg);
        for f in fields {
            let (held, at) = layout.fields[f.index as usize];
            b.member(&f.name, Of::Key(self.key(f.ty, Some(held))), at);
        }
    }

    /// The structure `name` of `agg`'s raw fields.
    fn words(&self, b: &mut Entry, name: &str, agg: AggId) {
        let layout = self.program.agg(agg);
        b.structure(name, layout.size);
        for (i, &(ty, at)) in layout.fields.iter().enumerate() {
            b.member(&format!("w{i}"), Of::Key(self.raw(ty)), at);
        }
        b.bytes.end();
    }

    /// The type of a raw VIR value: a scalar base type, an untyped pointer, or a structure of
    /// an aggregate's raw fields.
    fn raw_type(&self, b: &mut Entry, ty: Ty) {
        let encoding = match ty {
            Ty::Ptr => {
                b.bytes.kind(Kind::Pointer);
                return b.bytes.uleb(8);
            }
            Ty::Agg(a) => return self.words(b, &self.program.agg(a).name, a),
            Ty::F32 | Ty::F64 => gimli::DW_ATE_float,
            Ty::Bool => gimli::DW_ATE_boolean,
            Ty::I8 | Ty::I16 | Ty::I32 | Ty::I64 => gimli::DW_ATE_signed,
            _ => gimli::DW_ATE_unsigned,
        };
        b.bytes.kind(Kind::Base);
        b.bytes.string(&ty.to_string());
        b.bytes.byte(encoding.0);
        b.bytes.uleb(ty.scalar_size().unwrap_or(8).into());
    }
}

/// 128 bits of what `f` hashes.
fn hash_twice(f: impl Fn(&mut FxHasher)) -> u128 {
    let one = |seed: u64| {
        let mut h = FxHasher::default();
        seed.hash(&mut h);
        f(&mut h);
        h.finish()
    };
    u128::from(one(0x5eed)) << 64 | u128::from(one(0xfeed_beef))
}

/// The type an attribute names.
#[derive(Clone, Copy)]
enum Of {
    /// This offset in the same bytes.
    Own(u32),
    Key(u128),
}

/// A reference to an entry that comes later in the same bytes: the hole's number.
struct Later(usize);

/// One type's bytes in the making.
#[derive(Default)]
struct Entry {
    bytes: Bytes,
    types: Vec<u128>,
}

impl Entry {
    fn of(&mut self, of: Of) {
        let hole = match of {
            Of::Own(at) => Hole::Own(at),
            Of::Key(key) => Hole::Type(number(&mut self.types, key)),
        };
        self.bytes.hole(hole);
    }

    fn later(&mut self) -> Later {
        self.of(Of::Own(0));
        Later(self.bytes.0.holes.len() - 1)
    }

    /// What `later` refers to starts here.
    fn here(&mut self, later: Later) {
        let at = self.bytes.len();
        self.bytes.0.holes[later.0].1 = Hole::Own(at);
    }

    fn typedef(&mut self, name: &str, of: Of) {
        self.bytes.kind(Kind::Typedef);
        self.bytes.string(name);
        self.of(of);
    }

    fn typedef_later(&mut self, name: &str) -> Later {
        self.bytes.kind(Kind::Typedef);
        self.bytes.string(name);
        self.later()
    }

    fn pointer(&mut self, to: Of) {
        self.bytes.kind(Kind::PointerTo);
        self.bytes.uleb(8);
        self.of(to);
    }

    fn pointer_later(&mut self) -> Later {
        self.bytes.kind(Kind::PointerTo);
        self.bytes.uleb(8);
        self.later()
    }

    /// Start a structure; its members follow, then its end.
    fn structure(&mut self, name: &str, size: u32) {
        self.bytes.kind(Kind::Struct);
        self.bytes.string(name);
        self.bytes.uleb(size.into());
    }

    fn member(&mut self, name: &str, ty: Of, at: u32) {
        self.bytes.kind(Kind::Member);
        self.bytes.string(name);
        self.of(ty);
        self.bytes.uleb(at.into());
    }

    fn member_later(&mut self, name: &str, at: u32) -> Later {
        self.member(name, Of::Own(0), at);
        Later(self.bytes.0.holes.len() - 1)
    }
}

/// The number of `key` in `types`, added if it is new.
pub(super) fn number(types: &mut Vec<u128>, key: u128) -> u32 {
    let known = types.iter().position(|t| *t == key);
    known.unwrap_or_else(|| {
        types.push(key);
        types.len() - 1
    }) as u32
}
