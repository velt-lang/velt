//! A local of a function body (`Body::locals`).

use velt_common::Span;

use super::TyId;

#[derive(Clone, Debug)]
pub struct LocalDef {
    pub name: String,
    pub ty: TyId,
    /// Assigned (`let` locals, reassigned params) or, for params, contents modified by the body
    /// (see hir_encodings.md "Mutation inference").
    pub mutable: bool,
    /// The variable lives in a counted cell shared with the escaping closures that capture it
    /// (semantics stage 2, hir_encodings.md "Sharing"): one of them or the enclosing function
    /// assigns it while another still sees it. Set on the enclosing local and on each capturing
    /// closure's capture local; the variable is never moved from.
    pub boxed: bool,
    /// Declared `weak T | null` (docs/internals/design/cycles.md "`weak T`"): `ty` is the read
    /// type, `T | null`, with `T` a class; the variable holds its target's slot in the weak core,
    /// 0 for `null`. Its reads are `Intrinsic::WeakRead`; its `Let` initializer and assigned
    /// values are borrowed. Additive (#3119).
    pub weak: bool,
    /// A cursor local (hir_encodings.md "Loops"): a `let` of a class type that only walks a
    /// structure its function's params keep alive (`p = p.next`), holding no count (its
    /// initializer and assigned values are borrowed places, it is never dropped, and its uses
    /// that would move it share it); or a by-reference `const` of a class instance whose block
    /// then writes no field or element of a non-plain type and runs no code of the program,
    /// which needs no share even through a counted object. Set by the exclusive-access check.
    pub cursor: bool,
    pub span: Span,
}

/// The name of the temporary a record literal is built in: no other value holds the record while its
/// keys are written, and those writes define keys, where `r[k] = v` may set the prototype.
pub const FRESH_RECORD: &str = "<record literal>";
