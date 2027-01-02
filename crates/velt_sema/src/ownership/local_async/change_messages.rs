//! The message for a change a crossing callback makes to what it captured ([`super::changes`]),
//! with the place written as the program wrote it.

use velt_common::{Diagnostic, Span};
use velt_syntax::operators::SET_INDEX;

use crate::ctx::Ctx;
use crate::hir::{Callee, DefId, Expr, ExprKind as E, StmtKind as S, TyId, TyKind};
use crate::ownership::MUST_STAY;

use super::changes::in_library;
use super::fn_names::qualified_name;
use super::labels::share_fix;
use super::record::any_writer;
use super::Crossing;

#[allow(clippy::too_many_arguments)]
pub(super) fn report(
    cx: &mut Ctx,
    what: &str,
    name: &str,
    ty: TyId,
    at: Span,
    (place, via, site): (&str, Option<&str>, Option<&super::keyed::Site>),
    x: &Crossing,
) {
    // `place` starts with the capture when it is written through it directly (`c.count`), and
    // with `…` when it is reached through a value computed from it (`….visits`).
    let direct = place == name || place.starts_with(&format!("{name}."));
    let last = place
        .rsplit_once('.')
        .map(|(_, f)| f)
        .filter(|f| !f.is_empty());
    let field = match (last, direct) {
        (Some(f), true) => format!("`{f}` of captured `{name}`"),
        (Some(f), false) => format!("`{f}` of a value reached from captured `{name}`"),
        (None, true) => format!("captured `{name}`"),
        (None, false) => format!("a value reached from captured `{name}`"),
    };
    let through = match via {
        Some(v) if direct => format!(" (`{v}` changes `{place}`)"),
        Some(v) => format!(" (through `{v}`)"),
        None => String::new(),
    };
    // A property of the captured object that is only read, whose getter changes the object (a signal
    // that notes who reads it): said as the read it is.
    let read =
        via.filter(|v| direct && !v.ends_with(['…', ')']) && v.starts_with(&format!("{name}.")));
    let fix = match read {
        Some(v) => format!(
            "read `{v}` before, and use what it gave in the {what}; or {}",
            share_fix(cx, name, ty)
        ),
        None => share_fix(cx, name, ty),
    };
    // A field of a new value fed by key: name the value and where it was stored, not a field
    // the captured value does not have (#2081).
    let msg = match site {
        // Each worker runs its own copy of an installed value (#5224, E3).
        _ if x.installed => {
            match read {
                Some(v) => format!("this {what} reads `{v}`, which changes {field}, but each worker runs its own copy of it"),
                None => format!("this {what} changes {field}{through}, but each worker runs its own copy of it"),
            }
        }
        Some(s) => format!(
            "this {what} changes `{place}`, which may be a value reached from captured `{name}`: {} stores one there by key, {MUST_STAY}",
            s.text
        ),
        None => match read {
            Some(v) => format!("this {what} reads `{v}`, which changes {field}, {MUST_STAY}"),
            None => format!("this {what} changes {field}{through}, {MUST_STAY}"),
        },
    };
    let mut d = Diagnostic::error(msg, at).with_label(x.at, x.label.clone());
    if let Some(made) = x.made_dyn {
        d = d.with_label(made, "made a dynamic value here");
    }
    if let Some(note) = &x.given {
        d = d.with_note(note.clone());
    }
    if let Some(s) = site {
        d = d.with_label(s.span, format!("stored here: {}", s.text));
    }
    let d = match x.installed {
        true => d.with_note(format!(
            "a change one worker makes would not be seen on the others: {fix}"
        )),
        false => d.with_note(format!(
            "each call runs on another thread with its own copy of `{name}`, so the change would be lost: {fix}"
        )),
    };
    cx.error(d);
}

/// The call of `d` (`name`; `method`: of a method on `base`) given `base`, as the program wrote it.
pub(super) fn written_call(cx: &Ctx, d: DefId, (name, method): (&str, bool), base: &str) -> String {
    // A method named by a symbol of the compiler's is called for an operator: the record's
    // `delete r[k]`, `r[k] = v`.
    let symbol = name.split_once("Symbol(").map(|(_, s)| s);
    match symbol {
        Some(s) if method && s.contains("Delete") => return format!("delete {base}[…]"),
        Some(s) if method && s.contains("Set") => return format!("{base}[…] = …"),
        _ if method && name == SET_INDEX => return format!("{base}[…] = …"),
        _ if method && name.starts_with('[') => return format!("{base}{name}(…)"),
        // Read as a property.
        _ if method && cx.try_fn(d).is_some_and(|f| f.is_getter) => {
            return format!("{base}.{name}");
        }
        _ if method => return format!("{base}.{name}(…)"),
        _ => {}
    }
    if !in_library(cx, d) {
        return format!("{name}(…)");
    }
    match any_writer(name) {
        Some("delete") => format!("delete {base}.…"),
        Some("=") => format!("{base}[…] = …"),
        Some(call) => format!("{call}(…)"),
        // A library's static method with its class: `Reflect.set(…)`.
        None => format!("{}(…)", qualified_name(cx, d).unwrap_or(name.to_string())),
    }
}

/// Place `e` as written (`c.count`; `…` for a part computed by a call), for the message.
pub(super) fn text(cx: &Ctx, names: &[String], e: &Expr) -> String {
    match &e.kind {
        // A local of the compiler's (`<chain@…>` of an optional chain) is not written.
        E::Local(l, _) => match names.get(l.0 as usize) {
            Some(n) if !n.starts_with('<') => n.clone(),
            _ => "…".to_string(),
        },
        E::Field { base, index, .. } => {
            format!(
                "{}.{}",
                text(cx, names, base),
                field_name(cx, base.ty, *index)
            )
        }
        E::Index { base, .. } => format!("{}[…]", text(cx, names, base)),
        E::UnwrapSome(base, _) | E::Downcast(base) | E::UnwrapVariant { expr: base, .. } => {
            text(cx, names, base)
        }
        E::ToDyn { expr, .. } => text(cx, names, expr),
        // A call whose value is a module-level variable (E1, `worker_roots`): `getStore()`.
        E::Block(b) if b.value.is_some() => match b.stmts.first().map(|s| &s.kind) {
            Some(S::Expr(Expr {
                kind:
                    E::Call {
                        callee: Callee::Def(d, _),
                        ..
                    },
                ..
            })) => match super::fn_names::callee_name(cx, *d) {
                Some((name, _)) => format!("{name}()"),
                None => "…".to_string(),
            },
            _ => "…".to_string(),
        },
        _ => "…".to_string(),
    }
}

pub(super) fn field_name(cx: &Ctx, t: TyId, index: u32) -> String {
    match cx.ty.kind(t) {
        TyKind::Adt(d, _) => match cx.info.get(d.0 as usize) {
            Some(crate::defs::DefInfo::Adt(a)) => (a.fields.get(index as usize))
                .map(|f| f.name.clone())
                .unwrap_or_default(),
            _ => String::new(),
        },
        _ => String::new(),
    }
}
