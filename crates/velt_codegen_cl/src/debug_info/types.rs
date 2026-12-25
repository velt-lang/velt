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
//! A function names the types of its variables by [`TypeName`], which means the same in every
//! program; what each is made of is the program's to say ([`Types::describe`]). So a kept
//! function's variables show the types as they are now, and changing a class touches no function
//! that only holds a pointer to one.

use cranelift_codegen::gimli;
use rustc_hash::FxHashMap;
use velt_vir::vir::{self, AggId, DebugField, DebugKind, DebugTyId, Ty};

use super::bytes::{Bytes, Kind};
use crate::kept::{Hole, Placed, TypeName};

/// A type of the unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Node {
    /// A debug type.
    Named(TypeName),
    /// A raw VIR value.
    Raw(Ty),
}

/// A type as finished bytes.
pub(super) struct Description {
    pub entry: Placed,
    /// The types it refers to, by the number its holes have.
    pub types: Vec<Node>,
}

/// The types of one program.
pub(crate) struct Types<'p> {
    program: &'p vir::Program,
    by_key: FxHashMap<u128, DebugTyId>,
}

impl<'p> Types<'p> {
    pub(crate) fn new(program: &'p vir::Program) -> Self {
        let mut by_key = FxHashMap::default();
        for i in 0..program.debug_types.len() as u32 {
            by_key
                .entry(key(program, DebugTyId(i)))
                .or_insert(DebugTyId(i));
        }
        Types { program, by_key }
    }

    /// The name of a value of debug type `id`; `held` is the VIR type of the local or field
    /// holding it (the encoding of a scalar or enum, which optimizations may narrow), `None` for
    /// its natural one.
    pub(super) fn name(&self, id: DebugTyId, held: Option<Ty>) -> TypeName {
        let held = match self.program.debug_ty(id).kind {
            DebugKind::Scalar(natural) => Some(held.unwrap_or(natural)),
            DebugKind::Enum { .. } => Some(held.unwrap_or(Ty::I64)),
            _ => None,
        };
        let key = key(self.program, id);
        TypeName { key, held }
    }

    fn named(&self, id: DebugTyId, held: Option<Ty>) -> Of {
        Of::Type(Node::Named(self.name(id, held)))
    }

    fn raw(&self, ty: Ty) -> Of {
        Of::Type(Node::Raw(ty))
    }

    /// The type of `node`; `None`: the program has none of that name.
    pub(super) fn describe(&self, node: Node) -> Option<Description> {
        let mut b = Entry::default();
        match node {
            Node::Raw(ty) => self.raw_type(&mut b, ty),
            Node::Named(name) => {
                let id = *self.by_key.get(&name.key)?;
                self.debug_type(&mut b, id, name.held);
            }
        }
        Some(Description {
            entry: b.bytes.0,
            types: b.types,
        })
    }

    fn debug_type(&self, b: &mut Entry, id: DebugTyId, held: Option<Ty>) {
        let t = self.program.debug_ty(id);
        let name = &t.name;
        match &t.kind {
            // A typedef carries the source name: debuggers show C base types by their C names.
            DebugKind::Scalar(natural) => b.typedef(name, self.raw(held.unwrap_or(*natural))),
            // Its three words, which the LLDB formatters decode.
            DebugKind::Str => {
                b.structure(name, 24);
                let w = self.raw(Ty::U64);
                for (i, n) in ["w0", "w1", "w2"].into_iter().enumerate() {
                    b.member(n, w, 8 * i as u32);
                }
                b.bytes.end();
            }
            DebugKind::Array { elem } => {
                b.structure(name, 24);
                let data = b.member_later("data", 0);
                let w = self.raw(Ty::U64);
                b.member("len", w, 8);
                b.member("cap", w, 16);
                b.bytes.end();
                b.here(data);
                b.pointer(self.named(*elem, None));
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
                b.of(self.raw(repr));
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
            b.member("$vtable", self.raw(Ty::Ptr), 0);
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
            b.member("tag", self.raw(tag), 0);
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
                b.member("some", self.raw(Ty::Bool), 0);
                self.value(b, layout, inner);
                b.bytes.end();
            }
            Ty::Bool => b.typedef(name, self.raw(Ty::Bool)),
            _ => b.typedef(name, self.named(inner, Some(repr))),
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
        b.member("count", self.raw(Ty::U64), 0);
        self.value(b, layout, inner);
        b.bytes.end();
    }

    /// The member `value` of a box of `inner`, its second field.
    fn value(&self, b: &mut Entry, layout: &vir::AggLayout, inner: DebugTyId) {
        if let Some(&(held, at)) = layout.fields.get(1) {
            b.member("value", self.named(inner, Some(held)), at);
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
                b.member("w0", self.raw(scalar), 0);
                b.bytes.end();
            }
        }
    }

    /// Members for `fields` of aggregate `agg` at their layout offsets.
    fn fields(&self, b: &mut Entry, agg: AggId, fields: &[DebugField]) {
        let layout = self.program.agg(agg);
        for f in fields {
            let (held, at) = layout.fields[f.index as usize];
            b.member(&f.name, self.named(f.ty, Some(held)), at);
        }
    }

    /// The structure `name` of `agg`'s raw fields.
    fn words(&self, b: &mut Entry, name: &str, agg: AggId) {
        let layout = self.program.agg(agg);
        b.structure(name, layout.size);
        for (i, &(ty, at)) in layout.fields.iter().enumerate() {
            b.member(&format!("w{i}"), self.raw(ty), at);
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

/// What names debug type `id`: its key, or for one without its number, which no key is as small as.
fn key(program: &vir::Program, id: DebugTyId) -> u128 {
    match program.debug_ty(id).key {
        0 => id.0.into(),
        key => key,
    }
}

impl TypeName {
    /// Whether it means the same type in every program.
    pub(crate) fn lasts(&self) -> bool {
        self.key > u128::from(u32::MAX)
    }
}

/// The type an attribute names.
#[derive(Clone, Copy)]
enum Of {
    /// This offset in the same bytes.
    Own(u32),
    Type(Node),
}

/// A reference to an entry that comes later in the same bytes: the hole's number.
struct Later(usize);

/// One type's bytes in the making.
#[derive(Default)]
struct Entry {
    bytes: Bytes,
    types: Vec<Node>,
}

impl Entry {
    fn of(&mut self, of: Of) {
        let hole = match of {
            Of::Own(at) => Hole::Own(at),
            Of::Type(node) => Hole::Type(number(&mut self.types, node)),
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

/// The number of `ty` in `types`, added if it is new.
pub(super) fn number<T: PartialEq>(types: &mut Vec<T>, ty: T) -> u32 {
    let known = types.iter().position(|t| *t == ty);
    known.unwrap_or_else(|| {
        types.push(ty);
        types.len() - 1
    }) as u32
}
