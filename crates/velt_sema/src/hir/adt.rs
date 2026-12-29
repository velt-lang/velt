//! Structs, classes and anonymous object types.

use velt_common::Span;

use super::{AccessorDef, DefId, FieldDef, FieldInit, TyId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AdtKind {
    /// Value type, stored inline.
    Struct,
    /// Heap allocated, uniquely owned, moved.
    Class,
    /// Anonymous object literal type synthesized by sema.
    Anon,
}

#[derive(Clone, Debug)]
pub struct AdtDef {
    pub name: String,
    pub kind: AdtKind,
    pub generics: u32,
    pub fields: Vec<FieldDef>,
    /// Sema's verdict: bitwise-copyable (all fields Copy, kind Struct/Anon).
    pub is_copy: bool,
    /// Declared with `struct` (kind `Struct`, but not a field-only interface or a struct sema
    /// made for an interface literal or a brand): a Velt value type, so its `Map` and `Set`
    /// keys, `==` and `===` compare and hash it by content, numbers by their bits: a struct is
    /// an immutable value with no identity (#641). False for the prelude's `Mutex`, `RwLock`,
    /// `Atomic` and `ThreadLocal`, which are places.
    pub declared_struct: bool,
    /// `declare c struct` (c-ffi.md "C structs"): a Copy value with C's layout and no identity,
    /// never counted or boxed, compared by content. Additive.
    pub c_struct: bool,
    /// `declare c type` (design/c-ffi.md): a type only C knows, used behind `Ptr<T>`.
    /// Never a Velt object with a class header, so it has no class id and no arm in a dispatch
    /// over classes: which C bindings std has loaded doesn't change a program's classes (#4125).
    /// Kind `Class`. Additive.
    pub c_type: bool,
    /// By units, a class of a std module the program does not load: a type without values or
    /// code, which lowering does not find by name. Additive.
    pub absent: bool,
    /// Some field (own or inherited) is `private` or an ES private field (`#x`, whose name keeps
    /// the `#`). `JSON.parse` cannot build such a type: decoding does not run the constructor,
    /// and could forge the runtime handles std types keep in private fields.
    pub private_fields: bool,
    /// Some private field (own or inherited) is declared by a std type: a runtime handle or
    /// other internal state. Such a type has no JSON form at all (sema rejects writing it, and
    /// `JSON.stringify` of a base class value holding one writes the static class). Other
    /// `private` fields are written, as in Node, and `#` fields never are.
    pub opaque: bool,
    /// Classes: base class type (its fields are a prefix of `fields`).
    pub base: Option<TyId>,
    /// Classes: initializers this class and its base classes give fields they inherit, base
    /// classes' first, each class's in declaration order (inherited ones with the base's type
    /// arguments substituted, as `FieldDef::default`). The field's own `default` stays the
    /// declaring class's; a constructor or `new` runs these where `at` says, as the
    /// assignment `this.<field> = init` there would.
    pub inherited_inits: Vec<FieldInit>,
    /// Classes: constructor `Def::Fn` (None: every field has a default).
    pub ctor: Option<DefId>,
    /// Drop hook: the type's `[Symbol.dispose]()` method (modifies `this`, no params, void). Drop glue calls it
    /// first, then drops the fields. Types with a dispose hook are never Copy.
    pub dispose: Option<DefId>,
    /// Classes: the `toString()`, `toJSON()` and `[INSPECT]()` hooks, own or inherited, that
    /// `String(x)`, `JSON.stringify` and `console.log` call from glue (hir_encodings.md).
    pub to_string: Option<DefId>,
    pub to_json: Option<DefId>,
    pub inspect: Option<DefId>,
    /// Classes declared by the program: the accessor properties of the class and its base
    /// classes, the class's own first, each class's in declaration order, a name once (Node's
    /// `showHidden` lists a non-builtin prototype chain's accessors after the own properties).
    /// Static, `#` and std classes' accessors are left out, as Node leaves out builtins'. Additive.
    pub accessors: Vec<AccessorDef>,
    /// Classes: virtual method slots (only methods overridden somewhere), base slots first.
    /// For a subclass, the slot holds its own override or the inherited method.
    pub vtable: Vec<DefId>,
    pub span: Span,
}
