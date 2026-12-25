//! What to write instead where a closure that another task may run changes a variable it captured:
//! only what can be declared. `this` and a parameter can't be declared anew under their names, and
//! `shared` alone has a change of its own (`add`, `set`) for a number only.

use super::labels::capture_ty;
use crate::ctx::Ctx;
use crate::hir::{AdtKind, Def, DefId, LocalId, TyKind};
use crate::ownership::cells::enclosing_fns;

/// How to share the variable `name`, which closure `c` captured and changes.
pub(super) fn share_advice(cx: &mut Ctx, c: DefId, name: &str) -> String {
    let ty = capture_ty(cx, c, name);
    let kind = ty.map(|t| cx.ty.kind(t).clone());
    if name == "this" {
        let class = match (ty, &kind) {
            (Some(t), Some(TyKind::Adt(d, _)))
                if cx.adt(*d).is_some_and(|a| a.kind == AdtKind::Class) =>
            {
                format!("new {}(\u{2026})", cx.display(t))
            }
            _ => "\u{2026}".to_string(),
        };
        return format!(
            "keep what changes in a field that is shared (`count = shared(new Mutex({{ value: 0 }}))`, changed with `this.count.with((v) => {{ v.value += 1; }})`), or share the object where it is made: `const c = shared(new Mutex({class}))`, changed with `c.with(...)`"
        );
    }
    let plain = matches!(
        kind,
        Some(TyKind::Int(_) | TyKind::Float(_) | TyKind::Str | TyKind::Bool | TyKind::Literal(_))
    );
    if is_param(cx, c, name) {
        return match (plain, ty) {
            (false, Some(t)) => format!(
                "take it shared: `{name}: shared<Mutex<{}>>`, changed with `{name}.with(...)`, given a `shared(new Mutex(...))`",
                cx.display(t)
            ),
            _ => format!(
                "keep it in a `Mutex` under another name: `const held = shared(new Mutex({{ {name} }}))`, changed with `held.with((v) => {{ v.{name} = ...; }})`"
            ),
        };
    }
    match kind {
        Some(TyKind::Int(_) | TyKind::Float(_)) => format!(
            "share it with `shared`: `const {name} = shared(...)` and `{name}.add(1)` / `{name}.set(v)`"
        ),
        Some(TyKind::Str | TyKind::Bool | TyKind::Literal(_)) => format!(
            "share it in a `Mutex`: `const {name} = shared(new Mutex({{ value: ... }}))`, changed with `{name}.with((v) => {{ v.value = ...; }})`"
        ),
        _ => format!(
            "share it in a `Mutex`: `const {name} = shared(new Mutex(...))`, changed with `{name}.with(...)`"
        ),
    }
}

/// Is `name`, which closure `c` captured, a parameter of the function that declares it?
fn is_param(cx: &mut Ctx, c: DefId, name: &str) -> bool {
    let Some(mut at) = captured(cx, c, |l, _| l == name) else {
        return false;
    };
    let parents = enclosing_fns(cx);
    let mut c = c;
    // Out through the closures around `c` that captured it too.
    while let Some(&outer) = parents.get(&c) {
        let inner = at;
        match captured(cx, outer, |_, l| l == inner) {
            Some(next) => (c, at) = (outer, next),
            None => {
                let Some(Def::Fn(f)) = &cx.defs[outer.0 as usize] else {
                    return false;
                };
                return f.params.iter().any(|p| p.local == at);
            }
        }
    }
    false
}

/// The variable outside closure `c` of the capture whose name and local in `c` `is` says yes to.
fn captured(cx: &Ctx, c: DefId, is: impl Fn(&str, LocalId) -> bool) -> Option<LocalId> {
    let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] else {
        return None;
    };
    (f.captures.iter())
        .find(|cap| is(&f.body.locals[cap.inner.0 as usize].name, cap.inner))
        .map(|cap| cap.outer)
}
