//! What the lists of [`super::says`] take for a number or a text, and what the compiler does itself with these.

use crate::ctx::Ctx;
use crate::hir::{Expr, ExprKind as E, Lit, Pat, PatKind, TyId, TyKind};

/// Is a value of type `t` a number, a truth value, a text or nothing?
pub(super) fn bare(cx: &Ctx, t: TyId) -> bool {
    match cx.ty.kind(t) {
        TyKind::Int(_)
        | TyKind::Float(_)
        | TyKind::Bool
        | TyKind::Str
        | TyKind::Unit
        | TyKind::Never => true,
        TyKind::Option(x, _) => bare(cx, *x),
        _ => false,
    }
}

/// Does `p` ask of a number or a text which it is, and nothing else?
pub(super) fn plain_pat(p: &Pat) -> bool {
    match &p.kind {
        PatKind::Wildcard | PatKind::Lit(_) | PatKind::Binding(..) | PatKind::None => true,
        PatKind::Or(ps) => ps.iter().all(plain_pat),
        PatKind::Some(p) => plain_pat(p),
        _ => false,
    }
}

/// The texts that stand in `args`, and the numbers.
pub(super) fn texts(args: &[Expr]) -> Vec<String> {
    let mut out = vec![];
    for a in args {
        crate::visit_ref::exprs_in(a, &mut |e| match &e.kind {
            E::Lit(Lit::Str(s)) => out.push(s.clone()),
            E::Lit(l) => out.push(format!("{l:?}")),
            _ => {}
        });
    }
    out
}

/// What the compiler does itself with numbers and texts alone, and nothing of the program runs for it.
pub(super) const QUIET: [&str; 16] = [
    "Sqrt",
    "Floor",
    "Ceil",
    "Round",
    "Trunc",
    "FAbs",
    "Print",
    "PrintErr",
    "ToString",
    "TemplateToString",
    "ConcatToString",
    "StrConcat",
    "StrLen",
    "StrByteLen",
    "Same",
    "FieldAbsent",
];

/// What reads a number of an array or a text.
pub(super) const LENGTHS: [&str; 2] = ["ArrayLen", "StrLen"];

/// How the names of those begin that pass something to another task, or take a lock: where in the body they
/// stand matters to checks that aren't asked again.
pub(super) const TASKS: [&str; 18] = [
    "Spawn",
    "Mutex",
    "RwLock",
    "Lock",
    "Shared",
    "Transfer",
    "Yield",
    "Promise",
    "Sleep",
    "Atomic",
    "Generator",
    "AsyncGenerator",
    "State",
    "Fut",
    "Worker",
    "Native",
    "Thread",
    "Context",
];
