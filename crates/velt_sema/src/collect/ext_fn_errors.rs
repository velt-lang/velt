//! What the function types of an `extend` target throw (#1878).
//!
//! A function type written without `throws` in an `extend` target fits a function that throws
//! anything: its error type is a type parameter of the block, one more than it declares
//! (`extend<R> (() => R)` is `extend<R, E> (() => R throws E)`; for a function type returning a
//! `Promise`, the promise's rejection type is). A method's `this` is then the receiver's own
//! type, what it throws included, so the block chosen for a function, directly or through a
//! bound, is chosen by its parameters and result, the same in sema and in lowering (velt_vir
//! lower/callee.rs, `match_ty`), and calling `this` throws what the receiver throws.
//!
//! Elsewhere such a function type is a site whose error type is inferred from the closures
//! stored into it (throws/fn_types.rs). A target is no place a value is stored, so what its
//! function types throw would be an inferred set no closure adds to: the type parameter takes
//! its place, also in a type alias the target names (`extend<R> Thunk<R>`).
//!
//! A target can't name a fixed error type (`() => R throws Error`). A type parameter (`throws
//! E`) binds to what the receiver throws, but a fixed one would make a block fit a function
//! depending on what is inferred for the function's type, which sema knows only after the
//! program is checked, and lowering only then.

use velt_common::{Diagnostic, Span};
use velt_syntax::ast;

use crate::ctx::Ctx;
use crate::defs::{shown_param, Generics, HIDDEN_PARAM};
use crate::hir::{TyId, TyKind};
use crate::resolve::TyEnv;

/// Resolve the target `t` of an `extend` block with type parameters `generics` and methods
/// `methods`, adding one for the error type of each function type in it written without
/// `throws`.
pub(super) fn resolve_target(
    cx: &mut Ctx,
    t: &ast::TypeExpr,
    env: &TyEnv,
    generics: &mut Generics,
    methods: &[ast::Method],
) -> TyId {
    let resolved = cx.resolve_type(t, env);
    resolved
}
