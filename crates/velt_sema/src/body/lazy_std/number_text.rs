//! Std's float printing inline at the program's conversions, checked on demand (velt_common
//! `std_hooks::ON_DEMAND_FLOAT`): reached once the program's own code converts to text a value
//! that may hold a float. `texts` are the types of the values it converts (`ToString`,
//! `TemplateToString`) in the program's code and in live classes' field defaults, walked since the
//! last call. Std's function bodies don't count: their conversions would make every program that
//! reaches one check that printing. Where it is unchecked, lowering calls the float hooks of
//! velt/lang/hooks/number_text and number_write, which the constructs of live code demand
//! (`TextFloat`, `live_constructs.rs`), as they demand the integer hooks.

use crate::ctx::Ctx;
use crate::hir::{self, DefId, TyId, TyKind};
use rustc_hash::FxHashSet;

/// Adds the on-demand hooks that `texts` now need to `found`. None in `velt dev`: with them every float in the
/// program is printed by other functions, in the code around the edit too, and a kept check goes on having
/// them when the last conversion is taken out, which a check of those sources wouldn't.
pub(super) fn reach_hooks(cx: &mut Ctx, texts: Vec<TyId>, found: &mut Vec<DefId>) {
    // Too late to add a module (`Ctx::demand_std`), and lowering has `numberText` / `numberPush`
    // to fall back on, as in std's own code.
    if cx.lazy.jit
        || cx.lazy.float_text
        || cx.lazy.live.finishing
        || !(texts.iter()).any(|&t| may_hold_float(cx, t, &mut FxHashSet::default(), 0))
    {
        return;
    }
    let float_hooks = velt_common::std_hooks::HOOKS.iter();
    for h in float_hooks.filter(|h| velt_common::std_hooks::ON_DEMAND_FLOAT.contains(&h.name)) {
        cx.demand_std(h.module());
        found.extend(super::demanded::hook(cx, h.qualified()));
    }
    cx.lazy.float_text = true;
}

/// What `console.log(args)` needs: whether it may write a float by `numberWrite` (`WriteFloat`;
/// a type parameter's instance may be one), and the types the formatting glue writes. A line of
/// numbers, booleans and strings alone is written piecewise (`velt_vir` `console.rs`
/// `writes_directly`): its floats by `numberWrite`, not by the glue, unless it goes to stderr
/// (`err`), which a program of several threads builds whole first.
pub(super) fn printed(
    ty: &crate::types::Types,
    args: &[hir::Expr],
    err: bool,
) -> (bool, Vec<TyId>) {
    let float = |k: &TyKind| matches!(k, TyKind::Float(_) | TyKind::Param(_) | TyKind::Op(..));
    let direct = |k: &TyKind| {
        use hir::LitValue as L;
        matches!(
            k,
            TyKind::Int(_)
                | TyKind::Float(_)
                | TyKind::Bool
                | TyKind::Str
                | TyKind::Unit
                | TyKind::Never
                | TyKind::Literal(L::Str(_) | L::Int(..) | L::Bool(_))
        )
    };
    let piecewise = !err && (args.iter()).all(|a| direct(ty.kind(a.ty)));
    let glued = |a: &&hir::Expr| !piecewise || !matches!(ty.kind(a.ty), TyKind::Float(_));
    let prints_float = (args.iter()).any(|a| float(ty.kind(a.ty)));
    (
        prints_float,
        args.iter().filter(glued).map(|a| a.ty).collect(),
    )
}

/// How deep [`may_hold_float`] looks: past it, a type counts as able to (a generic alias can expand
/// to a new type at every level).
const MAX_DEPTH: u32 = 32;

/// Can a value of type `t` hold a float, so that its text may need std's float printing? Integers,
/// booleans, strings, symbols, `null`, enums without payloads (a string enum prints its string, any
/// other its integer) and unions, arrays, tuples and options of those are known not to. Anything
/// else (an object, whose class may have a subclass with a float field, `any`, a type parameter) may,
/// and is printed through glue that can reach a float. A wrong `false` would leave a float hook
/// lowering calls undemanded, which lowering reports as an internal error.
pub(super) fn may_hold_float(
    cx: &mut Ctx,
    t: TyId,
    seen: &mut FxHashSet<TyId>,
    depth: u32,
) -> bool {
    if depth > MAX_DEPTH {
        return true;
    }
    // A type seen already adds nothing: what its parts can hold is being answered.
    if !seen.insert(t) {
        return false;
    }
    let parts: Vec<TyId> = match cx.ty.kind(t) {
        TyKind::Int(_) | TyKind::Bool | TyKind::Str | TyKind::Symbol | TyKind::Unit => {
            return false
        }
        TyKind::Never => return false,
        TyKind::Literal(lit) => return matches!(lit, hir::LitValue::Float(..)),
        TyKind::Array(e) | TyKind::Option(e, _) | TyKind::Shared(e) => vec![*e],
        TyKind::Tuple(es) => es.clone(),
        TyKind::Adt(d, _) => {
            let d = *d;
            match cx.union_members(t) {
                Some(members) => members,
                None => match cx.enum_info(d) {
                    Some(e) if e.variants.iter().all(|v| v.payload.is_empty()) => return false,
                    _ => return true,
                },
            }
        }
        _ => return true,
    };
    parts
        .into_iter()
        .any(|p| may_hold_float(cx, p, seen, depth + 1))
}

/// May lowering's text or formatting glue for a value of type `t` print an integer: is it, or
/// may it hold, anything but a float, a boolean, a string, a symbol, `undefined` or a function?
/// An array prints its length past 100 elements, a map its size, a class its fields (and may
/// be a subclass's instance), an enum its discriminant; `any` and a type parameter may hold
/// anything.
pub(super) fn may_print_int(cx: &mut Ctx, t: TyId) -> bool {
    if let Some(&known) = cx.lazy.live.int_text.get(&t) {
        return known;
    }
    // A recursive type comes back here through its children: no integer so far.
    cx.lazy.live.int_text.insert(t, false);
    let kind = cx.ty.kind(t).clone();
    let may = match &kind {
        TyKind::Float(_)
        | TyKind::Bool
        | TyKind::Str
        | TyKind::Unit
        | TyKind::Never
        | TyKind::Error
        | TyKind::Symbol
        | TyKind::FnPtr { .. }
        | TyKind::Closure(_)
        | TyKind::Literal(hir::LitValue::Str(_) | hir::LitValue::Bool(_)) => false,
        TyKind::Tuple(_)
        | TyKind::Option(..)
        | TyKind::Result(..)
        | TyKind::Promise(..)
        | TyKind::Shared(_) => {
            (crate::types::contents(&kind).into_iter()).any(|c| may_print_int(cx, c))
        }
        _ => true,
    };
    cx.lazy.live.int_text.insert(t, may);
    may
}
