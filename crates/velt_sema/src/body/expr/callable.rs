//! What a call is checked against, and what the check gives (args.rs).

use velt_syntax::ast;

use crate::defs::{Bound, ParamSig};
use crate::hir::{self, TyId};

/// A callable signature; `Param(i)` in its types are the callee's type parameters ("slots").
#[derive(Clone)]
pub(crate) struct Callable {
    /// For messages: "function `f`", "method `push`".
    pub what: String,
    pub params: Vec<ParamSig>,
    pub ret: TyId,
    pub slot_names: Vec<String>,
    pub bounds: Vec<Vec<Bound>>,
    /// Per slot, a bound that is a type (`Generics::constraints`); empty when none has one.
    pub constraints: Vec<Option<TyId>>,
    /// A `std/` function called from user code: a float argument for a parameter it declares
    /// an integer converts like JS's `ToIntegerOrInfinity` (`xs.slice(0, xs.length / 2)`).
    pub js_numbers: bool,
    /// A method of a SIMD type (`u8x16.load`): with `js_numbers`, a float for a parameter it
    /// declares `usize` (a position or lane index) that is not a whole number from 0 up is out
    /// of range there, not truncated (`numbers::simd_position`).
    pub positions: bool,
    /// A function of the JS API (`numbers::is_js_api`): integers it passes to callbacks (an
    /// index) are numbers there.
    pub js_api: bool,
    /// The last parameter is a rest parameter (`...xs: T[]`): the remaining arguments, spreads
    /// included, become one array literal.
    pub rest: bool,
    /// Per slot, its default (`new D(1)` of `class D<T = i64>`: in terms of the slots before
    /// it), used when nothing infers the slot, as in TS; empty when there are none.
    pub defaults: Vec<Option<TyId>>,
    /// Per slot, whether it is a `const` type parameter (`Generics::consts`).
    pub consts: Vec<bool>,
}

/// Checked arguments, the instantiated result type and the inferred type arguments.
pub(crate) struct Checked {
    pub args: Vec<hir::Expr>,
    pub ret: TyId,
    pub type_args: Vec<TyId>,
    /// Where defaults that may throw are placed for an async callee (`async_defaults.rs`).
    pub guard: Option<super::async_defaults::Guard>,
    /// The arguments with each spread of a known length replaced by its elements, if there was one.
    pub expanded: Option<Vec<ast::Expr>>,
}
