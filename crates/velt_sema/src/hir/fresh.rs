//! `Program::fresh_closures` (#943), `Program::fn_wrappers` (#2688) and `Program::fn_shapes`.

use super::{DefId, LocalId, TyId};

/// What JavaScript says of a function as a value (`hir::Program::fn_shapes`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FnShape {
    /// `f.name` where the qualified name doesn't say it: a function literal's, given or
    /// inferred from where it stands. `None`: a declared function's, or an anonymous one's.
    pub name: Option<String>,
    /// `f.length`: the parameters before the first with a default or a rest parameter.
    pub length: u32,
    /// A closure sema made around this function, to fit a function type: it reads as that
    /// function does.
    pub wraps: Option<DefId>,
}

/// The function a closure sema made around another function value to fit a function type
/// stands for (`Program::fn_wrappers`): the wrapper is that function in JavaScript, so the
/// comparison of function values looks through it (hir_encodings.md "Function wrappers").
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FnWrapped {
    /// The function value held in this local of the function making the wrapper, which the
    /// wrapper captures (`{ const f = value; (p…) => f(p…) }`).
    Local(LocalId),
    /// The module-level function `.0` at type arguments `.1`, which the wrapper calls by name.
    Fn(DefId, Vec<TyId>),
    /// A `Local` whose value is a rest function `(...args: unknown[]) => R` the wrapper calls
    /// with no arguments, as a `() => R` (a cast, #4412): a conversion of the wrapper to a type
    /// taking parameters passes them on to that function (`Intrinsic::IsRestWrapper`,
    /// `Intrinsic::RestOf`).
    Rest(LocalId),
    /// Not a wrapper: an arrow hidden into a type listing fewer parameters than it takes
    /// (#4681), whose rest entry `.0` (a closure of type `(...args: unknown[]) => R` capturing
    /// what the arrow does, in the same order and modes) runs on the arrow's environment with
    /// every argument: the rest wrapper paths call it (`Intrinsic::IsRestWrapper`,
    /// `Intrinsic::RestOf`, hir_encodings.md "Function wrappers").
    Hidden(DefId),
    /// Not a wrapper: the rest entry of the hidden arrow or wrapper `.0` (`Hidden`, `HiddenLocal`,
    /// `HiddenFn`), never made as a value of its own; its code runs on that one's environment.
    Entry(DefId),
    /// A `Local` wrapper of a function taking parameters its type doesn't list (a declared
    /// function's optional ones, a function value's), with rest entry `.1` (`Entry`) calling
    /// that function with every argument (#4681).
    HiddenLocal(LocalId, DefId),
    /// A `Fn` wrapper of a function taking parameters its type doesn't list, with rest entry `.2`
    /// (#4681).
    HiddenFn(DefId, Vec<TyId>, DefId),
    /// Not a wrapper: the method of an object literal made of the `any` in this local, which it
    /// captures (`super::METHOD_VIEW`). What reads or calls the method through `any` takes that
    /// `any`, the function the program wrote (velt_vir `literal_method.rs`).
    Method(LocalId),
}

/// What lowering is told about a closure for the comparison of function values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FreshClosure {
    /// Each evaluation is a new function where JavaScript has one: a generic function value
    /// converted to another function type, a function of fixed types asserted to a generic one,
    /// and a generic function's value at a type over the caller's type parameters. `.0` is the
    /// function type of its values: lowering reports one made in a program that compares
    /// function values of that type (or of one it converts to).
    New(TyId),
    /// One of several values of one function: a generic function's constant at a generic
    /// function type (`.0`) when the function is also a value at another type, or instantiated
    /// at a function type of fixed types. Its values are one value at that type, but differ from
    /// the function's others: lowering reports one made in a program that compares `unknown` or
    /// `any` values while one holds such a value.
    Several(TyId),
    /// A function value of type `from` converted to function type `to` by this closure calling
    /// it: a value made by a [`FreshClosure::New`] closure may be compared as a `to`.
    Converts { from: TyId, to: TyId },
}
