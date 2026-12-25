//! What the check of spawned calls ([`super`]) says.

use velt_common::{Diagnostic, Span};

use crate::ctx::Ctx;
use crate::hir::TyId;

use super::super::labels::share_fix;
use super::body::Used;
use super::touched::{Changed, ELEMENT};
use super::Lost;

/// The change `x` of the value `name` is lost: the program uses it as `used` says.
pub(super) fn report(
    cx: &mut Ctx,
    (name, ty): (&str, TyId),
    spawn: Span,
    x: &Lost,
    (used, changed): (Used, &Changed),
) {
    let own = x.place == name || x.place.starts_with(&format!("{name}."));
    let field = changed.fields.iter().rev().find(|f| *f != ELEMENT);
    let what = match (field, own) {
        (Some(f), true) => format!("`{f}` of `{name}`"),
        (Some(f), false) => format!("`{f}` of a value reached from `{name}`"),
        (None, true) => format!("`{name}`"),
        (None, false) => format!("a value reached from `{name}`"),
    };
    let through = match x.via.is_empty() {
        true => String::new(),
        false => format!(" (through `{}`)", x.via),
    };
    let use_ = match used {
        Used::After => format!("`{name}` is used after the `spawn`"),
        Used::Through => format!("the program reads `{name}` after the `spawn`"),
        Used::NextTurn => format!("the loop gives `{name}` to another task too"),
    };
    let msg = format!("the spawned task changes {what}{through}, and {use_}: the change is lost");
    let mut d = Diagnostic::error(msg, x.at);
    if x.at != spawn {
        d = d.with_label(spawn, "spawned here");
    }
    let fix = share_fix(cx, name, ty);
    cx.error(d.with_note(format!(
        "the task works on its own copy of `{name}`: return what it computes and use that, or {fix}"
    )));
}
