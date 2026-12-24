//! Enum definitions, with the union types the compiler makes (part of the HIR contract).

use velt_common::Span;

use super::TyId;

#[derive(Clone, Debug)]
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
