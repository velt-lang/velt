//! What crosses between a program and a prebuilt hook's object (velt_common `std_hooks/prebuilt.rs`,
//! "How each value crosses"): whether an entry point was lowered so, and keeps nothing it is lent.

use std::collections::HashSet;

use velt_common::hook_sig::{Mode, T};
use velt_common::std_hooks::HOOKS;
use velt_vir::vir::Ty;

/// Was a hook of signature `sig` lowered as `prebuilt.rs` says it crosses: each number or `bool`
/// a scalar, each `&string` and `&mut string` the caller's address, a `string` result through a
/// trailing out-pointer?
pub(super) fn crosses(sig: &velt_common::hook_sig::FnSig, params: &[Ty], ret: Ty) -> bool {
    let out = sig.ret == T::Str;
    if params.len() != sig.params.len() + usize::from(out) {
        return false;
    }
    // A `bool` as `Ty::Bool`, a number as a number.
    let scalar = |ty: &T, t: Ty| match ty {
        T::Bool => t == Ty::Bool,
        _ => !matches!(t, Ty::Ptr | Ty::Unit | Ty::V128 | Ty::Agg(_) | Ty::Bool),
    };
    let each = sig.params.iter().zip(params).all(|(p, &t)| match p.mode {
        Mode::Borrow | Mode::BorrowMut => t == Ty::Ptr,
        _ => scalar(&p.ty, t),
    });
    let result = match sig.ret {
        T::Str => params.last() == Some(&Ty::Ptr) && ret == Ty::Unit,
        T::Void | T::Never => ret == Ty::Unit,
        _ => scalar(&sig.ret, ret),
    };
    each && result
}

/// Does each of `hooks` only borrow its strings, as every program that calls the object lends them
/// (`prebuilt.rs`, "How each value crosses")? One that keeps a string it was given (stores it, or
/// hands it to a function that does) is inferred to take it: a call in its own world then gives it
/// away, but a program's call of the object doesn't, and both would release it.
pub(super) fn keeps_no_argument(
    hir: &velt_sema::hir::Program,
    hooks: &[usize],
) -> Result<(), String> {
    use velt_sema::hir::{Def, PassMode};
    let names: HashSet<&str> = hooks.iter().map(|&i| HOOKS[i].qualified()).collect();
    for def in &hir.defs {
        let Def::Fn(f) = def else { continue };
        if !names.contains(f.name.as_str()) {
            continue;
        }
        if let Some(n) = f.params.iter().position(|p| p.mode == PassMode::Owned) {
            return Err(format!(
                "`{}` keeps its parameter {} (give what it calls a `clone()`)",
                f.name,
                n + 1
            ));
        }
    }
    Ok(())
}
