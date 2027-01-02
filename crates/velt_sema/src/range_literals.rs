//! What the arguments of a call are written as, for std's methods that raise a `RangeError` for one out of
//! range (velt_common `std_hooks/range_faults.rs`): with a literal it takes a call raises nothing, and is
//! the code it was. Asked where a call is checked and where it is lowered, which have to agree.

use crate::hir::{DefId, Expr, ExprKind as E, Lit};

/// The class of dates, whose `toISOString` raises one for a date that is none (`new Date("x")`).
const DATE: &str = "std/prelude/date::Date";

/// Per argument, [`literal`], or of `new Date()` and `new Date(1000)` the time they are of: now, which is
/// taken as 0, or the literal. `name`: of a definition.
pub fn literals<'a>(args: &[Expr], name: &dyn Fn(DefId) -> Option<&'a str>) -> Vec<Option<u128>> {
    let of = |e: &Expr| match &e.kind {
        E::New { def, args, .. } if name(*def) == Some(DATE) => time(args),
        _ => literal(e),
    };
    args.iter().map(of).collect()
}

/// The time of `new Date(...args)`, of no argument or of one number (the second would be a month).
fn time(args: &[Expr]) -> Option<u128> {
    let null = |e: &Expr| matches!(bare(e).kind, E::Lit(Lit::Null));
    if !args.get(1).is_none_or(null) {
        return None;
    }
    match args.first() {
        Some(e) if !null(e) => literal(bare(e)),
        _ => Some(0),
    }
}

/// `e` without what makes it a value of a wider type.
fn bare(e: &Expr) -> &Expr {
    match &e.kind {
        E::WrapSome(e) | E::Upcast(e) => bare(e),
        E::Variant { args, .. } if args.len() == 1 => bare(&args[0]),
        _ => e,
    }
}

/// The whole number of 0 or more `e` is written as, also as a `number` or a value of an optional
/// parameter.
pub fn literal(e: &Expr) -> Option<u128> {
    match &e.kind {
        E::Lit(Lit::Int(v)) => Some(v.get()),
        // (Every whole number a `number` holds exactly.)
        E::Lit(Lit::Float(v)) => (*v >= 0.0 && v.fract() == 0.0 && *v < 9e15).then_some(*v as u128),
        E::Cast(e) | E::WrapSome(e) => literal(e),
        _ => None,
    }
}
