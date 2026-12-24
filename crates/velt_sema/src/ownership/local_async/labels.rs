//! The labels of [`super`]'s errors: where a value leaves its task, and why it gets there.

use crate::ctx::Ctx;
use crate::defs::DefInfo;
use crate::hir::{Def, DefId, TyId, TyKind};

use super::graph::{Boundary, Why};
use super::types;

/// `d` with the label naming where a value leaves its task ([`reaches`]), and, when it crosses
/// because it was made a dynamic value, one at that conversion.
pub(in crate::ownership::local_async) fn with_why(
    cx: &Ctx,
    d: velt_common::Diagnostic,
    w: &Why,
) -> velt_common::Diagnostic {
    let d = d.with_label(w.span, reaches(cx, w));
    let d = match w.made_dyn {
        Some((at, Some(_))) => d.with_label(at, "made a dynamic value here"),
        Some((at, None)) => d.with_label(at, "thrown here, and caught as a dynamic value"),
        None => d,
    };
    match w.field.and_then(|f| field_of(cx, f)) {
        Some((owner, field, ty)) => d.with_note(format!(
            "the field `{field}` of `{owner}` (`{ty}`) may hold any dynamic value: give it a type that says what it holds, or keep what the closure changes out of it, in a `shared(...)`"
        )),
        None => d,
    }
}

/// The type closure `c` captured the variable `name` with.
pub(super) fn capture_ty(cx: &Ctx, c: DefId, name: &str) -> Option<TyId> {
    let Some(Def::Fn(f)) = &cx.defs[c.0 as usize] else {
        return None;
    };
    f.captures
        .iter()
        .map(|cap| &f.body.locals[cap.inner.0 as usize])
        .find(|l| l.name == name)
        .map(|l| l.ty)
}

/// A field's object type, name and type, to show.
fn field_of(cx: &Ctx, (d, i): (DefId, u32)) -> Option<(String, String, String)> {
    let DefInfo::Adt(a) = &cx.info[d.0 as usize] else {
        return None;
    };
    let f = a.fields.get(i as usize)?;
    Some((a.name.clone(), f.name.clone(), cx.display(f.ty)))
}

/// The label naming where a non-local closure leaves its task.
pub(in crate::ownership::local_async) fn reaches(cx: &Ctx, w: &Why) -> String {
    let place = match w.boundary {
        // The `spawn` is in a library: the program's call hands the value to it.
        Boundary::Spawn if w.in_library => {
            "is passed here to a function that runs it on other threads"
        }
        Boundary::Spawn => "reaches `spawn` here",
        Boundary::Shared => "reaches `shared(...)` here",
        Boundary::Mutex => "is put in a `Mutex` here, which other threads may lock",
        Boundary::Channel => "is sent on a channel here",
        Boundary::Settle => "settles a promise here, which another task may await",
    };
    // A holder of the closure's own kind (a function type the dynamic value was resolved to) says
    // nothing more than the closure itself.
    let via = w
        .via
        .filter(|&t| w.made_dyn.is_none() || !types::fn_like(cx, t));
    let holder = via.map(|t| {
        let shown = cx.display(t);
        let article = match shown.chars().next() {
            Some(c) if "AEIOUaeiou".contains(c) => "an",
            _ => "a",
        };
        format!("it is stored in {article} `{shown}`")
    });
    // Made dynamic (itself, or the holder it is stored in): a value of a dynamic type crosses at
    // the boundary, and may be this one (#2865).
    if let Some((_, t)) = w.made_dyn {
        let made = match t {
            Some(t) => format!("made a dynamic value (`{}`)", cx.display(t)),
            None => "thrown".to_string(),
        };
        let what = match holder {
            Some(h) => format!("{h}, {made}"),
            None => format!("it is {made}"),
        };
        // Any dynamic value may be in a field that holds some.
        if let Some((owner, field, _)) = w.field.and_then(|f| field_of(cx, f)) {
            return format!(
                "but {what}, which the field `{field}` of a `{owner}` may hold, and that {place}"
            );
        }
        return format!("but {what}, and a value of a dynamic type {place}");
    }
    match holder {
        Some(h) => format!("but {h}, which {place}"),
        None => format!("but it {place}"),
    }
}

/// The fix for a change to `name` of type `ty` that every call would make to its own copy.
pub(super) fn share_fix(cx: &Ctx, name: &str, ty: TyId) -> String {
    let rest = "or keep what changes in a `shared(...)` or an `Atomic`";
    if name == "this" {
        return format!(
            "share the object the method runs on (create it as `shared(new Mutex(…))` and change it with `.with(…)`), pass what the handler needs as values, {rest}"
        );
    }
    match cx.ty.kind(ty) {
        TyKind::Adt(..) => format!(
            "share the object, `const {name} = shared(new Mutex(new {}(…)))` changed with `{name}.with(…)`, {rest}",
            cx.display(ty)
        ),
        _ => format!(
            "share the value, `const {name} = shared(new Mutex(…))` changed with `{name}.with(…)`, {rest}"
        ),
    }
}

/// "this `what` modifies captured `x`" for each capture closure `c` modifies, naming the
/// boundary `why` it reaches.
pub(super) fn report_mutated(cx: &mut Ctx, c: DefId, why: Option<Why>, what: &str) {
    let mutated = std::mem::take(&mut cx.fn_info_mut(c).mutated_captures);
    let closure = cx.def_spans.get(c.0 as usize).copied();
    for (name, at) in mutated {
        // Also through the closures that call `c` (`mutated_captures`): one change, one error.
        if cx.reported_mutations.contains(&(name.clone(), at)) {
            continue;
        }
        cx.reported_mutations.push((name.clone(), at));
        // The capture is then moved into the closure: no second error for a later use of it.
        if let Some(span) = closure {
            cx.reported_captures.push((name.clone(), span));
        }
        let mut d = velt_common::Diagnostic::error(
            format!("this {what} modifies captured `{name}`, so it must stay on the task that created it"),
            at,
        );
        if let Some(w) = why {
            d = with_why(cx, d, &w);
        }
        let runs = match why.map(|w| w.boundary) {
            Some(Boundary::Spawn) => "the spawned task runs it on another thread",
            Some(Boundary::Shared | Boundary::Mutex) => {
                "every thread holding the `shared` value may call it"
            }
            Some(Boundary::Channel) => "the task receiving it runs it on another thread",
            Some(Boundary::Settle) => "the task awaiting the promise may run it on another thread",
            None => "another thread may run it",
        };
        // `shared` holds a number (`add`) or any value (`get`/`set`); a collection or an object
        // is changed in place, which needs a `Mutex`.
        let share = match capture_ty(cx, c, &name).map(|t| cx.ty.kind(t).clone()) {
            Some(TyKind::Int(_) | TyKind::Float(_)) => format!(
                "share it with `shared`: `const {name} = shared(...)` and `{name}.add(1)` / `{name}.set(v)`"
            ),
            Some(TyKind::Str | TyKind::Bool | TyKind::Literal(_)) => format!(
                "share it with `shared`: `const {name} = shared(...)` and `{name}.get()` / `{name}.set(v)`"
            ),
            _ => format!(
                "share it in a `Mutex`: `const {name} = shared(new Mutex(...))`, changed with `{name}.with(...)`"
            ),
        };
        cx.error(d.with_note(format!(
            "{runs}, with its own copy of what it captured: pass `{name}` as a parameter instead, or {share}"
        )));
    }
}
