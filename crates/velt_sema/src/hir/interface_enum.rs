//! Interfaces and enums. Part of the HIR's contract (`super`).

use velt_common::Span;

use super::{DefId, FieldDef, TyId};

#[derive(Clone, Debug)]
pub struct InterfaceDef {
    pub name: String,
    pub generics: u32,
    pub fields: Vec<FieldDef>,
    /// Methods in slot order.
    pub methods: Vec<InterfaceMethodDef>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InterfaceMethodDef {
    pub name: String,
    /// `Def::Fn` of the default body; its `self_ty` is `TyKind::Param(generics)` (an implicit
    /// extra type param standing for the implementor).
    pub default: Option<DefId>,
    /// The method returns a promise that carries its errors (sema's dispatch group of the slot
    /// holds such a method): its implementations reject the promise, so a call through the slot
    /// never throws (hir_encodings.md "Errors").
    pub promise: bool,
    /// What a call through the slot throws, in terms of the interface's type params (`E` of
    /// `next(): IteratorResult<T> throws E`): substituted with the `Dyn`'s type args. `None`
    /// for a promise slot or one that cannot throw.
    pub throws: Option<TyId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VariantDef {
    pub name: String,
    pub payload: Vec<TyId>,
    pub discriminant: i64,
    /// String enum member (`Up = "UP"`): its string value (printed, `JSON.stringify`d and
    /// converted to `string` instead of the discriminant).
    pub str_value: Option<String>,
}

#[derive(Clone, Debug)]
pub struct EnumDef {
    pub name: String,
    pub generics: u32,
    pub variants: Vec<VariantDef>,
    pub is_copy: bool,
    /// Compiler-generated union type `A | B | ...` (see hir_encodings.md "Union types"): one
    /// variant per member with that member as its single payload; printing, `ToString` and
    /// `JSON.stringify` show the active member's value.
    pub is_union: bool,
    pub span: Span,
}
