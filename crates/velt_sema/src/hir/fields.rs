//! A type's fields: `FieldDef`, and `FieldInit`, an initializer a class gives a field it
//! inherits; `DynMember`, a method or accessor found by name through `any`.

use super::{AdtDef, DefId, Expr, TyId};

#[derive(Clone, Debug)]
pub struct FieldDef {
    pub name: String,
    pub ty: TyId,
    /// Default initializer (class field `= expr`, or `null` for optional fields).
    pub default: Option<Expr>,
    /// Declared optional (`x?: T`): it may be absent. JSON and printing leave an absent
    /// (`null`) one out, as JavaScript leaves out a missing key, whereas a `T | null` field
    /// holding `null` is written; a spread copies it only while present.
    pub optional: bool,
    /// Declared `private` (in this type or the base class that declares it), or an ES private
    /// field (`#x`). Interface fields are never private.
    pub private: bool,
    /// An optional field whose declared type is nullable (`a?: T | null`) in a struct or object
    /// type: it keeps "absent" apart from a present `null` with a presence flag, which lowering
    /// stores after the fields. A literal leaves it absent with `Intrinsic::FieldAbsent`, a
    /// write makes it present, and `Intrinsic::FieldPresent` reads the flag.
    pub presence: bool,
    /// Not enumerable: a symbol brand `Object.defineProperty` adds (velt_sema
    /// `defined_props`). `console.log` and spreads leave it out, as Node does.
    pub hidden: bool,
    /// A field a cast to an interface extension added to an object type (velt_sema
    /// `object_widen`), stored out of line: `ty` is `C | null` for a class `C` whose one field
    /// holds the value. `null` is absent; the cell is made on the first write. Reflection
    /// (printing, keys, `in`, spreads, `any` reads and writes) sees the field as optional, of
    /// the cell's field's type, present when the cell is there.
    pub cell: bool,
    /// Declared `weak T | null` (docs/internals/design/cycles.md "`weak T`"): `ty` is the read
    /// type, `T | null`, with `T` a class. The field holds the slot of its target in the weak
    /// core (std/lang/hooks/weak_slots.velt), 0 for `null`, not a counted reference: a read is
    /// the slot's target, retained, a write takes the new target's slot and gives up the old one,
    /// and the field is no edge of the ownership graph. Additive.
    pub weak: bool,
    /// An optional field of a class that declares it without defining it (`declare x?: T`, an
    /// optional method `m?(): R`): Node's object has no such property until the program
    /// assigns one, so reflection (printing, keys, `in`, spreads, `for...in`) leaves it out
    /// while it holds `undefined`, as for an optional field of an object type. Additive.
    pub declared_only: bool,
}

/// An initializer a class gives a field it inherits: an error class's `name = "AppError"`
/// sets the prelude `Error`'s `#name` (`AdtDef::inherited_inits`).
#[derive(Clone, Debug)]
pub struct FieldInit {
    /// The field it stores (an index into `AdtDef::fields`).
    pub field: u32,
    /// Depth of the class declaring it: 0 for a class without a base class, 1 for its
    /// subclasses, and so on. It runs with that class's initializers.
    pub depth: u32,
    /// It runs right before the initializer of field `at`, one of the declaring class's own
    /// fields (that class's field count: after the last), after any earlier one with the
    /// same `at`.
    pub at: u32,
    pub init: Expr,
}

impl AdtDef {
    /// The initializers of its fields and of the fields it inherits: a pass that rewrites the
    /// program's code rewrites these too.
    pub(crate) fn inits_mut(&mut self) -> impl Iterator<Item = &mut Expr> {
        let inherited = self.inherited_inits.iter_mut().map(|i| &mut i.init);
        (self.fields.iter_mut().filter_map(|f| f.default.as_mut())).chain(inherited)
    }
}

/// An accessor property a class's prototype chain shows under Node's `showHidden` (`%o`):
/// `[name]: [Getter]`, `[Setter]` or `[Getter/Setter]` (`AdtDef::accessors`).
#[derive(Clone, Debug)]
pub struct AccessorDef {
    pub name: String,
    pub get: bool,
    pub set: bool,
}

/// A method or accessor of a struct / class / object type, found by name when a member of an
/// `any` holding such a value is read, called or written (`Program::dyn_members`); or one of
/// its `readonly` fields, which a write through `any` must not change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DynMember {
    /// The member's name (`size`, `get`); never an ES private `#name`.
    pub name: String,
    pub kind: DynMemberKind,
    /// The method's `Def::Fn` (`this` first); the type's own `Def::Adt` for a
    /// `ReadonlyField`.
    pub def: DefId,
    /// The type declaring it, in terms of the type's own parameters (`Base<T>` for a method a
    /// class inherits from `Base<T>`): its type arguments are the method's leading ones.
    pub owner: TyId,
    /// A method whose last parameter is a rest parameter (`join(...parts: string[])`): a call
    /// by name packs the arguments from its position on into that array, as a typed call site
    /// does (the `Def::Fn` does not say which parameter is one).
    pub rest: bool,
}

/// When a call through `any` reads its member before the arguments ([`Program::read_first`]).
///
/// [`Program::read_first`]: super::Program::read_first
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReadFirst {
    /// Where an argument waits (`await`, `yield`): only a module's own code replaces the member, outside
    /// every function and every argument.
    Waits,
    /// Where an argument may run code: code of the program may replace the member.
    Runs,
    /// Where an argument may run code: a getter or a proxy's trap may give the member, which runs before
    /// the arguments.
    Given,
}

impl ReadFirst {
    /// Each at its number.
    pub const ALL: [ReadFirst; 3] = [ReadFirst::Waits, ReadFirst::Runs, ReadFirst::Given];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DynMemberKind {
    Method,
    Getter,
    Setter,
    /// A field declared `readonly` (TypeScript checks it statically; Velt relies on it, e.g.
    /// to narrow `o.x !== null` across calls, so a write through `any` is refused).
    ReadonlyField,
    /// An unsafe method or accessor (docs/internals/design/c-ffi.md "The trust boundary"): no
    /// `unsafe` block can be around a dynamic call, so the slots find it by name only to refuse
    /// it, with a `TypeError` naming it. Its `def` is never called from glue.
    Unsafe,
    /// An unsafe setter, as [`Self::Unsafe`]: only a write finds it, so a safe getter of the same
    /// name still reads.
    UnsafeSetter,
}

impl DynMemberKind {
    /// Is it found by a write only?
    pub fn is_setter(self) -> bool {
        matches!(self, DynMemberKind::Setter | DynMemberKind::UnsafeSetter)
    }
}
