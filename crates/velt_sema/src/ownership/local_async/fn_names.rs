//! The names of functions, as the reports of this analysis write them.

use crate::ctx::Ctx;
use crate::hir::{Def, DefId};

/// Function `d`'s name with its class for a static method (`Reflect.set`).
pub(super) fn qualified_name(cx: &Ctx, d: DefId) -> Option<String> {
    let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
        return None;
    };
    Some(f.name.rsplit("::").next().unwrap_or(&f.name).to_string())
}

/// The name of function `d` (`handle` of `C.handle`, `[Symbol.setIndex]` of
/// `Int32Array.[Symbol.setIndex]`), and whether it is a method.
pub(super) fn callee_name(cx: &Ctx, d: DefId) -> Option<(String, bool)> {
    let Some(Def::Fn(f)) = &cx.defs[d.0 as usize] else {
        return None;
    };
    let name = f.name.rsplit("::").next().unwrap_or(&f.name);
    let short = match name.find(".[") {
        Some(dot) => &name[dot + 1..],
        None => name.rsplit('.').next().unwrap_or(name),
    }
    .to_string();
    let method = cx.try_fn(d).is_some_and(|i| i.this.is_some());
    Some((short, method))
}
