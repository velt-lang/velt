//! The operators of deferred types ([`super::TyKind::Op`]).

/// The operator of a [`super::TyKind::Op`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TyOp {
    /// A generic type alias (sema's alias #n) whose body (a conditional, mapped, indexed access
    /// or template literal type) needs its arguments, applied to the `Op`'s arguments.
    Alias(u32),
    /// `A & B & …` with a part that is a type parameter or another deferred type (`T & { $set:
    /// (v: T) => void }`, #350): the `Op`'s arguments are the parts in written order, and it
    /// reduces to the object type `crate::intersections` builds from them.
    Intersect,
    /// `{ ...t, $set }` with a part known only per instantiation (#350): the parts' types in
    /// order (explicit properties as object types), reduced to the spread's object type; its
    /// value is an `Intrinsic::SpreadObject` (hir_encodings.md "Spreads and conversions").
    Spread,
    /// `Object.assign(x, ...s)` with `x` of a type known only per instantiation (#379): reduced
    /// as `Spread` over the same parts, but keeping the first part's function when it is a
    /// callable object (`crate::callables`), so the result of assigning onto a function with
    /// properties is one too. Its value is an `Intrinsic::SpreadObject` over the parts.
    Assign,
    /// Never a value's type: the requirement that an `Upcast` from the first argument to the
    /// second keeps one object type at every instantiation (reduced to the second, #350). One
    /// per conversion written (sema's conversion #n), so each is reported where it is.
    /// Also the requirement that the first argument implements the interface of an intersection's
    /// part, the second (`crate::part_access`), and with one argument, a tuple, that no source
    /// of an `Object.assign`, of these types, is a class with subclasses.
    Convert(u32),
    /// A conditional, mapped, indexed access, `keyof` or utility type written in a generic
    /// definition, not in an alias, that needs its type parameters (`{ [K in keyof M]: V<M[K]> }`
    /// in a signature, #350): sema's form #n, its arguments the definition's type parameters.
    Inline(u32),
    /// Sema's error-set variable of site #n (hir_encodings.md); never reaches lowering.
    ErrSite(u32),
    /// A tuple type with a spread of a type parameter (`[X, ...A, Y]`, #943): the `Op`'s
    /// arguments are the elements in written order, argument #n the spread part. It reduces to
    /// the tuple with the part's elements in its place (`crate::tuple_rest`).
    TupleRest(u32),
}
